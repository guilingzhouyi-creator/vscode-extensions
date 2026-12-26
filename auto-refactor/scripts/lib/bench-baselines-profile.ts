/**
 * Module: Verification Helper — Baseline Stage-4 Micro-Profiler
 * File Path: scripts/lib/bench-baselines-profile.ts
 * Architecture Role: Synthesizes the 200-function profiling fixture and measures raw
 *     TypeScript parsing, Oxc parsing, AST normalization, and `runStreaming` timings.
 * Dependencies & Triggers: Uses Node `module` and `path`; lazily requires `typescript`,
 *     `oxc-parser`, and built modules under `dist/` when `runStage4Profile` executes.
 * Responsibilities: Compute arithmetic mean durations, build analyzer streaming entries,
 *     and collect Stage 4 parser/traversal measurements for `scripts/bench-baselines.ts`.
 * Exit Semantics & Design Rationale: Parser or binding failures warn and return `null`
 *     for that sub-metric instead of throwing so partial measurements remain usable.
 */

import { createRequire } from 'node:module';
import * as path from 'node:path';
import type { LanguageAdapter, NormalizedNode } from '../../dist/core/ast/multilang';
import type { AnalyzerContext, ScanConfig } from '../../dist/core/types';
import { ROOT, type BenchmarkOptions } from './bench-baselines-corpus';

const loadModule = createRequire(__filename);

/** Per-stage parser and streaming traversal micro-timings collected in Stage 4. */
export interface ProfileMetrics {
    createSourceFile: number | null;
    parseTs: number | null;
    mapTs: number | null;
    parseOxc: number | null;
    mapOxc: number | null;
    runStreaming: number | null;
    materializationRatio: number | null;
}

function computeMean(valuesList: readonly number[]): number {
    return valuesList.reduce((acc, val) => acc + val, 0) / (valuesList.length || 1);
}

function synthesizeProfileFile(functions = 200): string {
    const parts = ['// synthetic profile corpus (bench-baselines stage4)'];
    for (let i = 0; i < functions; i++) {
        const thresholdA = (i * 3) % 100;
        const thresholdB = (i * 5) % 100;
        parts.push(
            `export function fn${i}(a: number, b: number): number {`,
            `  let acc = ${i};`,
            `  if (a > ${thresholdA}) {`,
            `    acc += ${thresholdA};`,
            `  }`,
            `  if (b < ${thresholdB}) {`,
            `    acc -= ${thresholdB};`,
            `  }`,
            `  for (let k = 0; k < ${i % 6}; k++) {`,
            `    acc += k * ${i % 10};`,
            `  }`,
            `  while (acc > 100000) acc -= 1000;`,
            `  return acc + ${i};`,
            `}`,
            '',
        );
    }
    return parts.join('\n');
}

function makeProfileEntries(
    content: string,
    config: ScanConfig,
    adapter: LanguageAdapter,
    root: NormalizedNode,
) {
    const { ConstantsAnalyzer } = loadModule(
        path.join(ROOT, 'dist', 'analyzers', 'constants'),
    ) as typeof import('../../dist/analyzers/constants');
    const { LargeFileAnalyzer } = loadModule(
        path.join(ROOT, 'dist', 'analyzers', 'large-file'),
    ) as typeof import('../../dist/analyzers/large-file');
    const { ComplexityAnalyzer } = loadModule(
        path.join(ROOT, 'dist', 'analyzers', 'complexity'),
    ) as typeof import('../../dist/analyzers/complexity');
    const { FileMetricCollector } = loadModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'traverse'),
    ) as typeof import('../../dist/core/ast/traverse');
    const { countLineStats } = loadModule(
        path.join(ROOT, 'dist', 'utils', 'linestats'),
    ) as typeof import('../../dist/utils/linestats');
    const lineStats = countLineStats(content);
    const buildContext = (options: Record<string, unknown>): AnalyzerContext => ({
        filePath: 'profile.ts',
        content,
        root,
        adapter,
        config,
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
            ctx: buildContext({ fileLinesWarn: 50, fileLinesFail: 800, fileFunctionsWarn: 15 }),
        },
        {
            analyzer: new ComplexityAnalyzer(),
            ctx: buildContext({ complexityWarn: 5, complexityFail: 12 }),
        },
        { analyzer: new FileMetricCollector(), ctx: buildContext({}) },
    ];
}

function measureMeanExecutionTime(iterationCount: number, targetFn: () => void): number {
    const elapsedDurations: number[] = [];
    for (let step = 0; step < iterationCount; step++) {
        const startTimestampMs = performance.now();
        targetFn();
        elapsedDurations.push(performance.now() - startTimestampMs);
    }
    return computeMean(elapsedDurations);
}

