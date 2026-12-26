#!/usr/bin/env node
/**
 * Module: Verification Harness — Fastpath Projection Equivalence Gate & A/B Benchmark
 * File Path: scripts/bench-fastpath.ts
 * Architecture Role: Dual-mode entry point: a CI-friendly equivalence gate for the
 *     AR_FASTPATH projection path and a standalone wall-clock/per-file benchmark.
 * Dependencies & Triggers: `npm run fastpath-check`/`fastpath-bench` or manual
 *     `node scripts/dist/bench-fastpath.js [--check] [--oxc] [--iters=N]
 *     [--corpus=light|heavy]` on a built dist; delegates fixture parity to
 *     `./lib/bench-fastpath-check` and 1001-file corpus setup to `./lib/bench-fastpath-corpus`.
 * Responsibilities: In --check mode compare normalized issue+fileMetric output of
 *     AR_FASTPATH=0/1 scans under the ModeA and ModeB configs for the oxc parser;
 *     otherwise build the light/heavy corpora, report strictly interleaved workers=4 wall
 *     medians, and time materialized parse+runStreaming vs projected runStreamingProjected.
 * Exit Semantics & Design Rationale: --check exits 1 on any fixture divergence and 0 on
 *     equality; benchmark failures reject and exit 1. Equivalence is gated hard while
 *     timings stay advisory, so machine-load noise cannot break CI.
 */

import { spawnSync } from 'child_process';
import * as fs from 'fs';
import * as nodeModule from 'module';
import * as os from 'os';
import * as path from 'path';
import type * as ComplexityModule from '../dist/analyzers/complexity';
import type * as ConstantsModule from '../dist/analyzers/constants';
import type * as LargeFileModule from '../dist/analyzers/large-file';
import type * as MultilangModule from '../dist/core/ast/multilang';
import type * as OxcAdapterModule from '../dist/core/ast/oxc-adapter';
import type * as TraverseModule from '../dist/core/ast/traverse';
import type * as TypesModule from '../dist/core/types';
import type * as LineStatsModule from '../dist/utils/linestats';
import { checkFastpathFixtures } from './lib/bench-fastpath-check';
import {
    buildFastpathCorpus,
    generateHeavyFileContent,
    generateLightFileContent,
} from './lib/bench-fastpath-corpus';

const loadDistModule = nodeModule.createRequire(__filename);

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
process.env.NODE_PATH = path.join(ROOT, 'node_modules');
const moduleInternals = nodeModule as unknown as { Module?: { _initPaths?: () => void } };
moduleInternals.Module?._initPaths?.();

const BENCH_ROOT = path.join(os.tmpdir(), 'ar-fp-bench');
const LIGHT_CORPUS_DIR = path.join(BENCH_ROOT, 'light');
const HEAVY_CORPUS_DIR = path.join(BENCH_ROOT, 'heavy');
const CORPUS_FILE_COUNT = 1001;
const BENCH_WORKERS = 4;

const ARGS = process.argv.slice(2);
const CHECK_MODE = ARGS.includes('--check');
const USE_OXC = ARGS.includes('--oxc');
const ITERATION_COUNT = parseInt(
    ARGS.find((arg) => arg.startsWith('--iters='))?.split('=')[1] ?? '5',
    10,
);
const CORPUS_SELECTION = ARGS.find((arg) => arg.startsWith('--corpus='))?.split('=')[1] ?? 'both';
const PARSER_NAME: TypesModule.ParserKind = 'oxc';

function computeMedianTime(durationList: readonly number[]): number {
    const sorted = [...durationList].sort((a, b) => a - b);
    return sorted[Math.floor(sorted.length / 2)] ?? 0;
}

function runScan(targetDir: string, fastpathMode: '0' | '1'): { wall: number; summary: string } {
    const startTime = performance.now();
    const apiPath = JSON.stringify(path.join(ROOT, 'dist', 'api'));
    const rootArg = JSON.stringify(targetDir);
    const configArg = JSON.stringify(path.join(targetDir, 'auto-refactor.config.json'));
    const parserArg = JSON.stringify(PARSER_NAME);
    const script = [
        `const { scan } = require(${apiPath});`,
        `scan({ root: ${rootArg}, configFile: ${configArg}, workers: ${BENCH_WORKERS}, format: 'json', logLevel: 'silent', parser: ${parserArg} })`,
        `  .then((rep) => process.stdout.write(JSON.stringify({ files: rep.summary.filesScanned, issues: rep.summary.issuesTotal })))`,
        `  .catch((e) => { console.error(e); process.exit(1); });`,
    ].join('\n');
    const scanProcess = spawnSync(process.execPath, ['-e', script], {
        env: { ...process.env, AR_FASTPATH: fastpathMode },
        cwd: ROOT,
        encoding: 'utf8',
    });
    if (scanProcess.status !== 0) {
        throw new Error(`scan failed (AR_FASTPATH=${fastpathMode}): ${scanProcess.stderr}`);
    }
    return { wall: performance.now() - startTime, summary: scanProcess.stdout.trim() };
}

