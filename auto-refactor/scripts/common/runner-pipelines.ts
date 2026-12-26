/**
 * Module: Verification Harness — Concurrent Pool & Four-Lane Test Pipelines
 * File Path: scripts/common/runner-pipelines.ts
 * Architecture Role: Coordinates bounded worker pools, sequential stateful lanes, filtered runs,
 *   and the four-lane concurrent execution pipeline for `scripts/test-parallel.ts`.
 * Dependencies & Triggers: Imported by `scripts/test-parallel.ts`; imports execution primitives
 *   from `common/runner-process`.
 * Responsibilities:
 *   1. Dispatch isolated parallel suites with bounded concurrency and `--bail` short-circuiting.
 *   2. Record and print per-suite completion timings and failure diagnostics.
 *   3. Run filtered or four-lane concurrent test pipelines across pool, daemon, Vitest, self-audit.
 * Exit Semantics & Design Rationale: Pure orchestration module; mutates caller-supplied `passed`
 *   and `failed` accumulators without calling `process.exit()`.
 */

import {
    executeSuite,
    type RunnerCliOptions,
    type SuiteEntry,
    type SuiteExecutionResult,
} from './runner-process';

/** Concurrency and fail-fast settings for `runAsyncPool`. */
export interface PoolRunOptions {
    /** Maximum concurrent workers. */
    readonly maxConcurrency: number;
    /** Abort queue scheduling on the first suite failure. */
    readonly bail: boolean;
}

/** Shared accumulators and bail setting for `runSequentialSuites`. */
export interface SequentialSuiteState {
    /** Stop immediately when a sequential suite fails. */
    readonly bail: boolean;
    /** Passing result accumulator. */
    readonly passed: SuiteExecutionResult[];
    /** Failing result accumulator. */
    readonly failed: SuiteExecutionResult[];
}

/** Parameters for running the filtered or four-lane execution pipelines. */
export interface PipelineExecutionInput {
    /** Absolute path to the `auto-refactor` package root. */
    readonly rootDir: string;
    /** Filtered or full parallel suite list. */
    readonly parallelList: readonly SuiteEntry[];
    /** Filtered or full sequential suite list. */
    readonly sequentialList: readonly SuiteEntry[];
    /** Daemon-stateful suites (Lane 2). */
    readonly daemonSuites: readonly SuiteEntry[];
    /** Self-audit suites (Lane 3). */
    readonly selfAuditSuites: readonly SuiteEntry[];
    /** Priority suite names scheduled ahead of normal parallel suites. */
    readonly highLatencySuites: ReadonlySet<string>;
    /** In-flight promise for Vitest unit execution (or null when skipped). */
    readonly vitestPromise: Promise<SuiteExecutionResult | null>;
    /** Runner CLI options. */
    readonly options: RunnerCliOptions;
    /** Accumulator for passing suite results. */
    readonly passed: SuiteExecutionResult[];
    /** Accumulator for failing suite results. */
    readonly failed: SuiteExecutionResult[];
}

const MS_PER_SECOND = 1000;

/**
 * Runs a list of tasks with bounded worker concurrency and optional fail-fast bailout.
 *
 * @param items - Task items to process.
 * @param poolOptions - Concurrency and bail settings.
 * @param workerFn - Async worker callback invoked per item.
 * @returns Completed results in task order.
 */
export async function runAsyncPool<T, R extends { readonly ok: boolean }>(
    items: readonly T[],
    poolOptions: PoolRunOptions,
    workerFn: (item: T) => Promise<R>,
): Promise<R[]> {
    const results: Array<R | undefined> = new Array(items.length);
    let nextIndex = 0;
    let aborted = false;

    async function runWorker(): Promise<void> {
        while (nextIndex < items.length && !aborted) {
            const currentIndex = nextIndex;
            nextIndex += 1;
            const outcome = await workerFn(items[currentIndex]);
            results[currentIndex] = outcome;
            if (poolOptions.bail && !outcome.ok) {
                aborted = true;
            }
        }
    }

    const workerCount = Math.min(poolOptions.maxConcurrency, items.length);
    const workers = Array.from({ length: workerCount }, () => runWorker());
    await Promise.all(workers);
    return results.filter((entry): entry is R => entry !== undefined);
}

/**
 * Records a completed suite result and prints its concise status line.
 *
 * @param suiteName - Display name of the suite.
 * @param res - Suite execution result.
 * @param passed - Passing result list to append to.
 * @param failed - Failing result list to append to.
 */