function runTypeScriptProfile(content: string, file: string, profileIters: number) {
    const tsCompiler = loadModule('typescript') as typeof import('typescript');
    const { OxcAdapter } = loadModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'oxc-adapter'),
    ) as typeof import('../../dist/core/ast/oxc-adapter');
    let rawParseDurationMs: number | null = null;
    try {
        rawParseDurationMs = measureMeanExecutionTime(profileIters, () =>
            tsCompiler.createSourceFile(file, content, tsCompiler.ScriptTarget.Latest, false),
        );
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[bench-baselines] stage4 createSourceFile 计时失败: ${msg}`);
    }

    const oxcAdapter = new OxcAdapter();
    const parseState: { ast: ReturnType<LanguageAdapter['parse']> | null } = { ast: null };
    let parseTsTime: number | null = null;
    try {
        parseTsTime = measureMeanExecutionTime(profileIters, () => {
            parseState.ast = oxcAdapter.parse(content, file);
        });
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[bench-baselines] stage4 OxcAdapter.parse 计时失败: ${msg}`);
    }

    const mapTsTime =
        parseTsTime != null && rawParseDurationMs != null ? parseTsTime - rawParseDurationMs : null;

    return {
        rawParseDurationMs,
        parseTsTime,
        mapTsTime,
        tsAdapter: oxcAdapter,
        tsAst: parseState.ast,
    };
}

function runOxcProfile(content: string, file: string, profileIters: number) {
    const { OxcAdapter } = loadModule(
        path.join(ROOT, 'dist', 'core', 'ast', 'oxc-adapter'),
    ) as typeof import('../../dist/core/ast/oxc-adapter');
    try {
        const oxcAdapter = new OxcAdapter();
        oxcAdapter.parse(content, file);
        const { parseSync } = loadModule('oxc-parser') as typeof import('oxc-parser', {
            with: { 'resolution-mode': 'import' },
        });
        const oxcOpts = { lang: 'ts', sourceType: 'unambiguous', preserveParens: true } as const;
        const parseOxc = measureMeanExecutionTime(profileIters, () =>
            parseSync(file, content, oxcOpts),
        );
        const oxcTotal = measureMeanExecutionTime(profileIters, () =>
            oxcAdapter.parse(content, file),
        );
        return { parseOxc, mapOxc: oxcTotal - parseOxc };
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[bench-baselines] stage4 oxc 不可用，跳过（默认 TS 路径不受影响）: ${msg}`);
        return { parseOxc: null, mapOxc: null };
    }
}

/**
 * Execute Stage 4 single-file parser and AST traversal profiling.
 *
 * Concurrency: Single-run async profiler; avoid concurrent calls to prevent timing races.
 *
 * @param opts - Parsed baseline CLI options supplying `profileIters`.
 * @returns Measured Stage 4 micro-timings and materialization ratio.
 */
export async function runStage4Profile(opts: BenchmarkOptions): Promise<ProfileMetrics> {
    const content = synthesizeProfileFile(200);
    const file = 'profile.ts';
    const { rawParseDurationMs, parseTsTime, mapTsTime, tsAdapter, tsAst } = runTypeScriptProfile(
        content,
        file,
        opts.profileIters,
    );

    let streamingDurationMs: number | null = null;
    let mappedRatio: number | null = null;
    if (tsAst) {
        const { runStreaming } = loadModule(
            path.join(ROOT, 'dist', 'core', 'ast', 'traverse'),
        ) as typeof import('../../dist/core/ast/traverse');
        const cfg = { failOnAnalyzerError: false } as ScanConfig;
        const entries = makeProfileEntries(content, cfg, tsAdapter, tsAst.root);
        try {
            streamingDurationMs = measureMeanExecutionTime(opts.profileIters, () =>
                runStreaming(tsAdapter, tsAst.root, entries),
            );
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err);
            console.warn(`[bench-baselines] stage4 runStreaming 计时失败: ${msg}`);
        }
        if (parseTsTime && mapTsTime != null && parseTsTime > 0) {
            mappedRatio = mapTsTime / parseTsTime;
        }
    }

    const { parseOxc, mapOxc } = runOxcProfile(content, file, opts.profileIters);

    return {
        createSourceFile: rawParseDurationMs,
        parseTs: parseTsTime,
        mapTs: mapTsTime,
        parseOxc,
        mapOxc,
        runStreaming: streamingDurationMs,
        materializationRatio: mappedRatio,
    };
}
