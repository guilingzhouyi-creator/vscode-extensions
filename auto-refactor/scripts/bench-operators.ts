#!/usr/bin/env node
/**
 * Module: Verification Harness — Native & TypeScript Mathematical Operator Benchmark Suite
 * File Path: scripts/bench-operators.ts
 * Architecture Role: CLI entrypoint orchestrating deterministic best-of-7 (with 3-round JIT
 *   warm-up) micro-benchmarks and monotonic floor-guard ratchets across all 14 core Auto native
 *   Rust N-API and TypeScript mathematical operators.
 * Dependencies & Triggers: Invoked via `npm run bench:operators` (verify) or
 *   `npm run bench:operators:update` (re-freeze `bench/operators-baseline.json`); requires prior
 *   `npm run build` and compiled `crates/auto-refactor-core/index.node`.
 * Responsibilities: Execute native and TypeScript operator suites, emit human or JSON summaries,
 *   update frozen baselines on `--update`, and exit non-zero on unbaselined or regressed metrics.
 * Exit Semantics & Design Rationale: Exits 0 on ratchet pass or `--update`; exits 1 on failure.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {
    readOperatorsBaseline,
    ROUNDS,
    verifyOperatorsBaseline,
    WARMUP_ROUNDS,
    writeOperatorsBaseline,
} from './lib/bench-operators-runner';
import { runNativeOperatorBenchmarks, runTsOperatorBenchmarks } from './lib/bench-operators-suites';

export type { OperatorBenchMetric, OperatorsBaselineFile } from './lib/bench-operators-runner';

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
const BASELINE_PATH = path.join(ROOT, 'bench', 'operators-baseline.json');

async function main(): Promise<void> {
    const update = process.argv.includes('--update');
    const jsonMode = process.argv.includes('--json');

    const nativeMetrics = runNativeOperatorBenchmarks(ROOT);
    const tsMetrics = await runTsOperatorBenchmarks(ROOT);
    const allMetrics = [...nativeMetrics, ...tsMetrics];

    if (!jsonMode) {
        console.log(
            `\n=== Auto-Refactor Operator Benchmarks ` +
                `(${WARMUP_ROUNDS} warmup + best of ${ROUNDS}, I/O excluded) ===`,
        );
        for (const m of allMetrics) {
            const allocTag =
                m.allocBytesPerOp !== undefined ? `, alloc=${m.allocBytesPerOp} B/op` : '';
            const row =
                `  ${m.name.padEnd(34)} ${m.bestMs.toFixed(3).padStart(8)} ms  ` +
                `(${m.usPerOp.toFixed(2).padStart(9)} us/op, iters=${m.iterations}${allocTag})`;
            console.log(row);
        }
    }

    if (update) {
        writeOperatorsBaseline(BASELINE_PATH, allMetrics);
        if (jsonMode) {
            console.log(
                JSON.stringify(
                    { updated: true, count: allMetrics.length, metrics: allMetrics },
                    null,
                    2,
                ),
            );
        } else {
            console.log(
                `\nRecorded ${allMetrics.length} operator baselines -> ` +
                    `${path.relative(ROOT, BASELINE_PATH)}`,
            );
        }
        return;
    }

    const baseline = readOperatorsBaseline(BASELINE_PATH);
    const verdict = verifyOperatorsBaseline(allMetrics, baseline, jsonMode);
    if (jsonMode) {
        console.log(
            JSON.stringify({ passed: verdict.passed, verdict, metrics: allMetrics }, null, 2),
        );
    }
    if (!verdict.passed) {
        if (!jsonMode) {
            if (verdict.unbaselined.length > 0) {
                console.error(
                    `\nFAIL: ${verdict.unbaselined.length} unbaselined operator(s): ` +
                        `${verdict.unbaselined.join(', ')}`,
                );
            }
            if (verdict.regressions.length > 0) {
                console.error(`\nFAIL: ${verdict.regressions.join('; ')}`);
            }
        }
        process.exit(1);
    }
    if (!jsonMode) {
        console.log(`\nAll ${allMetrics.length} operator benchmarks within baseline ratchet.`);
    }
}

main().catch((err: unknown) => {
    console.error(err);
    process.exit(1);
});
