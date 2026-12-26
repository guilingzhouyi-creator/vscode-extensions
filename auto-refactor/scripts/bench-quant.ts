#!/usr/bin/env node
/**
 * Module: Verification Harness — Empirical Quantitative Benchmark Suite
 * File Path: scripts/bench-quant.ts
 * Architecture Role: Measurement-only harness over the built dist API; it reports
 *   hardware-aligned timings instead of gating any pass/fail threshold.
 * Dependencies & Triggers: `<root>/dist/api` and `<root>/dist/core/ast/utf8` bundles plus
 *   `./lib/bench-quant-diff` and `./lib/bench-quant-vector`; triggered by
 *   `npm run bench-quant` (`node scripts/dist/bench-quant.js`); `--expose-gc`
 *   strengthens the heap-delta measurement by enabling the explicit `global.gc()` call.
 * Responsibilities: Generate paired TypeScript-like sources at configurable edit
 *   spacing; warm up and take the median of repeated runs via process.hrtime;
 *   cover multi-scale Myers vs FastDiff, disjoint worst cases, single-pass line
 *   indexing, SWAR ASCII throughput (8 bytes/cycle), 64-bit Bit-Parallel Myers,
 *   50k-line scaling, 500-run memory throughput, and 1000-node dependency-graph
 *   queries.
 * Exit Semantics & Design Rationale: Exits 0 after printing all nine benchmark
 *   tables; exits 1 with 'Benchmark error:' if any measurement throws. Results stay
 *   advisory numbers so timing noise remains diagnosable rather than blocking CI.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as path from 'path';
import type * as ApiModule from '../dist/api';
import type * as Utf8Module from '../dist/core/ast/utf8';
import { runDiffScalingSections, type QuantDistModules } from './lib/bench-quant-diff';
import { runScaleAndGraphSections, runSwarAndVectorSections } from './lib/bench-quant-vector';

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

const PROJECT_ROOT = resolveProjectRoot(__dirname);

function loadQuantModules(): QuantDistModules {
    return {
        api: loadDistModule(path.join(PROJECT_ROOT, 'dist', 'api')) as typeof ApiModule,
        utf8: loadDistModule(
            path.join(PROJECT_ROOT, 'dist', 'core', 'ast', 'utf8'),
        ) as typeof Utf8Module,
    };
}

async function main(): Promise<void> {
    const modules = loadQuantModules();
    console.log('================================================================');
    console.log('⚡ SIMD & 64-BIT SWAR HARDWARE-ALIGNED EMPIRICAL BENCHMARK SUITE');
    console.log('================================================================\n');

    const src5000 = runDiffScalingSections(modules.api);
    runSwarAndVectorSections(modules, src5000.oldContent);
    runScaleAndGraphSections(modules.api);

    console.log('\n================================================================');
    console.log('🎉 SIMD & 64-BIT SWAR VECTORIZATION BENCHMARK COMPLETE');
    console.log('================================================================\n');
}

main().catch((err: unknown) => {
    console.error('Benchmark error:', err);
    process.exit(1);
});