function buildStreamingEntries(
    contextHelper: (options: Record<string, unknown>) => TypesModule.AnalyzerContext,
): TraverseModule.StreamingEntry[] {
    const { ConstantsAnalyzer } = loadDistModule(
        path.join(ROOT, 'dist', 'analyzers', 'constants'),
    ) as typeof ConstantsModule;
    const { LargeFileAnalyzer } = loadDistModule(
        path.join(ROOT, 'dist', 'analyzers', 'large-file'),
    ) as typeof LargeFileModule;
    const { ComplexityAnalyzer } = loadDistModule(
        path.join(ROOT, 'dist', 'analyzers', 'complexity'),
    ) as typeof ComplexityModule;
    const { FileMetricCollector } = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'traverse'),
    ) as typeof TraverseModule;

    return [
        {
            analyzer: new ConstantsAnalyzer(),
            ctx: contextHelper({
                magicNumberMin: 2,
                duplicateLiteralThreshold: 3,
                hardcodedStringMinLength: 3,
            }),
        },
        {
            analyzer: new LargeFileAnalyzer(),
            ctx: contextHelper({ fileLinesWarn: 50, fileLinesFail: 100, fileFunctionsWarn: 5 }),
        },
        {
            analyzer: new ComplexityAnalyzer(),
            ctx: contextHelper({ complexityWarn: 5, complexityFail: 10 }),
        },
        { analyzer: new FileMetricCollector(), ctx: contextHelper({}) },
    ];
}

function measurePerFileMeanMs(iterations: number, runPass: () => void): number {
    const startMs = performance.now();
    for (let idx = 0; idx < iterations; idx++) {
        runPass();
    }
    return (performance.now() - startMs) / iterations;
}

/** In-process per-file table: parse+runStreaming vs project+runStreamingProjected. */
function measurePerFileProjection(
    targetDir: string,
    corpusLabel: string,
): { mat: number; proj: number; delta: number } {
    const fileContent = fs.readFileSync(path.join(targetDir, 'f0.ts'), 'utf8');
    const { OxcAdapter } = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'oxc-adapter'),
    ) as typeof OxcAdapterModule;
    const { runStreaming, runStreamingProjected, tryCreateProjector } = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'traverse'),
    ) as typeof TraverseModule;
    const { countLineStats } = loadDistModule(
        path.join(ROOT, 'dist', 'utils', 'linestats'),
    ) as typeof LineStatsModule;

    const adapterInstance = new OxcAdapter();
    const scanConfig = { failOnAnalyzerError: false } as unknown as TypesModule.ScanConfig;
    const lineStats = countLineStats(fileContent);
    const makeContext = (options: Record<string, unknown>): TypesModule.AnalyzerContext => ({
        filePath: 'f0.ts',
        content: fileContent,
        root: null as unknown as MultilangModule.NormalizedNode,
        adapter: adapterInstance,
        config: scanConfig,
        options,
        lineStats,
    });

    const analyzerNames = ['constants', 'large-file', 'complexity'];
    process.env.AR_FASTPATH = '1';
    const sampleIterations = 60;

    const runMaterialized = (): void => {
        const ast = adapterInstance.parse(fileContent, 'f0.ts');
        runStreaming(adapterInstance, ast.root, buildStreamingEntries(makeContext));
    };
    const runProjected = (): void => {
        const projector = tryCreateProjector(
            adapterInstance,
            fileContent,
            'f0.ts',
            analyzerNames,
            0,
        );
        if (!projector) throw new Error('tryCreateProjector returned null in fastpath benchmark');
        runStreamingProjected(projector, buildStreamingEntries(makeContext));
    };

    for (let warmup = 0; warmup < 3; warmup++) {
        runMaterialized();
        runProjected();
    }

    const meanMatMs = measurePerFileMeanMs(sampleIterations, runMaterialized);
    const meanProjMs = measurePerFileMeanMs(sampleIterations, runProjected);
    const deltaPct = ((meanProjMs - meanMatMs) / meanMatMs) * 100;

    console.log(
        `  ${corpusLabel.padEnd(8)} ${String(fileContent.length).padStart(6)}B  mat=${meanMatMs.toFixed(3)}ms  proj=${meanProjMs.toFixed(3)}ms  Δ=${deltaPct >= 0 ? '+' : ''}${deltaPct.toFixed(1)}%`,
    );
    return { mat: meanMatMs, proj: meanProjMs, delta: deltaPct };
}

