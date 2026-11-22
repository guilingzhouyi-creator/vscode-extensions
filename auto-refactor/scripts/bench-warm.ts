#!/usr/bin/env node
/**
 * Module: Verification Harness — Warm-Scan Pipeline & Cache Acceptance Benchmark
 * File Path: scripts/bench-warm.ts
 * Architecture Role: End-to-end acceptance harness for scan/scanWarm plus the
 *   daemon and disk-cache paths; it also records history as a side artifact.
 * Dependencies & Triggers: `<root>/dist/api` scan/scanWarm plus spawned
 *   `node dist/index.js daemon|scan` processes and `./lib/bench-warm-support`;
 *   triggered by `npm run bench-warm`, which forwards `--parser=...` and `--workers=...`.
 * Responsibilities: Rebuild a fresh 1001-file corpus at <system temp>/ar-warm-corpus from
 *   three TS templates; measure S1 cold scan, S2 daemon cold pool, S3/S4 hot pool
 *   plus hot cache, S5 mixed 10% edit, and S6 CLI respawn over the hot disk cache;
 *   append each run to scripts/bench-history.json under the benchWarm partition
 *   while preserving existing entries.
 * Exit Semantics & Design Rationale: Exits 0 only when S3 and S4 each beat S1 by
 *   >= 5x, otherwise 1; setup failures exit 1 after a best-effort daemon stop so a
 *   stuck daemon cannot poison later runs. S1-S5 measure the API pipeline while S6
 *   adds cross-process proof, isolating warm-path gains from the ~180ms CLI boot.
 */

import { spawnSync } from 'child_process';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import type * as ApiModule from '../dist/api';
import {
    WARM_CORPUS_FILES,
    WARM_MIXED_COUNT,
    buildWarmCorpus,
    recordWarmBenchmarkHistory,
    removeDirectoryWithRetry,
    updateSampleCorpusFiles,
    type WarmTimings,
} from './lib/bench-warm-support';

const loadDistModule = createRequire(__filename);

/**
 * Resolve the auto-refactor package root regardless of whether this script runs
 * directly from `scripts/` or as compiled output under `scripts/dist/`.
 */
function resolveProjectRoot(startDir: string): string {
    let current = path.resolve(startDir);
    for (;;) {
        if (fs.existsSync(path.join(current, 'package.json'))) {
            return current;
        }
        const parent = path.dirname(current);
        if (parent === current) {
            return path.resolve(startDir, path.basename(startDir) === 'dist' ? '../..' : '..');
        }
        current = parent;
    }
}

const ROOT = resolveProjectRoot(__dirname);
const CLI = path.join(ROOT, 'dist', 'index.js');
const CORPUS = path.join(os.tmpdir(), 'ar-warm-corpus');
const CACHE_DIR = path.join(CORPUS, '.auto-refactor-cache');
const HISTORY_FILE = path.join(ROOT, 'scripts', 'bench-history.json');

const commandArguments = process.argv.slice(2);
const parser = (
    commandArguments.find((arg) => arg.startsWith('--parser=')) ?? '--parser=oxc'
).split('=')[1];
const workers =
    parseInt(
        (commandArguments.find((arg) => arg.startsWith('--workers=')) ?? '--workers=4').split(
            '=',
        )[1],
        10,
    ) || 4;

function startDaemonSafely(): boolean {
    const spawnResult = spawnSync(process.execPath, [CLI, 'daemon', 'start', '--root', CORPUS], {
        stdio: 'ignore',
        timeout: 20000,
    });
    return spawnResult.status === 0;
}

function stopDaemonSafely(): void {
    try {
        spawnSync(process.execPath, [CLI, 'daemon', 'stop', '--root', CORPUS], {
            stdio: 'ignore',
            timeout: 15000,
        });
    } catch {
        /* best-effort */
    }
}

const baseScanOptions: ApiModule.ScanOptions = {
    root: CORPUS,
    format: 'json',
    logLevel: 'silent',
};

function printBenchmarkTiming(label: string, durationMs: number, extraDescription = ''): number {
    console.log(
        `  ${label.padEnd(16)} ${durationMs.toFixed(1).padStart(8)} ms${extraDescription ? `  ${extraDescription}` : ''}`,
    );
    return durationMs;
}

async function runColdAndWarmStages(
    api: typeof ApiModule,
): Promise<Omit<WarmTimings, 'mixedDurationMs' | 'cliDurationMs'>> {
    const startTimeCold = performance.now();
    const coldScanReport = await api.scan({ ...baseScanOptions });
    const coldScanDurationMs = printBenchmarkTiming(
        'S1 cold',
        performance.now() - startTimeCold,
        `issues=${coldScanReport.summary.issuesTotal}`,
    );

    if (!startDaemonSafely()) throw new Error('daemon failed to start for bench');

    const startTimeWarmFirst = performance.now();
    const warmFirstReport = await api.scanWarm({
        ...baseScanOptions,
        daemon: 'on',
        cache: true,
        cacheDir: CACHE_DIR,
    });
    const warmFirstDurationMs = printBenchmarkTiming(
        'S2 warm-1st',
        performance.now() - startTimeWarmFirst,
        `daemon=${warmFirstReport.stats.daemonUsed} analyzed=${warmFirstReport.stats.analyzed}`,
    );

    const startTimeWarmSecond = performance.now();
    const warmSecondReport = await api.scanWarm({
        ...baseScanOptions,
        daemon: 'on',
        cache: true,
        cacheDir: CACHE_DIR,
    });
    const warmSecondDurationMs = printBenchmarkTiming(
        'S3 warm-2nd',
        performance.now() - startTimeWarmSecond,
        `cacheHit=${warmSecondReport.stats.cacheHit}/${warmSecondReport.stats.cacheTotal} analyzed=${warmSecondReport.stats.analyzed} daemonMs=${warmSecondReport.stats.daemonMs}`,
    );

    const startTimeWarmThird = performance.now();
    const warmThirdReport = await api.scanWarm({
        ...baseScanOptions,
        daemon: 'on',
        cache: true,
        cacheDir: CACHE_DIR,
    });
    const warmThirdDurationMs = printBenchmarkTiming(
        'S4 warm-3rd',
        performance.now() - startTimeWarmThird,
        `analyzed=${warmThirdReport.stats.analyzed}`,
    );

    return {
        coldScanDurationMs,
        warmFirstDurationMs,
        warmSecondDurationMs,
        warmThirdDurationMs,
    };
}

