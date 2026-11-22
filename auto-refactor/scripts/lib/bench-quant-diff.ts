/**
 * Module: Verification Helper — Empirical Diff Scaling Benchmarks (Sections 1-4)
 * File Path: scripts/lib/bench-quant-diff.ts
 * Architecture Role: Houses synthetic corpus generation, median timing, and diff-scaling
 *     sections (1-4) for `scripts/bench-quant.ts`.
 * Dependencies & Triggers: Consumes loaded `dist/api` and `dist/core/ast/utf8` modules;
 *     imported by `scripts/bench-quant.ts` and `scripts/lib/bench-quant-vector.ts`.
 * Responsibilities: Generate paired synthetic TS sources, compute median hrtime durations,
 *     and print Sections 1-4 of the empirical benchmark suite.
 * Exit Semantics & Design Rationale: Advisory measurement printers; propagates errors to
 *     the top-level runner.
 */

import type * as ApiModule from '../../dist/api';
import type * as Utf8Module from '../../dist/core/ast/utf8';

/** Loaded built-dist handles consumed by quantitative benchmark sections. */
export interface QuantDistModules {
    api: typeof ApiModule;
    utf8: typeof Utf8Module;
}

/**
 * Generate a paired TypeScript-like synthetic corpus with configurable edit spacing.
 *
 * @param lineCount - Total number of lines in each generated source.
 * @param editSpacing - Line stride between mutated function definitions.
 * @returns Original and mutated synthetic source strings.
 */
export function generateSyntheticSource(
    lineCount: number,
    editSpacing = 50,
): { oldContent: string; newContent: string } {
    const oldLines: string[] = [];
    const newLines: string[] = [];

    for (let lineIdx = 1; lineIdx <= lineCount; lineIdx++) {
        if (lineIdx % editSpacing === 0) {
            oldLines.push(
                `  function calculateMetric_${lineIdx}(val: number): number { return val * 10; }`,
            );
            newLines.push(
                `  function calculateMetric_${lineIdx}(val: number): number { return val * 42 + 100; }`,
            );
        } else {
            oldLines.push(
                `  const staticConfigEntry_${lineIdx} = "system_setting_value_${lineIdx}";`,
            );
            newLines.push(
                `  const staticConfigEntry_${lineIdx} = "system_setting_value_${lineIdx}";`,
            );
        }
    }

    return {
        oldContent: oldLines.join('\n'),
        newContent: newLines.join('\n'),
    };
}

/**
 * Execute an operation across warmup and timed rounds and return its median duration in ms.
 *
 * @param operation - Synchronous benchmark body to time.
 * @param warmup - Number of unmeasured warmup executions.
 * @param runs - Number of timed executions used to compute the median.
 * @returns Median wall duration in milliseconds.
 */
export function measureMedianMs(operation: () => void, warmup = 3, runs = 10): number {
    for (let idx = 0; idx < warmup; idx++) operation();
    const durations: number[] = [];
    for (let idx = 0; idx < runs; idx++) {
        const startNs = process.hrtime.bigint();
        operation();
        const endNs = process.hrtime.bigint();
        durations.push(Number(endNs - startNs) / 1e6);
    }
    durations.sort((durationA, durationB) => durationA - durationB);
    return durations[Math.floor(durations.length / 2)] ?? 0;
}

function sliceLinesFromStarts(content: string, starts: readonly number[]): string[] {
    const lines: string[] = [];
    for (let idx = 0; idx < starts.length; idx++) {
        const nextStart = starts[idx + 1];
        lines.push(content.slice(starts[idx], nextStart ? nextStart - 1 : content.length));
    }
    return lines;
}

function buildDisjointLines(prefix: string, count: number): string[] {
    const lines: string[] = [];
    for (let idx = 0; idx < count; idx++) {
        lines.push(`${prefix}${idx}`);
    }
    return lines;
}