export function recordSuiteResult(
    suiteName: string,
    res: SuiteExecutionResult,
    passed: SuiteExecutionResult[],
    failed: SuiteExecutionResult[],
): void {
    const sec = (res.durationMs / MS_PER_SECOND).toFixed(2);
    if (res.ok) {
        passed.push(res);
        console.log(`  ✔  ${suiteName} (${sec}s)`);
        return;
    }
    failed.push(res);
    console.log(`  ✖ BLOCK  ${suiteName} (${sec}s)`);
    console.log(res.stdout);
    if (res.stderr) {
        console.error(res.stderr);
    }
}

/**
 * Executes an ordered list of suites sequentially.
 *
 * Concurrency: Sequential async runner; caller owns synchronization of shared result arrays.
 *
 * @param rootDir - Package root directory.
 * @param suites - Ordered suites to execute.
 * @param state - Bail flag and result accumulators.
 */
export async function runSequentialSuites(
    rootDir: string,
    suites: readonly SuiteEntry[],
    state: SequentialSuiteState,
): Promise<void> {
    for (const suite of suites) {
        const res = await executeSuite(rootDir, suite);
        recordSuiteResult(suite.name, res, state.passed, state.failed);
        if (!res.ok && state.bail) {
            break;
        }
    }
}

/**
 * Executes matching suites under `--filter` mode across parallel, Vitest, and sequential lanes.
 *
 * Concurrency: Bounded async pool and serial tail; caller synchronizes shared result arrays.
 *
 * @param input - Pipeline configuration and result accumulators.
 */
export async function runFilteredPipeline(input: PipelineExecutionInput): Promise<void> {
    const { rootDir, parallelList, sequentialList, vitestPromise, options, passed, failed } = input;
    if (parallelList.length > 0) {
        console.log(`--- [Parallel Filtered] Executing ${parallelList.length} Suites ---`);
        await runAsyncPool(
            parallelList,
            { maxConcurrency: options.concurrency, bail: options.bail },
            async (suite) => {
                const res = await executeSuite(rootDir, suite);
                recordSuiteResult(suite.name, res, passed, failed);
                return res;
            },
        );
    }
    const unitResult = await vitestPromise;
    if (unitResult) {
        recordSuiteResult('vitest-unit', unitResult, passed, failed);
    }
    if (sequentialList.length > 0 && (!options.bail || failed.length === 0)) {
        console.log(`--- [Serial Filtered] Executing ${sequentialList.length} Stateful Suites ---`);
        await runSequentialSuites(rootDir, sequentialList, {
            bail: options.bail,
            passed,
            failed,
        });
    }
}

/**
 * Executes the full four-lane pipelined test suite (parallel pool, daemon, Vitest, self-audit).
 *
 * Concurrency: Four-lane async orchestrator; lanes run isolated subprocesses without races.
 *
 * @param input - Pipeline configuration and result accumulators.
 */
export async function runFourLanePipeline(input: PipelineExecutionInput): Promise<void> {
    const {
        rootDir,
        parallelList,
        daemonSuites,
        selfAuditSuites,
        highLatencySuites,
        vitestPromise,
        options,
        passed,
        failed,
    } = input;

    console.log('--- [Four-Way Fully Pipelined Concurrent Test Execution] ---');
    console.log(
        `    Lane 1: Isolated Worker Pool (${parallelList.length} suites, ${options.concurrency} workers)`,
    );
    console.log(`    Lane 2: Stateful Daemon & Corpus Suites (${daemonSuites.length} suites)`);
    console.log(
        `    Lane 3: Self-Audit & Baseline Radar Suites (${selfAuditSuites.length} suites)`,
    );
    console.log('    Lane 4: Vitest In-Memory Unit Suites\n');

    const sortedParallel = [...parallelList].sort((a, b) => {
        const aPri = highLatencySuites.has(a.name) ? 0 : 1;
        const bPri = highLatencySuites.has(b.name) ? 0 : 1;
        return aPri - bPri;
    });

    const parallelPromise = runAsyncPool(
        sortedParallel,
        { maxConcurrency: options.concurrency, bail: options.bail },
        async (suite) => {
            const result = await executeSuite(rootDir, suite);
            recordSuiteResult(suite.name, result, passed, failed);
            return result;
        },
    );

    const daemonPromise = runSequentialSuites(rootDir, daemonSuites, {
        bail: options.bail,
        passed,
        failed,
    });
    const unitPromise = vitestPromise.then((unitResult) => {
        if (unitResult) {
            recordSuiteResult('vitest-unit', unitResult, passed, failed);
        }
    });

    await parallelPromise;
    const selfAuditPromise = runSequentialSuites(rootDir, selfAuditSuites, {
        bail: options.bail,
        passed,
        failed,
    });

    await Promise.all([daemonPromise, selfAuditPromise, unitPromise]);
}
