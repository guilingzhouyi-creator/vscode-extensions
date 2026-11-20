/**
 * Module: Core Engine — Praxis projection process runner
 * File Path: src/core/praxis/vfs/projection/sandbox-runner.ts
 * Architecture Role: Execute verification tools from the projected workspace directory.
 * Dependencies & Triggers: Node child_process and the projection command contracts.
 * Responsibilities: Preserve argv, bound captured output, and report process completion.
 * Exit Semantics & Design Rationale: Direct execution uses the projected cwd. OS isolation is
 *     provided by the execution environment, independently of the projection.
 */

import { spawn } from 'node:child_process';
import type { SandboxCommandOptions, SandboxExecutionResult } from './projection-contracts';

/** Maximum default verification runtime, in milliseconds, when no timeout is supplied. */
export const DEFAULT_SANDBOX_TIMEOUT_MS = 30_000;
const DEFAULT_OUTPUT_BYTES = 1_048_576;
const TIMEOUT_EXIT_CODE = 124;
const CANCELLED_EXIT_CODE = 130;
const FAILURE_EXIT_CODE = 1;
const MAX_TIMER_DELAY_MS = 2_147_483_647;

const OUTCOME_CANCELLED = 'cancelled' as const;
type StopReason = 'timed-out' | typeof OUTCOME_CANCELLED;

/** Options for executing a command from a projected workspace. */
export interface RunInSandboxOptions extends SandboxCommandOptions {
    cwd: string;
    command: string;
    args?: string[];
}

/** Keep the newest bytes in a bounded buffer while the child pipes continue draining. */
class OutputCapture {
    private buffer = Buffer.alloc(0);
    private size = 0;
    private next = 0;
    public truncated = false;

    constructor(private readonly budget: number) {}

    public appendOutput(chunk: Buffer): void {
        const required = this.size + chunk.length;
        const retained = Math.min(required, this.budget);
        this.truncated ||= required > this.budget;
        if (retained === 0 || chunk.length === 0) return;

        if (retained > this.buffer.length) {
            const capacity = Math.min(this.budget, Math.max(retained, this.buffer.length * 2));
            const expanded = Buffer.allocUnsafe(capacity);
            this.buffer.copy(expanded, 0, 0, this.size);
            this.buffer = expanded;
        }
        if (chunk.length >= this.budget) {
            chunk.copy(this.buffer, 0, chunk.length - this.budget);
            this.next = 0;
        } else {
            const first = Math.min(chunk.length, this.budget - this.next);
            chunk.copy(this.buffer, this.next, 0, first);
            if (first < chunk.length) chunk.copy(this.buffer, 0, first);
            this.next = (this.next + chunk.length) % this.budget;
        }
        this.size = retained;
    }

    public getText(): string {
        if (this.size < this.budget || this.next === 0) {
            return this.buffer.toString('utf8', 0, this.size);
        }
        const tail = this.buffer.subarray(this.next);
        const head = this.buffer.subarray(0, this.next);
        return Buffer.concat([tail, head], this.size).toString('utf8');
    }
}

/**
 * Create an outcome for a command that never started.
 * @param outcome - Startup error or cancellation before spawn.
 * @param start - Monotonic start time.
 * @param errorMessage - Caller-visible diagnostic.
 * @returns Empty process outcome.
 */
function createEarlyResult(
    outcome: 'spawn-error' | typeof OUTCOME_CANCELLED,
    start: number,
    errorMessage: string,
): SandboxExecutionResult {
    return {
        outcome,
        errorMessage,
        outputTruncated: false,
        started: false,
        signal: null,
        exitCode: outcome === OUTCOME_CANCELLED ? CANCELLED_EXIT_CODE : FAILURE_EXIT_CODE,
        stdout: '',
        stderr: '',
        success: false,
        durationMs: Math.round(performance.now() - start),
    };
}

/**
 * Execute a verification tool with literal argv and release resources on child close.
 * @param options - Executable, arguments, cwd and resource budgets.
 * @returns Structured process result after output closes.
 * Concurrency: Reentrant. Each call owns its process, streams, and timer.
 */
