/**
 * Module: Verification Harness — Runner Subprocess & CLI Option Primitives
 * File Path: scripts/common/runner-process.ts
 * Architecture Role: Resolves package root, parses runner CLI flags, and spawns isolated Node
 *   or Vitest subprocesses for `scripts/test-parallel.ts`.
 * Dependencies & Triggers: Imported by `scripts/test-parallel.ts` and `common/runner-pipelines.ts`;
 *   uses Node built-ins (`child_process`, `fs`, `os`, `path`) compatible with Node >= 20.
 * Responsibilities:
 *   1. Resolve package root regardless of execution depth (`scripts/` vs `scripts/dist/`).
 *   2. Parse `--bail`, `--skip-unit`, `--concurrency`, and substring suite filters.
 *   3. Execute individual Node scripts, composite suites, and Vitest CLI runs.
 * Exit Semantics & Design Rationale: Pure library module; returns structured `SuiteExecutionResult`
 *   objects and never calls `process.exit()`.
 */

import { spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

/** Suite descriptor registered in the runner manifest. */
export interface SuiteEntry {
    /** Unique suite identifier used in logs and filter matching. */
    readonly name: string;
    /** Package-relative path to a runnable `.js` entrypoint. */
    readonly script?: string;
    /** Ordered package-relative `.js` entrypoints run sequentially as one suite. */
    readonly composite?: readonly string[];
}

/** Captured subprocess outcome for a single script or suite. */
export interface SuiteExecutionResult {
    /** Suite identifier. */
    readonly name: string;
    /** True when exit code is 0. */
    readonly ok: boolean;
    /** Numeric exit code returned by the child process (or 1 on spawn error). */
    readonly code: number;
    /** Captured standard output. */
    readonly stdout: string;
    /** Captured standard error. */
    readonly stderr: string;
    /** Wall-clock execution time in milliseconds. */
    readonly durationMs: number;
    /** Optional command or script label for diagnostic reporting. */
    readonly script?: string;
}

/** Parsed command-line options for the parallel test runner. */
export interface RunnerCliOptions {
    /** Bounded worker pool concurrency. */
    readonly concurrency: number;
    /** Stop scheduling remaining suites after the first failure. */
    readonly bail: boolean;
    /** Skip the bulk Vitest unit lane unless matched explicitly by filter. */
    readonly skipUnit: boolean;
    /** Lowercased substring filter across suite names and Vitest aliases. */
    readonly filter: string;
}

const MIN_CONCURRENCY = 2;
const MAX_CONCURRENCY = 16;
const FALLBACK_CPU_COUNT = 4;
const DECIMAL_RADIX = 10;
const MAX_ROOT_ASCENT_STEPS = 5;
const PACKAGE_JSON_NAME = 'package.json';
const VITEST_BIN_PARTS = ['node_modules', 'vitest', 'vitest.mjs'] as const;

/**
 * Resolves the `auto-refactor` package root directory containing `package.json`.
 *
 * @param startDir - Directory of the running module (`__dirname`).
 * @returns Absolute path to the package root directory.
 */
export function resolvePackageRoot(startDir: string): string {
    let cursor = path.resolve(startDir);
    for (let step = 0; step < MAX_ROOT_ASCENT_STEPS; step += 1) {
        if (fs.existsSync(path.join(cursor, PACKAGE_JSON_NAME))) {
            return cursor;
        }
        const parent = path.dirname(cursor);
        if (parent === cursor) {
            break;
        }
        cursor = parent;
    }
    throw new Error(`Unable to locate ${PACKAGE_JSON_NAME} above ${startDir}`);
}

/**
 * Parses CLI flags and optional suite substring filter for the parallel runner.
 *
 * @param rawArgs - Command-line arguments excluding executable and script path.
 * @returns Normalized runner CLI options.
 */
export function parseRunnerArgs(rawArgs: readonly string[]): RunnerCliOptions {
    const cpuCount = os.cpus().length || FALLBACK_CPU_COUNT;
    let concurrency = Math.min(MAX_CONCURRENCY, Math.max(MIN_CONCURRENCY, cpuCount));
    let bail = false;
    let skipUnit = false;
    let filter = '';

    for (let i = 0; i < rawArgs.length; i += 1) {
        const arg = rawArgs[i];
        if (arg === '--bail' || arg === '-b') {
            bail = true;
        } else if (arg === '--skip-unit') {
            skipUnit = true;
        } else if ((arg === '--concurrency' || arg === '-j') && i + 1 < rawArgs.length) {
            const parsed = Number.parseInt(rawArgs[i + 1], DECIMAL_RADIX);
            i += 1;
            if (Number.isFinite(parsed) && parsed >= 1) {
                concurrency = parsed;
            }
        } else if (!arg.startsWith('-')) {
            filter = arg.toLowerCase();
        }
    }

    return { concurrency, bail, skipUnit, filter };
}

/**
 * Spawns Vitest via the local CLI entrypoint and captures its aggregate outcome.
 *
 * Concurrency: Isolated async child-process spawn; avoid racing on shared output paths.
 *
 * @param rootDir - Package root directory.
 * @param testFiles - Relative test file filters, or empty to run all unit specs.
 * @returns Suite-shaped execution result for Vitest.
 */
export async function runVitestUnit(
    rootDir: string,
    testFiles: readonly string[],
): Promise<SuiteExecutionResult> {
    const selection = testFiles.length > 0 ? testFiles.join(', ') : 'tests/unit';
    console.log(`\n--- [Unit Suites] Executing vitest ${selection} ---`);
    const start = Date.now();
    const vitestScriptPath = path.join(rootDir, ...VITEST_BIN_PARTS);

    const outcome = await new Promise<{ code: number; stdout: string; stderr: string }>(
        (resolve) => {
            const child = spawn(process.execPath, [vitestScriptPath, 'run', ...testFiles], {
                cwd: rootDir,
                env: { ...process.env },
                stdio: ['ignore', 'pipe', 'pipe'],
                shell: false,
            });
            let stdout = '';
            let stderr = '';
            child.stdout.on('data', (chunk: Buffer | string) => {
                stdout += String(chunk);
            });
            child.stderr.on('data', (chunk: Buffer | string) => {
                stderr += String(chunk);
            });
            child.on('error', (spawnError: Error) => {
                resolve({ code: 1, stdout, stderr: String(spawnError) });
            });
            child.on('close', (exitCode: number | null) => {
                resolve({ code: exitCode ?? 1, stdout, stderr });
            });
        },
    );

    return {
        name: 'vitest-unit',
        script: 'vitest run',
        code: outcome.code,
        ok: outcome.code === 0,
        durationMs: Date.now() - start,
        stdout: outcome.stdout,
        stderr: outcome.stderr,
    };
}

/**
 * Executes a single Node script asynchronously inside `rootDir` and captures its output.
 *
 * @param rootDir - Package root directory used as `cwd`.
 * @param scriptRel - Package-relative script path.
 * @returns Execution result without suite name attached.
 */
export function runScriptAsync(
    rootDir: string,
    scriptRel: string,
): Promise<Omit<SuiteExecutionResult, 'name'>> {
    return new Promise((resolve) => {
        const start = Date.now();
        const child = spawn(process.execPath, [path.join(rootDir, scriptRel)], {
            cwd: rootDir,
            env: { ...process.env },
            stdio: ['ignore', 'pipe', 'pipe'],
        });

        let stdout = '';
        let stderr = '';

        child.stdout.on('data', (chunk: Buffer | string) => {
            stdout += String(chunk);
        });
        child.stderr.on('data', (chunk: Buffer | string) => {
            stderr += String(chunk);
        });

        const cleanup = (): void => {
            child.stdout.removeAllListeners();
            child.stderr.removeAllListeners();
            child.off('close', onClose);
            child.off('error', onError);
        };

        const onClose = (exitCode: number | null): void => {
            cleanup();
            const code = exitCode ?? 1;
            resolve({ ok: code === 0, code, stdout, stderr, durationMs: Date.now() - start });
        };

        const onError = (err: Error): void => {
            cleanup();
            resolve({
                ok: false,
                code: 1,
                stdout,
                stderr: `${stderr}\n${err.message}`,
                durationMs: Date.now() - start,
            });
        };

        child.on('close', onClose);
        child.on('error', onError);
    });
}

/**
 * Executes a single-script or composite test suite.
 *
 * Concurrency: Async subprocess launcher; concurrent safety depends on suite isolation.
 *
 * @param rootDir - Package root directory.
 * @param suite - Suite descriptor.
 * @returns Aggregated suite execution result.
 */
export async function executeSuite(
    rootDir: string,
    suite: SuiteEntry,
): Promise<SuiteExecutionResult> {
    const start = Date.now();
    if (suite.script) {
        const res = await runScriptAsync(rootDir, suite.script);
        return { name: suite.name, ...res };
    }

    let combinedStdout = '';
    let combinedStderr = '';
    let ok = true;
    let code = 0;

    for (const script of suite.composite ?? []) {
        const res = await runScriptAsync(rootDir, script);
        combinedStdout += res.stdout;
        combinedStderr += res.stderr;
        if (!res.ok) {
            ok = false;
            code = res.code;
            break;
        }
    }

    return {
        name: suite.name,
        ok,
        code,
        stdout: combinedStdout,
        stderr: combinedStderr,
        durationMs: Date.now() - start,
    };
}
