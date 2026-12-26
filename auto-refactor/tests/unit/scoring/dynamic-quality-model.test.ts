/**
 * Module: Unit Test — Dynamic Analysis Plane (DAP) Quality & Telemetry
 * File Path: tests/unit/scoring/dynamic-quality-model.test.ts
 * Architecture Role: Automated verification suite asserting the mathematical correctness
 *   of the Dynamic Analysis Plane (DAP) vector Q_d = f(L, T, M, C, E), runtime telemetry
 *   ingestion adapters, and the dynamic hotspot risk formulation D_i = B_i * F_i * R_i * V_i.
 * Dependencies & Triggers: Consumes vitest and src/api dynamic scoring exports;
 *   executed via `vitest run` or `npm run validate-dynamic-quality-model`.
 * Responsibilities:
 *   1. Validate benchmark and LCOV ingestion into DynamicEvidenceDTO;
 *   2. Validate 5-axis dynamic vector synthesis and bounded scoring [0.0, 100.0];
 *   3. Validate dynamic hotspot risk D_i = B_i * F_i * R_i * V_i;
 *   4. Validate failure penalties (deadlocks, memory leaks, high GC pauses) and fallback.
 * Exit Semantics & Design Rationale: Pure in-memory scoring and ingestion tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    ALL_DYNAMIC_QUALITY_AXES,
    DEFAULT_DYNAMIC_WEIGHTS,
    computeDynamicHotspotRisk,
    computeDynamicQualityScore,
    computeDynamicQualityVector,
    createDefaultFallbackEvidence,
    ingestBenchmarkJson,
    ingestLcovCoverage,
} from '../../../src/api';

const SAMPLE_BENCHMARK = {
    timestamp: 1727280000000,
    environment: 'ci_runner_linux',
    latency: { p50Ms: 4.2, p95Ms: 11.5, p99Ms: 15.8, budgetMs: 16.67 },
    throughput: { opsPerSec: 1500, targetOpsPerSec: 1200 },
    memory: {
        peakHeapBytes: 45 * 1024 * 1024,
        allocationRateBytesPerSec: 5 * 1024 * 1024,
        gcPauseCount: 2,
        gcTotalPauseMs: 12.0,
        detectedLeakBytes: 0,
    },
    concurrency: {
        lockWaitCount: 5,
        totalLockWaitMs: 3.5,
        deadlockDetected: false,
        contentionRatio: 0.02,
    },
    execution: {
        callCount: 50000,
        invocationsPerHour: 72000,
        lineCoveragePct: 88.5,
        branchCoveragePct: 82.0,
    },
};

describe('Dynamic Analysis Plane Quality Model', () => {
    it('defines 5 dynamic quality axes with normalized weights summing to 1.0', () => {
        expect(ALL_DYNAMIC_QUALITY_AXES).toHaveLength(5);
        expect([...ALL_DYNAMIC_QUALITY_AXES]).toEqual(['L', 'T', 'M', 'C', 'E']);

        const weightSum = Object.values(DEFAULT_DYNAMIC_WEIGHTS).reduce((acc, w) => acc + w, 0);
        expect(Math.abs(weightSum - 1.0)).toBeLessThan(1e-6);
    });

    it('ingests benchmark JSON and LCOV coverage into normalized telemetry DTOs', () => {
        const dto = ingestBenchmarkJson(SAMPLE_BENCHMARK);
        expect(dto.latency?.p99Ms).toBe(15.8);
        expect(dto.throughput?.opsPerSec).toBe(1500);
        expect(dto.memory?.detectedLeakBytes).toBe(0);
        expect(dto.concurrency?.deadlockDetected).toBe(false);

        const sampleLcov = [
            'TN:',
            'SF:src/core/model.ts',
            'LF:200',
            'LH:180',
            'BRF:50',
            'BRH:45',
            'end_of_record',
        ].join('\n');

        const lcovResult = ingestLcovCoverage(sampleLcov);
        expect(lcovResult.lineCoveragePct).toBe(90.0);
        expect(lcovResult.branchCoveragePct).toBe(90.0);
    });

    it('synthesizes dynamic quality vector Q_d and bounded composite score', () => {
        const dto = ingestBenchmarkJson(SAMPLE_BENCHMARK);
        const vector = computeDynamicQualityVector(dto);

        expect(vector.L).toBe(99.75);
        expect(vector.T).toBe(99.75);
        expect(vector.M).toBe(99.75);
        expect(vector.C).toBe(97.76);
        expect(vector.E).toBeGreaterThan(80.0);

        const dynamicScore = computeDynamicQualityScore(vector);
        expect(dynamicScore).toBeGreaterThanOrEqual(90.0);
        expect(dynamicScore).toBeLessThan(100.0);
    });

    it('triggers failure penalties for latency overshoot, memory leaks, and deadlocks', () => {
        const degradedTelemetry = {
            ...SAMPLE_BENCHMARK,
            latency: { p99Ms: 40.0, budgetMs: 16.67 },
            memory: { detectedLeakBytes: 1024 * 1024, gcTotalPauseMs: 300.0 },
            concurrency: { deadlockDetected: true },
        };

        const degradedVector = computeDynamicQualityVector(ingestBenchmarkJson(degradedTelemetry));
        expect(degradedVector.L).toBeLessThan(50.0);
        expect(degradedVector.M).toBeLessThanOrEqual(50.0);
        expect(degradedVector.C).toBe(0.0);
    });

    it('computes dynamic hotspot risk D_i = B_i * F_i * R_i * V_i and handles safe fallback', () => {
        const hotTrace = computeDynamicHotspotRisk('hotspot_render_loop', {
            behavioralScope: 4.0,
            invocationsPerHour: 360000,
            resourceConsumption: 8.5,
            businessSensitivity: 4.5,
        });

        expect(hotTrace.B).toBe(4.0);
        expect(hotTrace.F).toBeGreaterThanOrEqual(5.5);
        expect(hotTrace.F).toBeLessThanOrEqual(5.6);
        expect(hotTrace.R).toBe(8.5);
        expect(hotTrace.V).toBe(4.5);
        expect(hotTrace.rawRisk).toBeGreaterThan(500);
        expect(hotTrace.normalizedRisk).toBeGreaterThanOrEqual(3.0);

        const coldTrace = computeDynamicHotspotRisk('cold_cleanup_cron', {
            behavioralScope: 1.0,
            invocationsPerHour: 1,
            resourceConsumption: 1.0,
            businessSensitivity: 1.0,
        });
        expect(coldTrace.normalizedRisk).toBeLessThan(0.2);

        const fallback = createDefaultFallbackEvidence();
        const fallbackVector = computeDynamicQualityVector(fallback);
        expect(fallbackVector.L).toBeGreaterThan(0);
        expect(fallbackVector.M).toBeGreaterThan(0);
    });
});