export async function runInSandbox(options: RunInSandboxOptions): Promise<SandboxExecutionResult> {
    const start = performance.now();
    if (options.signal?.aborted) {
        return createEarlyResult(OUTCOME_CANCELLED, start, 'Execution cancelled');
    }
    const timeout = options.timeoutMs ?? DEFAULT_SANDBOX_TIMEOUT_MS;
    const budget = options.maxOutputBytes ?? DEFAULT_OUTPUT_BYTES;
    if (
        !Number.isSafeInteger(timeout) ||
        timeout < 1 ||
        timeout > MAX_TIMER_DELAY_MS ||
        !Number.isSafeInteger(budget) ||
        budget < 0 ||
        budget > DEFAULT_OUTPUT_BYTES
    ) {
        return createEarlyResult('spawn-error', start, 'Invalid execution budget');
    }
    try {
        const child = spawn(options.command, options.args ?? [], {
            cwd: options.cwd,
            env: {
                ...process.env,
                ...options.env,
                LAYER_VFS_SANDBOX: '1',
                LAYER_VFS_CWD: options.cwd,
            },
            shell: false,
            windowsHide: true,
            stdio: ['ignore', 'pipe', 'pipe'],
        });
        return await trackChildCompletion(child, {
            start,
            timeout,
            budget,
            signal: options.signal,
        });
    } catch (error) {
        return createEarlyResult('spawn-error', start, String(error));
    }
}

interface RunBudget {
    start: number;
    timeout: number;
    budget: number;
    signal?: AbortSignal;
}

/**
 * Own pipe capture and stop signals until the tracked child exits.
 * @param child - Spawned process.
 * @param limits - Deadline, cancellation signal and byte budget.
 * @returns Result after the child close event.
 */
function trackChildCompletion(
    child: ReturnType<typeof spawn>,
    limits: RunBudget,
): Promise<SandboxExecutionResult> {
    return new Promise((resolve) => {
        const stdout = new OutputCapture(limits.budget);
        const stderr = new OutputCapture(limits.budget);
        let stopped: StopReason | undefined;
        let failure: string | undefined;
        const stop = (reason: StopReason): void => {
            if (stopped) return;
            stopped = reason;
            child.kill('SIGKILL');
            child.stdout?.destroy();
            child.stderr?.destroy();
        };
        const cancel = (): void => stop(OUTCOME_CANCELLED);
        const timer = setTimeout(() => stop('timed-out'), limits.timeout);
        child.stdout?.on('data', (chunk: Buffer) => stdout.appendOutput(chunk));
        child.stderr?.on('data', (chunk: Buffer) => stderr.appendOutput(chunk));
        child.on('error', (error) => {
            failure = error.message;
        });
        const started = child.pid !== undefined;
        child.once('close', (code, signal) => {
            clearTimeout(timer);
            limits.signal?.removeEventListener('abort', cancel);
            resolve(
                buildResult({
                    stdout,
                    stderr,
                    stopped,
                    failure,
                    code,
                    signal,
                    started,
                    limits,
                }),
            );
        });
        limits.signal?.addEventListener('abort', cancel, { once: true });
        if (limits.signal?.aborted) cancel();
    });
}

interface ProcessObservation {
    stdout: OutputCapture;
    stderr: OutputCapture;
    stopped?: StopReason;
    failure?: string;
    code: number | null;
    signal: NodeJS.Signals | null;
    started: boolean;
    limits: RunBudget;
}

/**
 * Translate process observations into stable completion reasons and legacy fields.
 * @param observation - Captured streams and terminal process state.
 * @returns Structured process outcome.
 */
function buildResult(observation: ProcessObservation): SandboxExecutionResult {
    const { stdout, stderr, stopped, failure, code, signal, started, limits } = observation;
    let outcome: SandboxExecutionResult['outcome'] = 'exited';
    if (signal) outcome = 'signalled';
    if (failure) outcome = 'spawn-error';
    outcome = stopped ?? outcome;
    let exitCode = code ?? FAILURE_EXIT_CODE;
    let errorMessage = failure;
    if (outcome === 'timed-out') {
        exitCode = TIMEOUT_EXIT_CODE;
        errorMessage = `Execution timed out after ${limits.timeout}ms`;
    } else if (outcome === OUTCOME_CANCELLED) {
        exitCode = CANCELLED_EXIT_CODE;
        errorMessage = 'Execution cancelled';
    }
    return {
        outcome,
        exitCode,
        errorMessage,
        started,
        signal,
        stdout: stdout.getText(),
        stderr: stderr.getText(),
        outputTruncated: stdout.truncated || stderr.truncated,
        success: outcome === 'exited' && exitCode === 0,
        durationMs: Math.round(performance.now() - limits.start),
    };
}