async function benchCorpus(
    targetDir: string,
    corpusLabel: string,
    fileCount: number,
): Promise<{ m0: number; m1: number; delta: number }> {
    const collected: Record<'0' | '1', number[]> = { '0': [], '1': [] };
    for (let iter = 0; iter < ITERATION_COUNT; iter++) {
        const modes: ReadonlyArray<'0' | '1'> = iter % 2 === 0 ? ['0', '1'] : ['1', '0'];
        for (const mode of modes) {
            const { wall, summary } = runScan(targetDir, mode);
            collected[mode].push(wall);
            process.stderr.write(
                `  [${corpusLabel}] round ${iter + 1} AR_FASTPATH=${mode}: ${wall.toFixed(1)}ms (${summary})\n`,
            );
        }
    }
    const medianFastpathOffMs = computeMedianTime(collected['0']);
    const medianFastpathOnMs = computeMedianTime(collected['1']);
    const deltaPct = ((medianFastpathOnMs - medianFastpathOffMs) / medianFastpathOffMs) * 100;
    const workerSummary = `w${String(BENCH_WORKERS)}`;
    console.log(
        `\n[bench-fastpath] ${corpusLabel} (${fileCount} files, ${workerSummary}, ${ITERATION_COUNT} interleaved runs):`,
    );
    console.log(
        `  AR_FASTPATH=0 median: ${medianFastpathOffMs.toFixed(1)}ms   AR_FASTPATH=1 median: ${medianFastpathOnMs.toFixed(1)}ms   Δ=${deltaPct >= 0 ? '+' : ''}${deltaPct.toFixed(1)}%`,
    );
    return { m0: medianFastpathOffMs, m1: medianFastpathOnMs, delta: deltaPct };
}

async function main(): Promise<void> {
    if (CHECK_MODE) {
        const isSuccess = await checkFastpathFixtures(ROOT, USE_OXC, PARSER_NAME);
        process.exit(isSuccess ? 0 : 1);
    }

    const lightBytes =
        CORPUS_SELECTION !== 'heavy'
            ? buildFastpathCorpus(LIGHT_CORPUS_DIR, generateLightFileContent, CORPUS_FILE_COUNT)
            : null;
    const heavyBytes =
        CORPUS_SELECTION !== 'light'
            ? buildFastpathCorpus(HEAVY_CORPUS_DIR, generateHeavyFileContent, CORPUS_FILE_COUNT)
            : null;
    if (lightBytes) {
        console.log(
            `[bench-fastpath] corpus light (${PARSER_NAME}): ${CORPUS_FILE_COUNT} files, avg ~${lightBytes}B`,
        );
    }
    if (heavyBytes) {
        console.log(
            `[bench-fastpath] corpus heavy (${PARSER_NAME}): ${CORPUS_FILE_COUNT} files, avg ~${heavyBytes}B`,
        );
    }

    console.log(`\n[bench-fastpath] per-file (in-process, Mode B, ${PARSER_NAME}):`);
    if (lightBytes) measurePerFileProjection(LIGHT_CORPUS_DIR, 'light');
    if (heavyBytes) measurePerFileProjection(HEAVY_CORPUS_DIR, 'heavy');

    if (CORPUS_SELECTION !== 'heavy') {
        await benchCorpus(LIGHT_CORPUS_DIR, 'light', CORPUS_FILE_COUNT);
    }
    if (CORPUS_SELECTION !== 'light') {
        await benchCorpus(HEAVY_CORPUS_DIR, 'heavy', CORPUS_FILE_COUNT);
    }
    console.log('\n[bench-fastpath] DONE');
}

main().catch((errorInstance: unknown) => {
    console.error(errorInstance);
    process.exit(1);
});
