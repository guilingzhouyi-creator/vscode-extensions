/**
 * Module: Verification Harness — Common Test Runner Sandbox & Exit Handler
 * File Path: scripts/common/test-runner-harness.ts
 * Architecture Role: Shared verification harness library providing isolated OS temporary test
 *   directories, deterministic fixture deployment, auto-teardown execution wrappers, and uniform
 *   failure reporting across verification scripts.
 * Dependencies & Triggers: Uses Node.js built-ins (`fs`, `os`, `path`); compiled to
 *   `scripts/dist/common/test-runner-harness.js`.
 * Responsibilities:
 *   1. Provide `createTempTestDir`, `cleanupTempDir`, and `deployFixtures` for isolated setups.
 *   2. Provide `runValidationSuite` with guaranteed `try/finally` sandbox teardown.
 *   3. Provide `reportFailure` and `runEntry` preserving exact error reporting and exit-1 flow.
 * Exit Semantics & Design Rationale: Pure library helper; `reportFailure` and `runEntry` call
 *   `process.exit(1)` only when invoked on failure paths, while teardown errors never mask the
 *   primary assertion failure.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

/** Map from fixture relative path to raw text or array of lines. */
export type FixtureMap = Readonly<Record<string, string | readonly string[]>>;

/** Execution context passed to a suite's `run` callback inside `runValidationSuite`. */
export interface ValidationSandboxContext {
    readonly tempDir: string;
    readonly deploy: (extraFixtures: FixtureMap) => void;
}

/** Suite configuration accepted by `runValidationSuite`. */
export interface ValidationSuiteOptions {
    readonly name: string;
    readonly fixtures?: FixtureMap;
    readonly run: (context: ValidationSandboxContext) => Promise<void> | void;
}

/**
 * Creates an isolated temporary directory for testing.
 *
 * @param prefix - Descriptive folder name prefix.
 * @returns Absolute path to the created temporary directory.
 */
export function createTempTestDir(prefix = 'ar-test'): string {
    const sanitizedPrefix = prefix.replace(/[^a-zA-Z0-9_-]/g, '-');
    return fs.mkdtempSync(path.join(os.tmpdir(), `${sanitizedPrefix}-`));
}

/**
 * Safely removes a temporary directory and its contents.
 *
 * @param dirPath - Directory path to remove.
 */
export function cleanupTempDir(dirPath?: string): void {
    if (!dirPath || !fs.existsSync(dirPath)) {
        return;
    }
    try {
        fs.rmSync(dirPath, { recursive: true, force: true });
    } catch {
        // intentional: best-effort teardown ignores transient Windows file lock errors.
    }
}

/**
 * Deploys multiple fixture files into a target directory.
 *
 * @param targetDir - Destination base directory.
 * @param fixtures - Map of relative path to file content or line array.
 */
export function deployFixtures(targetDir: string, fixtures: FixtureMap): void {
    for (const [relPath, content] of Object.entries(fixtures)) {
        const fullPath = path.join(targetDir, relPath);
        const parentDir = path.dirname(fullPath);
        if (!fs.existsSync(parentDir)) {
            fs.mkdirSync(parentDir, { recursive: true });
        }
        const textContent = Array.isArray(content) ? content.join('\n') : String(content);
        fs.writeFileSync(fullPath, textContent, 'utf8');
    }
}

/**
 * Executes a validation suite in an isolated sandbox environment.
 *
 * Concurrency: Isolated async sandbox per call; unique temp dirs prevent cross-run races.
 *
 * @param options - Suite configuration.
 */
export async function runValidationSuite(options: ValidationSuiteOptions): Promise<void> {
    const { name, fixtures = {}, run } = options;
    if (typeof run !== 'function') {
        throw new TypeError(
            `runValidationSuite: options.run must be a function, got ${typeof run}`,
        );
    }

    const startTimestampMs = Date.now();
    const tempDir = createTempTestDir(`suite-${name}`);

    try {
        if (Object.keys(fixtures).length > 0) {
            deployFixtures(tempDir, fixtures);
        }

        const executionContext: ValidationSandboxContext = {
            tempDir,
            deploy: (extraFixtures) => deployFixtures(tempDir, extraFixtures),
        };

        await run(executionContext);

        const durationMs = Date.now() - startTimestampMs;
        console.log(`✔ ${name} (${durationMs}ms)`);
    } finally {
        cleanupTempDir(tempDir);
    }
}

/**
 * Builds the failure handler shared by every verification entry point.
 *
 * Callers keep their own success path while reusing identical banner and exit-1 failure
 * reporting. An optional cleanup callback runs inside a guarded block so teardown exceptions
 * never obscure the underlying assertion failure.
 *
 * @param name - Suite name used in the failure banner.
 * @param cleanup - Optional teardown to attempt before terminating.
 * @returns Handler that reports the error with the suite name and exits 1.
 */
export function reportFailure(name: string, cleanup?: () => void): (error: unknown) => never {
    return (error: unknown): never => {
        console.error(`✖ ${name} failed`);
        console.error(error instanceof Error && error.stack ? error.stack : error);
        if (cleanup) {
            try {
                cleanup();
            } catch {
                // intentional: teardown is best-effort so the original verdict remains visible.
            }
        }
        process.exit(1);
    };
}

/**
 * Runs a bare entry function and terminates the process with status 1 on failure.
 *
 * @param name - Suite name used in the failure banner.
 * @param entry - Async or sync function performing the verification.
 */
export async function runEntry(name: string, entry: () => Promise<void> | void): Promise<void> {
    try {
        await entry();
    } catch (error) {
        reportFailure(name)(error);
    }
}
