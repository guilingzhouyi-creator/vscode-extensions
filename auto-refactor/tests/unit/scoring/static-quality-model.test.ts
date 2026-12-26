/**
 * Module: Unit Test — Static Analysis Plane (SAP) Quality Model
 * File Path: tests/unit/scoring/static-quality-model.test.ts
 * Architecture Role: Automated verification suite asserting the mathematical correctness
 *   of the Static Analysis Plane (SAP) quality vector Q_s = (A, M, P, D, T, R, S, E), the static
 *   issue risk confidence formula S_i = P_i * C_i * I_i, and vector space delta calculations.
 * Dependencies & Triggers: Consumes vitest and src/api static scoring exports;
 *   executed via `vitest run` or `npm run validate-static-quality-model`.
 * Responsibilities:
 *   1. Validate eight-axis vector synthesis from fine-grained indicators;
 *   2. Validate S_i = P_i * C_i * I_i with reach-aware blast radius and confidence;
 *   3. Validate static vector deltas, Euclidean/Mahalanobis distances, and cosine similarity;
 *   4. Validate pillar-to-static-axis mappings.
 * Exit Semantics & Design Rationale: Pure in-memory scoring tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    ALL_STATIC_QUALITY_AXES,
    DEFAULT_STATIC_WEIGHTS,
    STATIC_AXIS_NAMES,
    computeStaticIssueRisk,
    computeStaticQualityScore,
    computeStaticVectorDelta,
    pillarToStaticAxis,
    synthesizeStaticQualityVector,
    type Issue,
} from '../../../src/api';

const FINE_GRAINED_INDICES = {
    architectureConsistency: 92.0,
    maintainability: 88.0,
    performanceEfficiency: 95.0,
    codeSecurity: 100.0,
    semanticPurity: 90.0,
    techDebtRisk: 80.0,
    standardization: 85.0,
    commentQuality: 90.0,
    duplication: 95.0,
    modernity: 82.0,
};

describe('Static Analysis Plane Quality Model', () => {
    it('defines eight static quality axes with normalized weights summing to 1.0', () => {
        expect(ALL_STATIC_QUALITY_AXES).toHaveLength(8);
        expect([...ALL_STATIC_QUALITY_AXES]).toEqual(['A', 'M', 'P', 'D', 'T', 'R', 'S', 'E']);
        expect(STATIC_AXIS_NAMES.A).toBe('architectureQuality');
        expect(STATIC_AXIS_NAMES.M).toBe('maintainability');
        expect(STATIC_AXIS_NAMES.P).toBe('algorithmAndPerformance');
        expect(STATIC_AXIS_NAMES.D).toBe('dataArchitecture');
        expect(STATIC_AXIS_NAMES.T).toBe('testQuality');
        expect(STATIC_AXIS_NAMES.R).toBe('reliability');
        expect(STATIC_AXIS_NAMES.S).toBe('securityQuality');
        expect(STATIC_AXIS_NAMES.E).toBe('extensibility');

        const weightSum = Object.values(DEFAULT_STATIC_WEIGHTS).reduce((acc, w) => acc + w, 0);
        expect(Math.abs(weightSum - 1.0)).toBeLessThan(1e-6);
    });

    it('synthesizes Q_s vector with overrides, epistemic ceiling, and -100.0 floor clamp', () => {
        const vector = synthesizeStaticQualityVector(FINE_GRAINED_INDICES);
        expect(vector.A).toBe(92.0);
        expect(vector.M).toBe(88.0);
        expect(vector.P).toBe(95.0);
        expect(vector.D).toBe(92.5);
        expect(vector.D).not.toBe(vector.A);
        expect(vector.T).toBe(82.0);
        expect(vector.R).toBe(85.0);
        expect(vector.S).toBe(99.75);
        expect(vector.S).toBeLessThan(100.0);
        expect(vector.E).toBe(90.0);

        expect(computeStaticQualityScore(vector)).toBe(90.28);

        const overriddenVector = synthesizeStaticQualityVector(FINE_GRAINED_INDICES, {
            D: 99.0,
            T: 98.0,
        });
        expect(overriddenVector.D).toBe(99.0);
        expect(overriddenVector.T).toBe(98.0);

        const negativeVector = synthesizeStaticQualityVector(FINE_GRAINED_INDICES, {
            R: -60.0,
            E: -90.0,
        });
        expect(negativeVector.R).toBe(-60.0);
        expect(negativeVector.E).toBe(-90.0);

        const boundedFloorVector = synthesizeStaticQualityVector(FINE_GRAINED_INDICES, {
            R: -250.0,
        });
        expect(boundedFloorVector.R).toBe(-100.0);
    });

    it('computes static issue risk S_i = P_i * C_i * I_i across reach scopes', () => {
        const archIssue: Issue = {
            id: 'arch-cross-domain-1',
            analyzer: 'architecture',
            rule: 'ARCH-HDL-001',
            severity: 'error',
            message: 'Domain circular dependency across boundaries',
            detail: {},
            location: {
                file: 'src/core/model.ts',
                start: { line: 10, column: 1 },
                end: { line: 10, column: 40 },
            },
        };
        const archRisk = computeStaticIssueRisk(archIssue, {
            ruleProbability: 1.0,
            semanticConfidence: 1.0,
            impactScope: 'cross_domain',
        });
        expect(archRisk.P).toBe(1.0);
        expect(archRisk.C).toBe(1.0);
        expect(archRisk.I).toBe(7.5);
        expect(archRisk.rawRisk).toBe(7.5);
        expect(archRisk.affectedAxis).toBe('A');

        const localSmell: Issue = {
            id: 'hyg-local-1',
            analyzer: 'hygiene',
            rule: 'HYG-NAM-001',
            severity: 'info',
            message: 'Local variable naming abbreviation',
            detail: {},
            location: {
                file: 'src/utils/math.ts',
                start: { line: 42, column: 5 },
                end: { line: 42, column: 10 },
            },
        };
        const localRisk = computeStaticIssueRisk(localSmell, {
            ruleProbability: 0.8,
            semanticConfidence: 0.7,
            impactScope: 'local',
        });
        expect(localRisk.P).toBe(0.8);
        expect(localRisk.C).toBe(0.7);
        expect(localRisk.I).toBe(1.0);
        expect(Math.round(localRisk.rawRisk * 100) / 100).toBe(0.56);
        expect(localRisk.affectedAxis).toBe('E');

        const perfIssue: Issue = {
            id: 'perf-loop-1',
            analyzer: 'performance',
            rule: 'PRF-MEM-001',
            severity: 'warning',
            message: 'Transient allocation in hot loop',
            detail: {},
            location: {
                file: 'src/core/solver.ts',
                start: { line: 88, column: 1 },
                end: { line: 88, column: 30 },
            },
        };
        const perfRisk = computeStaticIssueRisk(perfIssue, { impactScope: 'file' });
        expect(perfRisk.P).toBe(1.0);
        expect(perfRisk.C).toBe(0.9);
        expect(perfRisk.I).toBe(2.5);
        expect(Math.round(perfRisk.rawRisk * 100) / 100).toBe(2.25);
        expect(perfRisk.affectedAxis).toBe('P');
    });

    it('computes vector deltas, distances, cosine similarity, and pillar projections', () => {
        const beforeVector = {
            A: 70.0,
            M: 65.0,
            P: 80.0,
            D: 75.0,
            T: 60.0,
            R: 70.0,
            S: 80.0,
            E: 70.0,
        };
        const afterVector = {
            A: 85.0,
            M: 90.0,
            P: 95.0,
            D: 85.0,
            T: 80.0,
            R: 85.0,
            S: 95.0,
            E: 80.0,
        };

        const delta = computeStaticVectorDelta(beforeVector, afterVector);
        expect(delta.deltaVector.A).toBe(15.0);
        expect(delta.deltaVector.M).toBe(25.0);
        expect(delta.deltaVector.P).toBe(15.0);
        expect(delta.deltaVector.S).toBe(15.0);
        expect(delta.scalarDelta).toBeGreaterThan(0);
        expect(delta.euclideanDistance).toBeGreaterThan(0);
        expect(delta.cosineSimilarity).toBeGreaterThanOrEqual(0.95);
        expect(delta.mahalanobisDistance).toBeGreaterThan(0);
        expect(delta.dominantShiftAxis).toBe('M');

        expect(pillarToStaticAxis('architecture')).toBe('A');
        expect(pillarToStaticAxis('maintainability')).toBe('M');
        expect(pillarToStaticAxis('performance')).toBe('P');
        expect(pillarToStaticAxis('data')).toBe('D');
        expect(pillarToStaticAxis('testing')).toBe('T');
        expect(pillarToStaticAxis('reliability')).toBe('R');
        expect(pillarToStaticAxis('security')).toBe('S');
        expect(pillarToStaticAxis('extensibility')).toBe('E');
    });
});
