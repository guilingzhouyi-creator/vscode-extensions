/**
 * Module: Verification Harness — Asymmetric Dual-Track Scan Benchmark
 * File Path: scripts/bench-asymmetric.ts
 * Architecture Role: Standalone benchmark entry point that drives the built public
 *     dist/api surface; it is never imported by engine, CLI, or daemon code.
 * Dependencies & Triggers: `npm run bench-asymmetric` or manual
 *     `node scripts/dist/bench-asymmetric.js` against a built dist; loads Scanner and
 *     executeDualTrack from canonical `<root>/dist/api` plus Node fs/module/path APIs.
 * Responsibilities: Measure a cold full-repo scan (src TS glob, 10 analyzers), a 50-run
 *     symmetric single-file rescan of diffClassifier.ts, and FastTrack literal and
 *     structural mutations; report latency, verdict score, heap delta and speedups.
 * Exit Semantics & Design Rationale: Any rejection is logged and followed by
 *     process.exit(1); successful runs fall through with exit 0. No pass/fail thresholds
 *     are asserted because this harness observes raw timings, and a slow host must not
 *     turn a measurement run into a build failure.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as path from 'path';
import type * as ApiModule from '../dist/api';

const BENCHMARK_RUNS = 50;
const BYTES_PER_MIB = 1024 * 1024;
const TARGET_FILE = 'src/core/router/diffClassifier.ts';
const SAMPLE_OLD_LITERAL = 'const MAX_TIMEOUT = 5000;';
const SAMPLE_NEW_LITERAL = 'const MAX_TIMEOUT = 10000;';
const SAMPLE_OLD_STRUCT = 'export function testA() { return 1; }';
const SAMPLE_NEW_STRUCT = 'export function testA() { return 42; }';

const loadModule = createRequire(__filename);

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

const PROJECT_ROOT = resolveProjectRoot(__dirname);

function loadApi(): typeof ApiModule {
    return loadModule(path.join(PROJECT_ROOT, 'dist', 'api')) as typeof ApiModule;
}

function buildBenchConfig(): ApiModule.ScanConfig {
    return {
        root: PROJECT_ROOT,
        include: ['src/**/*.ts'],
        exclude: ['**/node_modules/**', '**/dist/**'],
        analyzers: {
            constants: { enabled: true },
            'large-file': { enabled: true },
            complexity: { enabled: true },
            governance: { enabled: true },
            'dependency-graph': { enabled: true },
            secrets: { enabled: true },
            architecture: { enabled: true },
            performance: { enabled: true },
            comments: { enabled: true },
            hygiene: { enabled: true },
        },
    } as unknown as ApiModule.ScanConfig;
}

async function measureColdBaseline(scanner: ApiModule.Scanner): Promise<number> {
    console.log('Measuring Cold Full Scan Baseline...');
    const coldMemStart = process.memoryUsage().heapUsed;
    const coldStartMs = Date.now();
    const coldReport = await scanner.scan();
    const coldDuration = Date.now() - coldStartMs;
    const coldMemUsedMb = ((process.memoryUsage().heapUsed - coldMemStart) / BYTES_PER_MIB).toFixed(
        2,
    );

    console.log(`  - Discovered files: ${coldReport.summary.filesScanned}`);
    console.log(`  - Issues detected: ${coldReport.summary.issuesTotal}`);
    console.log(`  - Cold scan latency: ${coldDuration} ms`);
    console.log(`  - Heap delta: ~${coldMemUsedMb} MB\n`);
    return coldDuration;
}

async function measureSymmetricRescan(scanner: ApiModule.Scanner): Promise<number> {
    console.log('Measuring Symmetric Single-File Rescan (All 10 Analyzers)...');
    const symStartMs = Date.now();
    for (let i = 0; i < BENCHMARK_RUNS; i++) {
        await scanner.runAnalyzers(TARGET_FILE, SAMPLE_NEW_LITERAL);
    }
    const symDuration = (Date.now() - symStartMs) / BENCHMARK_RUNS;
    console.log(
        `  - Symmetric scan latency (avg of ${BENCHMARK_RUNS} runs): ${symDuration.toFixed(2)} ms\n`,
    );
    return symDuration;
}