function printMultiScaleTable(api: typeof ApiModule): void {
    console.log('1. Multi-Scale Diff Execution Time (Median of 10 runs):');
    console.log('----------------------------------------------------------------');
    console.log('Scale (Lines) | Myers (ms) | FastDiff (ms) | Speedup Factor');
    console.log('----------------------------------------------------------------');

    for (const count of [100, 500, 1500, 5000]) {
        const { oldContent, newContent } = generateSyntheticSource(count);
        const oldIdx = api.computeLineStartsAndHashes(oldContent);
        const newIdx = api.computeLineStartsAndHashes(newContent);
        const oldLines = sliceLinesFromStarts(oldContent, oldIdx.starts);
        const newLines = sliceLinesFromStarts(newContent, newIdx.starts);

        const tMyers = measureMedianMs(
            () => api.myersDiff(oldLines, newLines, oldIdx.hashes, newIdx.hashes),
            2,
            5,
        );
        const tFast = measureMedianMs(
            () => api.fastDiff(oldLines, newLines, oldIdx.hashes, newIdx.hashes),
            2,
            5,
        );
        const speedup = (tMyers / tFast).toFixed(2);
        console.log(
            `${String(count).padEnd(13)} | ${tMyers.toFixed(3).padEnd(10)} | ${tFast.toFixed(3).padEnd(13)} | ${speedup}x`,
        );
    }
}

/**
 * Run Sections 1-4 (multi-scale diff, disjoint worst case, indexing, dispersed edits).
 *
 * @param api - Loaded `dist/api` module handle.
 * @returns Generated 5000-line corpus pair reused by SWAR vector sections.
 */
export function runDiffScalingSections(api: typeof ApiModule): {
    oldContent: string;
    newContent: string;
} {
    printMultiScaleTable(api);

    console.log('\n2. Myers Disjoint Worst-Case (Zero Common Lines):');
    console.log('----------------------------------------------------------------');
    const a256 = buildDisjointLines('old_disjoint_line_alpha_', 256);
    const b256 = buildDisjointLines('new_disjoint_line_beta_', 256);
    const tDisjoint256 = measureMedianMs(() => api.myersDiff(a256, b256), 2, 5);

    const a1000 = buildDisjointLines('old_disjoint_line_gamma_', 1000);
    const b1000 = buildDisjointLines('new_disjoint_line_delta_', 1000);
    const tDisjoint1000 = measureMedianMs(() => api.myersDiff(a1000, b1000), 2, 5);

    console.log(
        `- 256 lines completely disjoint (Baseline 9.09ms) : ${tDisjoint256.toFixed(3)} ms`,
    );
    console.log(
        `- 1000 lines completely disjoint (Baseline 40.17ms): ${tDisjoint1000.toFixed(3)} ms`,
    );

    console.log('\n3. computeLineStartsAndHashes Single-Pass vs computeEditRanges:');
    console.log('----------------------------------------------------------------');
    const src5000 = generateSyntheticSource(5000);
    const tSinglePass = measureMedianMs(
        () => api.computeLineStartsAndHashes(src5000.oldContent),
        5,
        10,
    );
    const tRangesWithOps = measureMedianMs(
        () => api.computeEditRangesWithOps(src5000.oldContent, src5000.newContent),
        5,
        10,
    );
    const tHunks = measureMedianMs(
        () => api.computeDetailedHunks(src5000.oldContent, src5000.newContent),
        5,
        10,
    );

    console.log(`- Single-pass line starts + hashes (5000 lines): ${tSinglePass.toFixed(3)} ms`);
    console.log(
        `- computeEditRangesWithOps (5000 lines, total)  : ${tRangesWithOps.toFixed(3)} ms`,
    );
    console.log(`- computeDetailedHunks (5000 lines, total)      : ${tHunks.toFixed(3)} ms`);

    console.log('\n4. Dispersed 10-Edit vs 1-Edit on 5000 Lines:');
    console.log('----------------------------------------------------------------');
    const src1Edit = generateSyntheticSource(5000, 5000);
    const src10Edit = generateSyntheticSource(5000, 500);
    const t1Edit = measureMedianMs(
        () => api.computeEditRanges(src1Edit.oldContent, src1Edit.newContent),
        5,
        10,
    );
    const t10Edit = measureMedianMs(
        () => api.computeEditRanges(src10Edit.oldContent, src10Edit.newContent),
        5,
        10,
    );
    console.log(`- 1-edit 5000 lines  : ${t1Edit.toFixed(3)} ms`);
    console.log(`- 10-edit 5000 lines (Baseline 63.28ms): ${t10Edit.toFixed(3)} ms`);
    return src5000;
}
