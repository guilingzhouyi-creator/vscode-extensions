/**
 * Module: Verification Helper — Operator Benchmark Measurement & Ratchet Core
 * File Path: scripts/lib/bench-operators-runner.ts
 * Architecture Role: Provides warm-up + best-of-7 timing harnesses, optional `--expose-gc`
 *   heap allocation probes, baseline JSON I/O, and capped-spread regression verification.
 * Dependencies & Triggers: Consumed by `scripts/bench-operators.ts` and operator suite modules.
 * Responsibilities: Enforce uniform measurement methodology and fail-closed baseline verification.
 * Exit Semantics & Design Rationale: Pure measurement and verification primitives separated from
 *   CLI dispatch and workload definitions to keep every script module compact and cohesive.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

/** Warm-up passes executed before timed benchmark rounds. */
export const WARMUP_ROUNDS = 3;
/** Measured timed rounds retained for best-of-N benchmark statistics. */
export const ROUNDS = 7;
/** Default percentage regression tolerance permitted against stored baselines. */
export const DEFAULT_TOLERANCE_PCT = 18;
const MIN_NOISE_FLOOR_MS = 0.08;
const MAX_SPREAD_CAP_RATIO = 0.25;

/** Single measured operator benchmark record. */
export interface OperatorBenchMetric {
    readonly name: string;
    readonly iterations: number;
    readonly bestMs: number;
    readonly worstMs: number;
    readonly usPerOp: number;
    readonly rounds: number;
    readonly allocBytesPerOp?: number;
}

/** Frozen operators baseline JSON contract. */
export interface OperatorsBaselineFile {
    readonly schemaVersion: number;
    readonly generatedAt: string;
    readonly tolerancePct: number;
    readonly warmupRounds: number;
    readonly rounds: number;
    readonly metrics: Record<string, OperatorBenchMetric>;
}

/** Configuration for a synchronous operator benchmark case. */
export interface SyncOperatorSpec {
    readonly name: string;
    readonly iterations: number;
    readonly op: () => number;
    readonly trackAlloc?: boolean;
}

function roundMetric(value: number, digits = 4): number {
    const scale = 10 ** digits;
    return Math.round(value * scale) / scale;
}

function measureHeapAllocBytesPerOp(iterations: number, op: () => number): number | undefined {
    const gcFn = (globalThis as { gc?: () => void }).gc;
    if (typeof gcFn !== 'function') {
        return undefined;
    }
    const probeIters = iterations >= 2000 ? 128 : iterations >= 200 ? 32 : Math.min(iterations, 16);
    const samples: number[] = [];
    let sink = 0;
    for (let sample = 0; sample < 3; sample++) {
        gcFn();
        const before = process.memoryUsage().heapUsed;
        for (let i = 0; i < probeIters; i++) {
            sink ^= op();
        }
        const delta = Math.max(0, process.memoryUsage().heapUsed - before);
        samples.push(delta / probeIters);
    }
    if (sink === Number.MIN_SAFE_INTEGER) {
        console.log('');
    }
    samples.sort((a, b) => a - b);
    return Math.round(samples[1]);
}

/**
 * Measures a synchronous operator after JIT warm-up rounds and optional heap allocation probe.
 *
 * @param spec - Operator benchmark specification.
 * @returns Recorded floor timing and optional allocation metric.
 */