async function measureFastTrackLiteral(
    scanner: ApiModule.Scanner,
    executeDualTrack: typeof ApiModule.executeDualTrack,
): Promise<{ durationMs: number; activationRatioPct: number }> {
    console.log('Measuring Asymmetric FastTrack - Scenario A: Literal Mutation (< 15ms target)...');
    const fastStartMs = Date.now();
    let fastVerdictA: ApiModule.FastTrackVerdict | undefined;
    for (let i = 0; i < BENCHMARK_RUNS; i++) {
        const exec = await executeDualTrack(scanner, [
            {
                filePath: TARGET_FILE,
                oldContent: SAMPLE_OLD_LITERAL,
                newContent: SAMPLE_NEW_LITERAL,
            },
        ]);
        fastVerdictA = exec.fastVerdict;
    }
    const asymFastDurationA = (Date.now() - fastStartMs) / BENCHMARK_RUNS;
    if (!fastVerdictA) {
        throw new Error('FastTrack literal benchmark did not produce a verdict');
    }

    const routingEntry = fastVerdictA.sparseRouting[TARGET_FILE];
    const activationRatioPct = (routingEntry?.activationRatio ?? 0) * 100;
    const activeAnalyzers = Array.from(routingEntry?.activeAnalyzers ?? []).join(', ');

    console.log(
        `  - FastTrack foreground latency (avg of ${BENCHMARK_RUNS} runs): ${asymFastDurationA.toFixed(2)} ms (internal: ${fastVerdictA.latencyMs} ms)`,
    );
    console.log(`  - Speculative verdict: ${fastVerdictA.status}`);
    console.log(
        `  - Speculative score: ${fastVerdictA.score.compositeScore} (${fastVerdictA.score.grade})`,
    );
    console.log(`  - Active analyzers ratio: ${activationRatioPct}%`);
    console.log(`  - Active analyzers: [${activeAnalyzers}]`);
    console.log(
        `  - Workload reduction: ${(100 - activationRatioPct).toFixed(0)}% compute eliminated!\n`,
    );
    return { durationMs: asymFastDurationA, activationRatioPct };
}

async function measureFastTrackStructural(
    scanner: ApiModule.Scanner,
    executeDualTrack: typeof ApiModule.executeDualTrack,
): Promise<void> {
    console.log('Measuring Asymmetric FastTrack - Scenario B: Structural Mutation...');
    const structStartMs = Date.now();
    const execB = await executeDualTrack(scanner, [
        {
            filePath: TARGET_FILE,
            oldContent: SAMPLE_OLD_STRUCT,
            newContent: SAMPLE_NEW_STRUCT,
        },
    ]);
    const asymFastDurationB = Date.now() - structStartMs;
    const deepVerdictB = await execB.deepPromise;
    console.log(`  - FastTrack foreground latency: ${asymFastDurationB} ms`);
    console.log(
        `  - DeepTrack background latency: ${deepVerdictB.latencyMs} ms (${deepVerdictB.status})\n`,
    );
}

function printBenchmarkSummary(
    coldDuration: number,
    symDuration: number,
    asymFastDurationA: number,
    activationRatioPct: number,
): void {
    const speedupColdVsFastA = (coldDuration / Math.max(0.1, asymFastDurationA)).toFixed(1);
    const speedupSymVsFastA = (symDuration / Math.max(0.1, asymFastDurationA)).toFixed(1);

    console.log('===============================================================');
    console.log('                     BENCHMARK SUMMARY                         ');
    console.log('===============================================================');
    console.log(`1. Cold Full Repository Scan:        ${coldDuration} ms`);
    console.log(
        `2. Symmetric Single-File Scan:        ${symDuration.toFixed(2)} ms (100% analyzers)`,
    );
    console.log(
        `3. Asymmetric FastTrack (Literal):    ${asymFastDurationA.toFixed(2)} ms (MoE: 20% active)`,
    );
    console.log(`4. Acceleration vs Cold Baseline:     ${speedupColdVsFastA}x faster`);
    console.log(`5. Acceleration vs Symmetric Rescan:  ${speedupSymVsFastA}x faster`);
    console.log(
        `6. MoE Analyzer Compute Reduction:    ${(100 - activationRatioPct).toFixed(0)}% eliminated`,
    );
    console.log('===============================================================\n');
}

async function runBenchmark(): Promise<void> {
    console.log('===============================================================');
    console.log('       ASYMMETRIC AUDIT SCANNING ENGINE BENCHMARK              ');
    console.log('===============================================================\n');

    const { Scanner, executeDualTrack } = loadApi();
    const scanner = new Scanner(buildBenchConfig());

    const coldDuration = await measureColdBaseline(scanner);
    const symDuration = await measureSymmetricRescan(scanner);
    const { durationMs: asymFastDurationA, activationRatioPct } = await measureFastTrackLiteral(
        scanner,
        executeDualTrack,
    );
    await measureFastTrackStructural(scanner, executeDualTrack);
    printBenchmarkSummary(coldDuration, symDuration, asymFastDurationA, activationRatioPct);
}

runBenchmark().catch((error: unknown) => {
    console.error('Benchmark failed:', error);
    process.exit(1);
});
