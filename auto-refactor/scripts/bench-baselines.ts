#!/usr/bin/env node
/**
 * Module: Verification Harness — Unified Performance Baseline Suite
 * File Path: scripts/bench-baselines.ts
 * Architecture Role: Four-stage orchestrating entry point; it drives the built dist
 *     APIs and the validator child process while delegating corpus setup, Stage 4
 *     profiling, and history/reporting to `./lib/bench-baselines-*`.
 * Dependencies & Triggers: `npm run bench-baselines` or manual
 *     `node scripts/dist/bench-baselines.js` with --files/--iterations/--vs-mixed/--json/
 *     --update flags on a built dist; runs Vitest engine-equivalence, loads dist/api
 *     plus an optional MIXED dist, and appends or updates scripts/bench-history.json.
 * Responsibilities: Stage 1 runs the spawned 9/9 equivalence gate; stage 2 times the
 *     default 300-file corpus against the new dist and the optional MIXED dist; stage 3
 *     times 12 x ~2600-line files; stage 4 profiles parse/map/runStreaming timings; then
 *     history is recorded atomically and a human or --json report is printed.
 * Exit Semantics & Design Rationale: Validator, corpus-cleanup, new-dist and profile
 *     failures exit 1; MIXED-dist problems and >30% baseline deviations only warn.
 *     Stages stay strictly serial so one benchmark's CPU load cannot skew another's
 *     timings, and history writes use .tmp + rename to survive crashes or stale locks.
 */

import { spawnSync, type StdioOptions } from 'node:child_process';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type * as BenchApi from '../dist/api';
import {
    CORPUS_BIG,
    CORPUS_STD,
    ROOT,
    buildBigCorpus,
    buildCorpus300,
    cleanStaleCorpora,
    parseArgs,
    type BenchmarkOptions,
} from './lib/bench-baselines-corpus';
import { runStage4Profile } from './lib/bench-baselines-profile';
import {
    HISTORY_FILE,
    formatProfileLine,
    loadHistory,
    printHuman,
    printJson,
    printProgressMessage,
    recordRun,
    saveHistory,
    type BenchmarkMetrics,
    type Stage1ValidationResult,
} from './lib/bench-baselines-report';

const loadModule = createRequire(__filename);
process.env.NODE_PATH = path.join(ROOT, 'node_modules');
(loadModule('module') as { Module: { _initPaths(): void } }).Module._initPaths();

function setupNodePath(): void {
    process.env.NODE_PATH = path.join(ROOT, 'node_modules');
    (loadModule('module') as { Module: { _initPaths(): void } }).Module._initPaths();
}

function computeMedian(valuesList: readonly number[]): number {
    const sortedValues = [...valuesList].sort((a, b) => a - b);
    return sortedValues[Math.floor(sortedValues.length / 2)];
}

async function runStage1Validate(opts: BenchmarkOptions): Promise<Stage1ValidationResult> {
    if (opts.skipValidate) {
        printProgressMessage(
            opts.json,
            '[bench-baselines] stage1 validate ....... SKIP (--skip-validate)',
        );
        return { passed: 0, total: 0, skipped: true };
    }
    const stdio: StdioOptions = opts.json ? ['inherit', 'pipe', 'inherit'] : 'inherit';
    const spawnResult = spawnSync(
        process.execPath,
        [
            path.join(ROOT, 'node_modules', 'vitest', 'vitest.mjs'),
            'run',
            'tests/unit/scanner/engine-equivalence.test.ts',
        ],
        { cwd: ROOT, stdio },
    );
    if (opts.json && spawnResult.stdout) process.stderr.write(spawnResult.stdout.toString());
    if (spawnResult.status === 0) {
        printProgressMessage(opts.json, '[bench-baselines] stage1 validate ....... ✔ (9/9)');
        return { passed: 9, total: 9, skipped: false };
    }
    console.error('[bench-baselines] 输出已变，性能无效 —— validate 未全 PASS，基准中止');
    process.exit(1);
}

async function measureScanTime(
    api: Pick<typeof BenchApi, 'scan'>,
    root: string,
    configPath: string,
    opts: BenchmarkOptions,
) {
    const scenario: BenchApi.ScanOptions = {
        root,
        configFile: configPath,
        workers: opts.workers,
        format: 'json',
        logLevel: 'silent',
        parser: opts.parser as BenchApi.ScanOptions['parser'],
    };
    const times: number[] = [];
    let summary: BenchApi.ScanReport['summary'] | null = null;
    for (let iterationIdx = 0; iterationIdx < opts.iterations; iterationIdx++) {
        const startTimestampMs = performance.now();
        const scanResult = await api.scan(scenario);
        const endTimestampMs = performance.now();
        times.push(endTimestampMs - startTimestampMs);
        summary = scanResult.summary;
    }
    if (!summary) throw new Error('No benchmark scans were run');
    return {
        medianMs: computeMedian(times),
        files: summary.filesScanned,
        issues: summary.issuesTotal,
    };
}