export function measureSyncOperator(spec: SyncOperatorSpec): OperatorBenchMetric {
    const { name, iterations, op, trackAlloc } = spec;
    let sink = 0;
    for (let warmup = 0; warmup < WARMUP_ROUNDS; warmup++) {
        for (let iter = 0; iter < iterations; iter++) {
            sink ^= op();
        }
    }
    let bestMs = Infinity;
    let worstMs = 0;
    for (let round = 0; round < ROUNDS; round++) {
        const startNs = process.hrtime.bigint();
        for (let iter = 0; iter < iterations; iter++) {
            sink ^= op();
        }
        const elapsedMs = Number(process.hrtime.bigint() - startNs) / 1e6;
        if (elapsedMs < bestMs) bestMs = elapsedMs;
        if (elapsedMs > worstMs) worstMs = elapsedMs;
    }
    if (sink === Number.MIN_SAFE_INTEGER) {
        console.log('');
    }
    const allocBytesPerOp = trackAlloc ? measureHeapAllocBytesPerOp(iterations, op) : undefined;
    const baseMetric: OperatorBenchMetric = {
        name,
        iterations,
        bestMs: roundMetric(bestMs, 3),
        worstMs: roundMetric(worstMs, 3),
        usPerOp: roundMetric((bestMs * 1000) / iterations, 3),
        rounds: ROUNDS,
    };
    return allocBytesPerOp !== undefined ? { ...baseMetric, allocBytesPerOp } : baseMetric;
}

/**
 * Measures an asynchronous operator after warm-up rounds.
 *
 * @param name - Metric identifier.
 * @param iterations - Invocations per measured round.
 * @param op - Async operation returning an anti-DCE numeric sink.
 * @returns Recorded floor timing metric.
 */
export async function measureAsyncOperator(
    name: string,
    iterations: number,
    op: () => Promise<number>,
): Promise<OperatorBenchMetric> {
    let sink = 0;
    for (let warmup = 0; warmup < WARMUP_ROUNDS; warmup++) {
        for (let iter = 0; iter < iterations; iter++) {
            sink ^= await op();
        }
    }
    let bestMs = Infinity;
    let worstMs = 0;
    for (let round = 0; round < ROUNDS; round++) {
        const startNs = process.hrtime.bigint();
        for (let iter = 0; iter < iterations; iter++) {
            sink ^= await op();
        }
        const elapsedMs = Number(process.hrtime.bigint() - startNs) / 1e6;
        if (elapsedMs < bestMs) bestMs = elapsedMs;
        if (elapsedMs > worstMs) worstMs = elapsedMs;
    }
    if (sink === Number.MIN_SAFE_INTEGER) {
        console.log('');
    }
    return {
        name,
        iterations,
        bestMs: roundMetric(bestMs, 3),
        worstMs: roundMetric(worstMs, 3),
        usPerOp: roundMetric((bestMs * 1000) / iterations, 3),
        rounds: ROUNDS,
    };
}

/**
 * Reads an existing operators baseline JSON file if present and structurally valid.
 *
 * @param baselinePath - Absolute path to `operators-baseline.json`.
 * @returns Parsed baseline file or `null`.
 */
export function readOperatorsBaseline(baselinePath: string): OperatorsBaselineFile | null {
    if (!fs.existsSync(baselinePath)) {
        return null;
    }
    const raw = JSON.parse(fs.readFileSync(baselinePath, 'utf8')) as Partial<OperatorsBaselineFile>;
    if (!raw.metrics || typeof raw.metrics !== 'object') {
        return null;
    }
    return {
        schemaVersion: typeof raw.schemaVersion === 'number' ? raw.schemaVersion : 1,
        generatedAt: typeof raw.generatedAt === 'string' ? raw.generatedAt : '',
        tolerancePct:
            typeof raw.tolerancePct === 'number' ? raw.tolerancePct : DEFAULT_TOLERANCE_PCT,
        warmupRounds: typeof raw.warmupRounds === 'number' ? raw.warmupRounds : WARMUP_ROUNDS,
        rounds: typeof raw.rounds === 'number' ? raw.rounds : ROUNDS,
        metrics: raw.metrics,
    };
}

/**
 * Persists measured operator metrics to `operators-baseline.json`.
 *
 * @param baselinePath - Target JSON path.
 * @param metrics - Measured metrics array.
 */
