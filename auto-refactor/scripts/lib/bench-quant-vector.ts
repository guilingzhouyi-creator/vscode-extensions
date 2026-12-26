/**
 * Module: Verification Helper — Empirical SWAR, Scale & Graph Benchmarks (Sections 5-9)
 * File Path: scripts/lib/bench-quant-vector.ts
 * Architecture Role: Houses SWAR ASCII, Bit-Parallel Myers, 50k-line stress, 500-run
 *     throughput, and 1000-node dependency-graph benchmarks for `scripts/bench-quant.ts`.
 * Dependencies & Triggers: Consumes `./bench-quant-diff` helpers and loaded `dist/api` +
 *     `dist/core/ast/utf8` modules.
 * Responsibilities: Execute and print Sections 5-9 of the empirical benchmark suite.
 * Exit Semantics & Design Rationale: Advisory measurement printers; propagates errors to
 *     the top-level runner.
 */

import type * as ApiModule from '../../dist/api';
import {
    generateSyntheticSource,
    measureMedianMs,
    type QuantDistModules,
} from './bench-quant-diff';

/**
 * Run Sections 5-6 (64-bit SWAR ASCII scan and Bit-Parallel Myers acceleration).
 *
 * @param modules - Loaded `dist/api` and `dist/core/ast/utf8` handles.
 * @param src5000OldContent - 5000-line synthetic source used to construct the 550KB buffer.
 */
export function runSwarAndVectorSections(
    modules: QuantDistModules,
    src5000OldContent: string,
): void {
    const { api, utf8 } = modules;
    console.log('\n5. 64-bit SWAR ASCII Vector Scanning (8 Bytes/Cycle):');
    console.log('----------------------------------------------------------------');
    const asciiBuf = Buffer.from(src5000OldContent.repeat(2), 'utf8');
    const tSwarAscii = measureMedianMs(() => api.isPureAsciiSWAR64(asciiBuf), 10, 50);

    const dummyEdits = [
        {
            startLine: 10,
            oldEndLine: 12,
            newEndLine: 12,
            startByte: 100,
            oldEndByte: 150,
            newEndByte: 150,
        },
        {
            startLine: 50,
            oldEndLine: 52,
            newEndLine: 52,
            startByte: 1000,
            oldEndByte: 1050,
            newEndByte: 1050,
        },
    ];
    const tAsciiNormalize = measureMedianMs(
        () => utf8.normalizeEditRanges(dummyEdits, asciiBuf),
        10,
        50,
    );

    console.log(`- Buffer size                 : ${(asciiBuf.length / 1024).toFixed(1)} KB`);
    console.log(
        `- 64-bit SWAR isPureAscii     : ${tSwarAscii.toFixed(4)} ms (${(asciiBuf.length / 1024 / 1024 / (tSwarAscii / 1000)).toFixed(1)} MB/s throughput)`,
    );
    console.log(`- normalizeEditRanges (ASCII) : ${tAsciiNormalize.toFixed(4)} ms`);

    console.log('\n6. Bit-Parallel Myers (BPM) 64-bit Vector vs Standard Myers:');
    console.log('----------------------------------------------------------------');
    const pat64 = new Uint32Array(Array.from({ length: 64 }, (_, idx) => idx * 1337));
    const text64 = new Uint32Array(
        Array.from({ length: 64 }, (_, idx) => (idx % 5 === 0 ? idx * 9999 : idx * 1337)),
    );

    const tBpm = measureMedianMs(() => api.bitParallelMyers64Distance(pat64, text64), 20, 100);
    const patStrings = Array.from(pat64, String);
    const textStrings = Array.from(text64, String);
    const tStdMyers = measureMedianMs(() => api.myersDiff(patStrings, textStrings), 20, 100);

    console.log(
        `- 64-line Pattern Bit-Parallel Myers : ${tBpm.toFixed(4)} ms (${(tBpm * 1000).toFixed(1)} μs)`,
    );
    console.log(`- 64-line Standard Myers Graph Search: ${tStdMyers.toFixed(4)} ms`);
    console.log(`- Bit-Parallel Vector Speedup        : ${(tStdMyers / tBpm).toFixed(2)}x`);
}

/**
 * Run Sections 7-9 (50k-line stress, 500-run memory throughput, 1000-node DAG queries).
 *
 * @param api - Loaded `dist/api` module handle.
 */
export function runScaleAndGraphSections(api: typeof ApiModule): void {
    console.log('\n7. Ultra-Massive Scale Stress (50,000 Lines):');
    console.log('----------------------------------------------------------------');
    const src50k = generateSyntheticSource(50000, 1000);
    const t50kIndex = measureMedianMs(
        () => api.computeLineStartsAndHashes(src50k.oldContent),
        2,
        5,
    );
    const t50kFastDiff = measureMedianMs(
        () => api.computeEditRanges(src50k.oldContent, src50k.newContent),
        2,
        5,
    );

    console.log(
        `- 50,000 Lines File Size             : ${(src50k.oldContent.length / 1024 / 1024).toFixed(2)} MB`,
    );
    console.log(`- Single-Pass 50k Starts + Hashes    : ${t50kIndex.toFixed(2)} ms`);
    console.log(`- 50,000 Lines FastDiff (50 edits)   : ${t50kFastDiff.toFixed(2)} ms`);

    console.log('\n8. Memory & Throughput (500 Consecutive Diffs on 1500 lines):');
    console.log('----------------------------------------------------------------');
    const sample1500 = generateSyntheticSource(1500);
    if (global.gc) global.gc();

    const memBefore = process.memoryUsage().heapUsed;
    const startStamp = Date.now();
    for (let idx = 0; idx < 500; idx++) {
        api.computeDetailedHunks(sample1500.oldContent, sample1500.newContent, {
            contextLines: 3,
        });
    }
    const durationMs = Date.now() - startStamp;
    const memAfter = process.memoryUsage().heapUsed;
    const heapDeltaMb = ((memAfter - memBefore) / 1024 / 1024).toFixed(2);
    const throughput = ((500 / durationMs) * 1000).toFixed(1);

    console.log(`- 500 Diffs Total Duration           : ${durationMs} ms`);
    console.log(`- Throughput                         : ${throughput} diffs/sec`);
    console.log(`- Heap Delta After 500 Runs          : ${heapDeltaMb} MB`);

    console.log('\n9. Module Dependency Graph Scalability (1000 Nodes DAG):');
    console.log('----------------------------------------------------------------');
    const graph = new api.ModuleDependencyGraph();
    for (let idx = 0; idx < 1000; idx++) {
        const filePath = `src/module_${idx}.ts`;
        const imports = [
            `./module_${Math.max(0, idx - 1)}.ts`,
            `./module_${Math.max(0, idx - 2)}.ts`,
        ];
        const exportsList = [`exportSymbol_${idx}`, `helper_${idx}`];
        graph.registerModule(filePath, imports, exportsList);
    }

    const tQuery = measureMedianMs(() => graph.getAffectedFiles('src/module_0.ts', 10), 10, 50);
    const affected = graph.getAffectedFiles('src/module_0.ts', 10);

    console.log(`- Graph Size                         : ${graph.size()} modules`);
    console.log(`- Affected Downstream Count          : ${affected.length} files`);
    console.log(`- Query Latency                      : ${tQuery.toFixed(4)} ms`);
}