async function runMixedAndCliStages(
    api: typeof ApiModule,
): Promise<Pick<WarmTimings, 'mixedDurationMs' | 'cliDurationMs'>> {
    updateSampleCorpusFiles(CORPUS, WARM_MIXED_COUNT);
    const startTimeMixed = performance.now();
    const mixedReport = await api.scanWarm({
        ...baseScanOptions,
        daemon: 'on',
        cache: true,
        cacheDir: CACHE_DIR,
    });
    const mixedDurationMs = printBenchmarkTiming(
        'S5 mixed-10%',
        performance.now() - startTimeMixed,
        `cacheHit=${mixedReport.stats.cacheHit}/${mixedReport.stats.cacheTotal} analyzed=${mixedReport.stats.analyzed}`,
    );

    stopDaemonSafely();
    const startTimeCli = performance.now();
    const cliSpawnResult = spawnSync(
        process.execPath,
        [
            CLI,
            'scan',
            '--root',
            CORPUS,
            '--format',
            'json',
            '--no-daemon',
            '--cache',
            '--cache-dir',
            CACHE_DIR,
            '--log-level',
            'silent',
        ],
        { stdio: 'ignore', timeout: 120000 },
    );
    const cliDurationMs = printBenchmarkTiming(
        'S6 cold-2nd',
        performance.now() - startTimeCli,
        cliSpawnResult.status === 0
            ? '(cli spawn, hot disk cache)'
            : `FAILED status=${cliSpawnResult.status}`,
    );

    return {
        mixedDurationMs,
        cliDurationMs,
    };
}

async function main(): Promise<void> {
    const api = loadDistModule(path.join(ROOT, 'dist', 'api')) as typeof ApiModule;
    buildWarmCorpus(CORPUS, parser, workers);
    stopDaemonSafely();
    removeDirectoryWithRetry(CACHE_DIR);

    console.log(
        `bench-warm: ${WARM_CORPUS_FILES} files, parser=${parser}, workers=${workers} (pipeline-level for S1-S5, CLI-spawn for S6)`,
    );

    const coldAndWarmTimings = await runColdAndWarmStages(api);
    const mixedAndCliTimings = await runMixedAndCliStages(api);
    const timings: WarmTimings = { ...coldAndWarmTimings, ...mixedAndCliTimings };

    const computeSpeedupRatio = (slowMs: number, fastMs: number): number =>
        fastMs > 0 ? slowMs / fastMs : 0;
    const speedupS3 = computeSpeedupRatio(timings.coldScanDurationMs, timings.warmSecondDurationMs);
    const speedupS4 = computeSpeedupRatio(timings.coldScanDurationMs, timings.warmThirdDurationMs);

    console.log('');
    console.log('  speedup vs S1 (higher is better)');
    console.log(
        `  S2 warm-1st    ${computeSpeedupRatio(timings.coldScanDurationMs, timings.warmFirstDurationMs).toFixed(1)}x`,
    );
    console.log(`  S3 warm-2nd    ${speedupS3.toFixed(1)}x   (gate >= 5x)`);
    console.log(`  S4 warm-3rd    ${speedupS4.toFixed(1)}x   (gate >= 5x)`);
    console.log(
        `  S5 mixed-10%   ${computeSpeedupRatio(timings.coldScanDurationMs, timings.mixedDurationMs).toFixed(1)}x`,
    );
    console.log(
        `  S6 cold-2nd    ${computeSpeedupRatio(timings.coldScanDurationMs, timings.cliDurationMs).toFixed(1)}x  (cross-process)`,
    );

    const isAcceptable = speedupS3 >= 5 && speedupS4 >= 5;
    console.log(
        isAcceptable
            ? '\nACCEPTANCE: ✔ PASS (S3/S4 >= 5x vs S1)'
            : '\nACCEPTANCE: ✖ BLOCK (S3/S4 < 5x vs S1)',
    );

    recordWarmBenchmarkHistory({
        historyFile: HISTORY_FILE,
        parser,
        workers,
        timings,
        isPass: isAcceptable,
        speedupS3,
        speedupS4,
    });

    stopDaemonSafely();
    process.exit(isAcceptable ? 0 : 1);
}

main().catch((executionError: unknown) => {
    console.error(executionError);
    try {
        stopDaemonSafely();
    } catch {
        /* ignore */
    }
    process.exit(1);
});
