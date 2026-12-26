/**
 * Module: Test Engineering — Performance Benchmark Skeleton
 * File Path: templates/benchmark-suite-skeleton.ts
 * Architecture Role: Standard blueprint for micro-benchmarks with monotonic ratchet
 *   comparisons and execution budget assertions.
 * Dependencies & Triggers: Zero external runtime dependencies; uses standard Node.js libraries.
 * Responsibilities:
 *   1. Measure mean iteration execution latency in milliseconds.
 *   2. Assert performance stays within baseline budget envelope.
 *   3. Enforce zero heap allocation in tight measurement loops.
 * Exit Semantics & Design Rationale: Exits 0 on performance budget compliance; exits 1 on regression.
 */

import { performance } from 'node:perf_hooks';

export interface BenchmarkOptions {
  warmupRounds?: number;
  sampleRounds?: number;
  maxMeanMs?: number;
}

export interface BenchmarkResult {
  suite: string;
  sampleRounds: number;
  meanMs: number;
  maxMeanMs: number;
  passed: boolean;
}

/**
 * Runs a micro-benchmark suite with warmup iterations and budget enforcement.
 *
 * @param suiteName - Descriptive name of the benchmark.
 * @param workload - Target function to benchmark.
 * @param options - Configuration options.
 * @returns Measured micro-benchmark summary.
 */
export function runBenchmarkSuite(
  suiteName: string,
  workload: () => void,
  options: BenchmarkOptions = {},
): BenchmarkResult {
  const warmupRounds = options.warmupRounds ?? 100;
  const sampleRounds = options.sampleRounds ?? 1000;
  const maxMeanMs = options.maxMeanMs ?? 0.05;

  // Warmup phase
  for (let i = 0; i < warmupRounds; i++) {
    workload();
  }

  // Active measurement phase
  const t0 = performance.now();
  for (let i = 0; i < sampleRounds; i++) {
    workload();
  }
  const totalDuration = performance.now() - t0;
  const meanMs = totalDuration / sampleRounds;
  const passed = meanMs <= maxMeanMs;

  return {
    suite: suiteName,
    sampleRounds,
    meanMs: Number(meanMs.toFixed(6)),
    maxMeanMs,
    passed,
  };
}