export function writeOperatorsBaseline(
    baselinePath: string,
    metrics: readonly OperatorBenchMetric[],
): void {
    const map: Record<string, OperatorBenchMetric> = {};
    for (const metric of metrics) {
        map[metric.name] = metric;
    }
    const payload: OperatorsBaselineFile = {
        schemaVersion: 1,
        generatedAt: new Date().toISOString(),
        tolerancePct: DEFAULT_TOLERANCE_PCT,
        warmupRounds: WARMUP_ROUNDS,
        rounds: ROUNDS,
        metrics: map,
    };
    fs.mkdirSync(path.dirname(baselinePath), { recursive: true });
    fs.writeFileSync(baselinePath, `${JSON.stringify(payload, null, 2)}\n`, 'utf8');
}

function evaluateSingleOperator(
    current: OperatorBenchMetric,
    base: OperatorBenchMetric,
    toleranceRatio: number,
    jsonMode: boolean,
): string | null {
    const rawSpreadMs = Math.max(
        current.worstMs - current.bestMs,
        base.worstMs - base.bestMs,
        MIN_NOISE_FLOOR_MS,
    );
    const spreadMs = Math.min(
        rawSpreadMs,
        Math.max(base.bestMs * MAX_SPREAD_CAP_RATIO, MIN_NOISE_FLOOR_MS),
    );
    const maxAllowedMs = base.bestMs * (1 + toleranceRatio);
    const deltaPct = ((current.bestMs - base.bestMs) / base.bestMs) * 100;
    const regressed = current.bestMs > maxAllowedMs && current.bestMs - base.bestMs > spreadMs;
    const tag = regressed ? 'REGRESSION' : deltaPct <= -15 ? 'OPTIMIZED' : 'ok';
    if (!jsonMode) {
        const sign = deltaPct >= 0 ? '+' : '';
        console.log(
            `  ${current.name.padEnd(34)} ${base.bestMs.toFixed(3)} -> ` +
                `${current.bestMs.toFixed(3)} ms (${sign}${deltaPct.toFixed(1)}%, ` +
                `${current.usPerOp.toFixed(2)} us/op) [${tag}]`,
        );
    }
    if (!regressed) return null;
    return (
        `${current.name}: ${current.bestMs} ms > ${maxAllowedMs.toFixed(3)} ms ` +
        `(+${deltaPct.toFixed(1)}%, capped noise ${spreadMs.toFixed(3)} ms)`
    );
}

/**
 * Verifies measured operator metrics against a frozen baseline with capped spread protection.
 *
 * @param metrics - Current benchmark run metrics.
 * @param baseline - Frozen baseline or `null`.
 * @param jsonMode - Suppresses text table output when `true`.
 * @returns Structured pass/regression/unbaselined verdict.
 */
export function verifyOperatorsBaseline(
    metrics: readonly OperatorBenchMetric[],
    baseline: OperatorsBaselineFile | null,
    jsonMode: boolean,
): { passed: boolean; regressions: string[]; unbaselined: string[] } {
    const regressions: string[] = [];
    const unbaselined: string[] = [];
    if (!baseline) {
        for (const m of metrics) unbaselined.push(m.name);
        return { passed: false, regressions, unbaselined };
    }
    const toleranceRatio = baseline.tolerancePct / 100;
    if (!jsonMode) {
        console.log('\n=== Operator Baseline Ratchet Comparison ===');
    }
    for (const current of metrics) {
        const base = baseline.metrics[current.name];
        if (!base || base.bestMs <= 0) {
            unbaselined.push(current.name);
            if (!jsonMode) {
                console.log(`  ${current.name.padEnd(34)} UNBASELINED (${current.bestMs} ms)`);
            }
            continue;
        }
        const regression = evaluateSingleOperator(current, base, toleranceRatio, jsonMode);
        if (regression !== null) {
            regressions.push(regression);
        }
    }
    return {
        passed: regressions.length === 0 && unbaselined.length === 0,
        regressions,
        unbaselined,
    };
}
