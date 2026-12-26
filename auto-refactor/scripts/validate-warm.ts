#!/usr/bin/env node
/**
 * Module: Verification Harness — Warm-Scan Equivalence Regression
 * File Path: scripts/validate-warm.ts
 * Architecture Role: End-to-end regression gate comparing the warm path (daemon + two-level
 *   cache via `scanWarm`) with the fresh path (`scan`, no daemon, no cache) across all 9
 *   canonical cache-equivalence and crash-degrade scenarios.
 * Dependencies & Triggers: Executed in `test-parallel` daemon lane and via `npm run validate-warm`;
 *   loads `<root>/dist/api` via `createRequire` and drives `./lib/warm-*` helpers.
 * Responsibilities:
 *   1. Isolate registry/cache/corpus scratch roots before daemon startup.
 *   2. Execute the Rust corpus check concurrently alongside the 8 sequential TS/JS scenarios.
 *   3. Clean up all temporary daemons, corpora, and caches before reporting final exit status.
 * Exit Semantics & Design Rationale: Exits 0 only when every scenario matches byte-identical
 *   normalized output with verified `daemonUsed` expectations; exits 1 on regression or failure
 *   after guarded best-effort cleanup.
 */

import { createRequire } from 'node:module';
import * as path from 'node:path';
import type * as ApiModule from '../dist/api';
import type { ScanOptions } from '../dist/api';
import { resolvePackageRoot } from './common/runner-process';
import {
    cleanupWarmCorpora,
    removeDirectoryWithRetry,
    resolveWarmPaths,
    stopDaemonSafely,
    writeRustCorpus,
    writeTsConfigFile,
    writeTsCorpus,
    type WarmPaths,
    type WarmScenarioContext,
} from './lib/warm-scenario-harness';
import { runRustCorpusScenario, runWarmCorpusScenarios } from './lib/warm-scenarios';

const loadDistModule = createRequire(__filename);
const ROOT = resolvePackageRoot(__dirname);
const WARM_PATHS = resolveWarmPaths(ROOT);

function resetCorporaAndDaemons(paths: WarmPaths): void {
    removeDirectoryWithRetry(paths, paths.corpusDir);
    removeDirectoryWithRetry(paths, paths.rustCorpusDir);
    removeDirectoryWithRetry(paths, paths.cacheDir);
    removeDirectoryWithRetry(paths, paths.cacheDirRust);
    writeTsCorpus(paths);
    writeRustCorpus(paths);
    writeTsConfigFile(paths);
    stopDaemonSafely(paths.rootDir, paths.corpusDir);
    stopDaemonSafely(paths.rootDir, paths.rustCorpusDir);
}

function reportFatalFailure(suiteName: string, cleanup: () => void, error: unknown): never {
    console.error(`✖ ${suiteName} failed`);
    console.error(error instanceof Error && error.stack ? error.stack : error);
    try {
        cleanup();
    } catch {
        // intentional: teardown is best-effort so the underlying failure cause stays primary.
    }
    process.exit(1);
}

async function main(): Promise<void> {
    const { scan, scanWarm } = loadDistModule(path.join(ROOT, 'dist', 'api')) as typeof ApiModule;

    resetCorporaAndDaemons(WARM_PATHS);

    let failureCount = 0;
    const checkReporter = (
        scenarioName: string,
        isConditionMet: boolean,
        extraDetails?: string,
    ): void => {
        const suffix = extraDetails ? `  ${extraDetails}` : '';
        if (isConditionMet) {
            console.log(`✔ PASS  ${scenarioName}${suffix}`);
        } else {
            failureCount += 1;
            console.error(`✖ BLOCK  ${scenarioName}${suffix}`);
        }
    };

    const ctx: WarmScenarioContext = {
        paths: WARM_PATHS,
        freshScan: (options: Partial<ScanOptions> = {}) =>
            scan({
                root: WARM_PATHS.corpusDir,
                configFile: WARM_PATHS.corpusConfigPath,
                format: 'json',
                logLevel: 'silent',
                ...options,
            }),
        warmScan: (options: Partial<ScanOptions> = {}) =>
            scanWarm({
                root: WARM_PATHS.corpusDir,
                configFile: WARM_PATHS.corpusConfigPath,
                format: 'json',
                logLevel: 'silent',
                daemon: 'on',
                cache: true,
                cacheDir: WARM_PATHS.cacheDir,
                ...options,
            }),
        scanWarmRaw: scanWarm,
        checkReporter,
    };

    const rustPromise = runRustCorpusScenario(ctx);
    await runWarmCorpusScenarios(ctx);
    await rustPromise;

    cleanupWarmCorpora(WARM_PATHS);

    console.log(
        failureCount ? `\n${failureCount} scenario(s) FAILED` : '\nALL WARM SCENARIOS PASS',
    );
    process.exit(failureCount ? 1 : 0);
}

main().catch((error: unknown) => {
    reportFatalFailure('validate-warm.js', () => cleanupWarmCorpora(WARM_PATHS), error);
});