async function measureMixedTiming(root: string, configPath: string, opts: BenchmarkOptions) {
    if (!opts.vsMixed) return null;
    setupNodePath();
    if (!fs.existsSync(path.join(opts.mixedDist, 'api.js'))) {
        console.warn('[bench-baselines] MIXED dist 不存在，跳过对比');
        return null;
    }
    try {
        const mixedApi = loadModule(path.join(opts.mixedDist, 'api')) as Pick<
            typeof BenchApi,
            'scan'
        >;
        return await measureScanTime(mixedApi, root, configPath, opts);
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[bench-baselines] MIXED dist 加载/计时失败，跳过对比: ${msg}`);
        return null;
    }
}

async function measureDistPairTimings(
    apiPath: string,
    root: string,
    configPath: string,
    opts: BenchmarkOptions,
) {
    const newApi = loadModule(apiPath) as Pick<typeof BenchApi, 'scan'>;
    const neu = await measureScanTime(newApi, root, configPath, opts);
    const mixed = await measureMixedTiming(root, configPath, opts);
    return { neu, mixed };
}

async function runStage2Standard(opts: BenchmarkOptions) {
    try {
        const configPath = buildCorpus300(CORPUS_STD, opts.files, opts.workers);
        const { neu, mixed } = await measureDistPairTimings(
            path.join(ROOT, 'dist', 'api'),
            CORPUS_STD,
            configPath,
            opts,
        );
        const speedup = mixed ? mixed.medianMs / neu.medianMs : null;
        printProgressMessage(
            opts.json,
            `[bench-baselines] stage2 ${opts.files} files ...... NEW median ${neu.medianMs.toFixed(1)}ms (files=${neu.files} issues=${neu.issues})`,
        );
        if (mixed && speedup != null) {
            printProgressMessage(
                opts.json,
                `[bench-baselines]                                        MIXED median ${mixed.medianMs.toFixed(1)}ms  speedup ${speedup.toFixed(2)}x`,
            );
        }
        return {
            new300: neu.medianMs,
            mixed300: mixed ? mixed.medianMs : null,
            files: neu.files,
            issues: neu.issues,
        };
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.error(`[bench-baselines] stage2 NEW 计时失败: ${msg}`);
        process.exit(1);
    }
}

async function runStage3Big(opts: BenchmarkOptions) {
    try {
        const configPath = buildBigCorpus(CORPUS_BIG, opts.bigFiles, opts.bigLines, opts.workers);
        const { neu, mixed } = await measureDistPairTimings(
            path.join(ROOT, 'dist', 'api'),
            CORPUS_BIG,
            configPath,
            opts,
        );
        const speedup = mixed ? mixed.medianMs / neu.medianMs : null;
        const mixedSummary =
            mixed && speedup != null
                ? `  MIXED median ${mixed.medianMs.toFixed(1)}ms  speedup ${speedup.toFixed(2)}x`
                : '';
        printProgressMessage(
            opts.json,
            `[bench-baselines] stage3 big(${opts.bigFiles}x${opts.bigLines}) .... NEW median ${neu.medianMs.toFixed(1)}ms${mixedSummary}`,
        );
        return { newBig: neu.medianMs, mixedBig: mixed ? mixed.medianMs : null };
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.error(`[bench-baselines] stage3 大文件语料生成/计时失败: ${msg}`);
        process.exit(1);
    }
}

function checkHistoryDeviation(
    history: readonly BenchmarkMetrics[],
    big: Pick<BenchmarkMetrics, 'newBig'>,
): void {
    if (history.length > 0 && history[0].newBig != null && big.newBig != null) {
        const dev = (big.newBig - history[0].newBig) / history[0].newBig;
        if (Math.abs(dev) > 0.3) {
            console.warn(
                `[bench-baselines] WARN: 与历史基线偏差过大 (newBig ${(dev * 100).toFixed(1)}% vs 首次 ${history[0].newBig.toFixed(1)}ms)，注意机器负载/环境变化`,
            );
        }
    }
}

async function main(): Promise<void> {
    const opts = parseArgs(process.argv.slice(2));
    cleanStaleCorpora();
    const history = loadHistory(HISTORY_FILE);
    const validate = await runStage1Validate(opts);
    const standard = await runStage2Standard(opts);
    const big = await runStage3Big(opts);
    checkHistoryDeviation(history, big);

    const profile = await runStage4Profile(opts);
    if (profile.createSourceFile == null && profile.parseTs == null) {
        console.error('[bench-baselines] stage4 profile 核心计时全部失败，基准中止');
        process.exit(1);
    }
    printProgressMessage(
        opts.json,
        `[bench-baselines] stage4 profile(200fn) .. ${formatProfileLine(profile)}`,
    );

    const metrics: BenchmarkMetrics = {
        new300: standard.new300,
        mixed300: standard.mixed300,
        newBig: big.newBig,
        mixedBig: big.mixedBig,
        ...profile,
    };
    recordRun(history, metrics, opts);
    saveHistory(HISTORY_FILE, history);

    if (opts.json) printJson(metrics, history, validate);
    else printHuman(metrics, history);
    printProgressMessage(
        opts.json,
        `[bench-baselines] history: scripts/bench-history.json (${history.length} entries)`,
    );
}

main().catch((err: unknown) => {
    console.error(err);
    process.exit(1);
});
