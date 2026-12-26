#!/usr/bin/env node
/**
 * Module: Verification Harness — Parallel & Asynchronous Test Runner
 * File Path: scripts/test-parallel.ts
 * Architecture Role: Compiled CLI entrypoint for the auto-refactor test harness; dispatches
 *   parallel validation suites, stateful daemon/self-audit lanes, and Vitest unit tests.
 * Dependencies & Triggers: Triggered by `node scripts/dist/test-parallel.js` (via `npm test`);
 *   imports `common/suite-registry`, `common/suite-filters`, and `common/runner-executor`.
 * Responsibilities:
 *   1. Parse `--bail`, `--skip-unit`, `--concurrency`, and suite name filters.
 *   2. Resolve matching suites across parallel, sequential, and Vitest filter manifests.
 *   3. Dispatch filtered or four-lane concurrent execution and report aggregate pass/fail metrics.
 * Exit Semantics & Design Rationale: Exits 0 when all selected suites pass, 1 on any suite
 *   failure or unmatched filter. Compiled via `scripts/tsconfig.json` for Node >= 20 parity.
 */

import * as os from 'node:os';
import { runFilteredPipeline, runFourLanePipeline } from './common/runner-pipelines';
import {
    parseRunnerArgs,
    resolvePackageRoot,
    runVitestUnit,
    type SuiteExecutionResult,
} from './common/runner-process';
import { HIGH_LATENCY_SUITES_PRIORITY, VITEST_SUITE_FILTERS } from './common/suite-filters';
import {
    DAEMON_SUITES,
    PARALLEL_SUITES,
    SELF_AUDIT_SUITES,
    SEQUENTIAL_SUITES,
} from './common/suite-registry';

const MS_PER_SECOND = 1000;

async function main(): Promise<void> {
    const rootDir = resolvePackageRoot(__dirname);
    const options = parseRunnerArgs(process.argv.slice(2));
    const overallStart = Date.now();

    console.log('\n================================================================');
    console.log('🚀 Auto-Refactor Parallel & Asynchronous Test Engine');
    console.log(`   CPUs: ${os.cpus().length} | Concurrency: ${options.concurrency} workers`);
    console.log(`   Temp Directory: ${process.env.AUTO_REFACTOR_TMPDIR || 'default system temp'}`);
    console.log('================================================================\n');

    let parallelList = PARALLEL_SUITES;
    let sequentialList = SEQUENTIAL_SUITES;

    if (options.filter) {
        parallelList = parallelList.filter((s) => s.name.toLowerCase().includes(options.filter));
        sequentialList = sequentialList.filter((s) =>
            s.name.toLowerCase().includes(options.filter),
        );
        console.log(`[filter] Running suites matching: "${options.filter}"\n`);
    }

    const passed: SuiteExecutionResult[] = [];
    const failed: SuiteExecutionResult[] = [];

    const testFiles = options.filter
        ? VITEST_SUITE_FILTERS.filter(([name]) => name.includes(options.filter)).flatMap(
              ([, files]) => files,
          )
        : [];
    const shouldRunAllUnit =
        !options.skipUnit &&
        (!options.filter || options.filter.includes('unit') || options.filter.includes('vitest'));
    // --skip-unit skips the bulk Vitest lane. A matching legacy suite filter still runs its tests.
    const shouldRunUnit = shouldRunAllUnit || testFiles.length > 0;
    if (
        options.filter &&
        !shouldRunUnit &&
        parallelList.length === 0 &&
        sequentialList.length === 0
    ) {
        throw new Error(`No test suites match "${options.filter}"`);
    }
    const vitestPromise = shouldRunUnit
        ? runVitestUnit(rootDir, shouldRunAllUnit ? [] : testFiles)
        : Promise.resolve(null);

    const pipelineInput = {
        rootDir,
        parallelList,
        sequentialList,
        daemonSuites: DAEMON_SUITES,
        selfAuditSuites: SELF_AUDIT_SUITES,
        highLatencySuites: HIGH_LATENCY_SUITES_PRIORITY,
        vitestPromise,
        options,
        passed,
        failed,
    };

    if (options.filter) {
        await runFilteredPipeline(pipelineInput);
    } else {
        await runFourLanePipeline(pipelineInput);
    }

    const totalTime = ((Date.now() - overallStart) / MS_PER_SECOND).toFixed(2);
    const total = passed.length + failed.length;

    console.log('\n================================================================');
    if (failed.length === 0) {
        console.log(`🎉 ALL ${total}/${total} TEST SUITES PASSED in ${totalTime}s!`);
        console.log('================================================================\n');
        process.exit(0);
    }
    console.log(
        `❌ TEST RUN FAILED: ${passed.length} passed, ${failed.length} failed in ${totalTime}s`,
    );
    console.log('================================================================\n');
    process.exit(1);
}

main().catch((err: unknown) => {
    console.error('Test runner fatal error:', err);
    process.exit(1);
});
