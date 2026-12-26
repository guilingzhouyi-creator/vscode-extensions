#!/usr/bin/env node
/**
 * Module: Verification Harness — Native Performance Matrix Benchmark
 * File Path: scripts/bench-performance-matrix.ts
 * Architecture Role: Measures, evaluates, and reports the multidimensional performance matrix
 *   for compiled Rust native kernels across scale dimensions.
 * Dependencies & Triggers: Consumes dist/core/native;
 *   invoked via `node scripts/dist/bench-performance-matrix.js`.
 * Responsibilities:
 *   1. Benchmark clone block detection across varying LOC scales;
 *   2. Benchmark histogram line diff engine across varying line counts;
 *   3. Benchmark bit-parallel Myers and SimHash-64 vector operations;
 *   4. Output a structured Markdown performance matrix table.
 * Exit Semantics & Design Rationale: Exits 0 on completion; records wall-clock timings with I/O
 *   excluded to deliver deterministic profiling metrics.
 */

'use strict';

import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';

const loadBuiltModule = createRequire(__filename);
const { getNativeCoreStatus, nativeCore } = loadBuiltModule(
    '../../dist/core/native',
) as typeof import('../dist/core/native');

interface BenchmarkRow {
    operator: string;
    nativeMs: number;
    throughput: string;
}

/** Generate a mixed source corpus for native operator timing. */
function generateSourceCorpus(lineCount: number): string {
    const lines = [];
    for (let i = 0; i < lineCount; i++) {
        const mod = i % 8;
        switch (mod) {
            case 0:
                lines.push(`// Architecture governance comment for line index ${i}`);
                break;
            case 1:
                lines.push(`const symbol_alpha_${i} = "literal_string_payload_${i}_fixed";`);
                break;
            case 2:
                lines.push(`/* Multi-line comment block segment */ const value_${i} = ${i} * 31;`);
                break;
            case 3:
                lines.push(
                    `const template_${i} = \`multiline template row 1\nrow 2 \${value_${i}}\`;`,
                );
                break;
            case 4:
                lines.push(
                    `const regex_${i} = /sym_[0-9]+_[a-z]+/gi; const ratio_${i} = value_${i} / 3.14;`,
                );
                break;
            case 5:
                lines.push(
                    `function handlePipelineExecution_${i}(id: string, weight: number): boolean { return weight > ${i}; }`,
                );
                break;
            case 6:
                lines.push(`// 跨项目分层架构约束与性能度量探针`);
                break;
            case 7:
                lines.push(`const localizedMsg_${i} = '中文字符串与常量实体定义';`);
                break;
        }
    }
    return lines.join('\n');
}

/** Measure clone detection across the two source sizes. */
function measureCloneSuite(): BenchmarkRow[] {
    const scales = [
        { label: 'Medium (150 KB)', lines: 2500 },
        { label: 'Large (600 KB)', lines: 10000 },
    ];
    const rows = [];

    for (const scale of scales) {
        const corpus = generateSourceCorpus(scale.lines);
        nativeCore.detectCloneBlocks(corpus, 6);

        const iters = scale.lines > 5000 ? 5 : 15;
        const t0Native = performance.now();
        for (let i = 0; i < iters; i++) {
            nativeCore.detectCloneBlocks(corpus, 6);
        }
        const nativeMs = (performance.now() - t0Native) / iters;

        rows.push({
            operator: `Clone Detection (${scale.label})`,
            nativeMs,
            throughput: `${(scale.lines / Math.max(0.001, nativeMs)).toFixed(0)} lines/ms`,
        });
    }
    return rows;
}

/** Measure histogram diff over a deterministic sparse edit. */
function measureDiffSuite(): BenchmarkRow[] {
    const baseCorpus = generateSourceCorpus(2000);
    const modifiedCorpus = baseCorpus
        .split('\n')
        .map((line, idx) => (idx % 15 === 0 ? `// Modified at line ${idx}` : line))
        .join('\n');

    nativeCore.computeHistogramDiff(baseCorpus, modifiedCorpus);

    const iters = 20;
    const t0Native = performance.now();
    for (let i = 0; i < iters; i++) {
        nativeCore.computeHistogramDiff(baseCorpus, modifiedCorpus);
    }
    const nativeMs = (performance.now() - t0Native) / iters;

    return [
        {
            operator: 'Histogram Diff (2,000 lines, 133 hunks)',
            nativeMs,
            throughput: `${(2000 / Math.max(0.001, nativeMs)).toFixed(0)} lines/ms`,
        },
    ];
}

/** Measure bit-parallel distance and SimHash. */
function measureVectorMathSuite(): BenchmarkRow[] {
    const iters = 2000;
    const pattern = new Uint32Array([0xabcdef01, 0x23456789]);
    const text = new Uint32Array([0xabcdef00, 0x23456780]);

    const t0Native = performance.now();
    for (let i = 0; i < iters; i++) {
        nativeCore.computeBitParallelDistance(pattern, text);
    }
    const nativeMyersMs = (performance.now() - t0Native) / iters;

    const tokens = Array.from({ length: 100 }, (_, i) => `identifier_token_${i % 15}`);
    const t0SimNative = performance.now();
    for (let i = 0; i < 500; i++) {
        nativeCore.computeSimHash64(tokens);
    }
    const nativeSimMs = (performance.now() - t0SimNative) / 500;

    return [
        {
            operator: 'Bit-Parallel Myers Distance (SWAR)',
            nativeMs: nativeMyersMs,
            throughput: `${(1 / Math.max(0.0001, nativeMyersMs / 1000)).toFixed(0)} ops/sec`,
        },
        {
            operator: 'SimHash-64 & POPCNT Vector',
            nativeMs: nativeSimMs,
            throughput: `${(1 / Math.max(0.0001, nativeSimMs / 1000)).toFixed(0)} ops/sec`,
        },
    ];
}

/** Print runtime information and the measured table. */
function run(): void {
    console.log(
        '========================================================================================',
    );
    console.log('       AUTO-REFACTOR COMPREHENSIVE PERFORMANCE & ACCELERATION MATRIX');
    console.log(
        '========================================================================================\n',
    );

    const status = getNativeCoreStatus();
    console.log(`[Runtime Environment] Active Engine: ${status.activeEngine} (${status.version})`);
    console.log(
        `[Native Core Availability] ${status.isNativeAvailable ? 'AVAILABLE (N-API loaded)' : 'UNAVAILABLE'}\n`,
    );

    const allRows = [...measureCloneSuite(), ...measureDiffSuite(), ...measureVectorMathSuite()];

    console.log(
        '| Operator / Workload Scale                      | Native (ms) | Throughput / Rate                 |',
    );
    console.log(
        '| :--------------------------------------------- | ----------: | :-------------------------------- |',
    );

    for (const r of allRows) {
        const operatorCell = r.operator.padEnd(46, ' ');
        const nat = r.nativeMs.toFixed(3).padStart(11, ' ');
        const throughputCell = r.throughput.padEnd(33, ' ');
        console.log(`| ${operatorCell} | ${nat} | ${throughputCell} |`);
    }

    console.log(
        '\n========================================================================================',
    );
    console.log(' PERFORMANCE MATRIX BENCHMARK COMPLETE');
    console.log(
        '========================================================================================',
    );
}

run();
