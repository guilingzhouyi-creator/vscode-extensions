/**
 * Module: Verification Harness — Oxc Mode A Per-File Projection Micro-Benchmark
 * File Path: scripts/bench-oxc-modea.ts
 * Architecture Role: Standalone micro-benchmark that drives the OxcAdapter and the
 *     projection traversal directly instead of going through the scan CLI or dist/api.
 * Dependencies & Triggers: `npm run bench-oxc-modea` or manual
 *     `node scripts/dist/bench-oxc-modea.js` on a built dist; reads the light/heavy f0.ts
 *     fixtures under `<os.tmpdir()>/ar-fp-bench` and patches NODE_PATH so dist modules
 *     resolve the repository's node_modules.
 * Responsibilities: Under AR_FASTPATH=1, warm both paths, then time 80 materialized
 *     parse+runStreaming rounds against tryCreateProjector+runStreamingProjected rounds
 *     for ConstantsAnalyzer and LargeFileAnalyzer only (complexity disabled); print the
 *     per-fixture milliseconds and projection delta; return { mat, proj, delta }.
 * Exit Semantics & Design Rationale: No catch handler and no explicit exit code: a
 *     missing fixture or unavailable native binding throws and exits non-zero, while a
 *     complete run exits 0. Fixtures are a precondition, so failing loudly is correct.
 */

import * as fs from 'fs';
import * as nodeModule from 'module';
import * as os from 'os';
import * as path from 'path';
import type * as ConstantsModule from '../dist/analyzers/constants';
import type * as LargeFileModule from '../dist/analyzers/large-file';
import type * as MultilangModule from '../dist/core/ast/multilang';
import type * as OxcAdapterModule from '../dist/core/ast/oxc-adapter';
import type * as TraverseModule from '../dist/core/ast/traverse';
import type * as TypesModule from '../dist/core/types';
import type * as LineStatsModule from '../dist/utils/linestats';

const SAMPLE_ITERATIONS = 80;
const WARMUP_ITERATIONS = 3;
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

function measureMeanMs(iterations: number, runPass: () => void): number {
    const startMs = performance.now();
    for (let iterIdx = 0; iterIdx < iterations; iterIdx++) {
        runPass();
    }
    return (performance.now() - startMs) / iterations;
}

function buildModeAEntries(
    adapter: OxcAdapterModule.OxcAdapter,
    content: string,
    lineStats: { lines: number; nonBlankLines: number },
): TraverseModule.StreamingEntry[] {
    const { FileMetricCollector } = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'traverse'),
    ) as typeof TraverseModule;
    const { ConstantsAnalyzer } = loadDistModule(
        path.join(ROOT, 'dist', 'analyzers', 'constants'),
    ) as typeof ConstantsModule;
    const { LargeFileAnalyzer } = loadDistModule(
        path.join(ROOT, 'dist', 'analyzers', 'large-file'),
    ) as typeof LargeFileModule;

    const scanConfig = { failOnAnalyzerError: false } as unknown as TypesModule.ScanConfig;
    const buildContext = (options: Record<string, unknown>): TypesModule.AnalyzerContext => ({
        filePath: 'f0.ts',
        content,
        root: null as unknown as MultilangModule.NormalizedNode,
        adapter,
        config: scanConfig,
        options,
        lineStats,
    });

    return [
        {
            analyzer: new ConstantsAnalyzer(),
            ctx: buildContext({
                magicNumberMin: 2,
                duplicateLiteralThreshold: 3,
                hardcodedStringMinLength: 3,
            }),
        },
        {
            analyzer: new LargeFileAnalyzer(),
            ctx: buildContext({ fileLinesWarn: 50, fileLinesFail: 100, fileFunctionsWarn: 5 }),
        },
        { analyzer: new FileMetricCollector(), ctx: buildContext({}) },
    ];
}

function runModeABench(
    content: string,
    label: string,
): { mat: number; proj: number; delta: number } {
    const { OxcAdapter } = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'oxc-adapter'),
    ) as typeof OxcAdapterModule;
    const { runStreaming, runStreamingProjected, tryCreateProjector } = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'traverse'),
    ) as typeof TraverseModule;
    const { countLineStats } = loadDistModule(
        path.join(ROOT, 'dist', 'utils', 'linestats'),
    ) as typeof LineStatsModule;

    const adapter = new OxcAdapter();
    const lineStats = countLineStats(content);
    const analyzerNames = ['constants', 'large-file'];
    process.env.AR_FASTPATH = '1';

    const runMaterialized = (): void => {
        const ast = adapter.parse(content, 'f0.ts');
        runStreaming(adapter, ast.root, buildModeAEntries(adapter, content, lineStats));
    };
    const runProjected = (): void => {
        const projector = tryCreateProjector(adapter, content, 'f0.ts', analyzerNames, 0);
        if (!projector) throw new Error('tryCreateProjector returned null in Mode A benchmark');
        runStreamingProjected(projector, buildModeAEntries(adapter, content, lineStats));
    };

    for (let warmupIdx = 0; warmupIdx < WARMUP_ITERATIONS; warmupIdx++) {
        runMaterialized();
        runProjected();
    }

    const mat = measureMeanMs(SAMPLE_ITERATIONS, runMaterialized);
    const proj = measureMeanMs(SAMPLE_ITERATIONS, runProjected);
    const delta = ((proj - mat) / mat) * 100;
    console.log(
        `  ${label.padEnd(8)} ${String(content.length).padStart(6)}B  mat=${mat.toFixed(3)}ms  proj=${proj.toFixed(3)}ms  Δ=${delta >= 0 ? '+' : ''}${delta.toFixed(1)}%`,
    );
    return { mat, proj, delta };
}

function main(): void {
    const benchBaseDir = path.join(os.tmpdir(), 'ar-fp-bench');
    const lightContent = fs.readFileSync(path.join(benchBaseDir, 'light', 'f0.ts'), 'utf8');
    const heavyContent = fs.readFileSync(path.join(benchBaseDir, 'heavy', 'f0.ts'), 'utf8');
    console.log('[Mode A per-file, parser=oxc]');
    runModeABench(lightContent, 'light');
    runModeABench(heavyContent, 'heavy');
}

main();
