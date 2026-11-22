/**
 * Module: Unit Test — Dual-Plane Risk Fusion & Unified Scoring
 * File Path: tests/unit/scoring/risk-fusion-engine.test.ts
 * Architecture Role: Automated verification suite asserting the mathematical correctness
 *   of the Risk Fusion formula Risk_i = S_i^alpha * D_i^beta * H_i^gamma, dual-side confirmation
 *   escalation, single-sided cold path dampening, and adaptive unified scoring Q_total.
 * Dependencies & Triggers: Consumes vitest and src/api risk fusion exports;
 *   executed via `vitest run` or `npm run validate-risk-fusion-engine`.
 * Responsibilities:
 *   1. Validate dual-side confirmation escalation to CRITICAL;
 *   2. Validate single-sided noise suppression on cold paths;
 *   3. Validate hidden runtime bottleneck capture;
 *   4. Validate adaptive weights W = f(Stage, Scale, Domain, Risk) and Q_total synthesis.
 * Exit Semantics & Design Rationale: Pure in-memory scoring and fusion tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    computeDynamicHotspotRisk,
    computeStaticIssueRisk,
    computeUnifiedQualityScore,
    fuseIssueRisks,
    resolveAdaptiveFusionWeights,
} from '../../../src/api';

describe('Dual-Plane Risk Fusion Engine', () => {
    it('escalates dual-confirmed static + dynamic hot paths to CRITICAL', () => {
        const staticHotIssue = computeStaticIssueRisk(
            {
                id: 'arch-hot-loop',
                analyzer: 'architecture',
                rule: 'ARCH-HDL-001',
                severity: 'error',
                message: 'Critical boundary bypass',
                detail: {},
                location: {
                    file: 'src/core/dispatch.ts',
                    start: { line: 10, column: 1 },
                    end: { line: 10, column: 20 },
                },
            },
            { impactScope: 'cross_domain' },
        );

        const dynamicHotTrace = computeDynamicHotspotRisk('trace_dispatch', {
            behavioralScope: 4.5,
            invocationsPerHour: 720000,
            resourceConsumption: 8.0,
            businessSensitivity: 4.5,
        });

        const dualConfirmed = fuseIssueRisks(staticHotIssue, dynamicHotTrace, 1.2);
        expect(dualConfirmed.isDualConfirmed).toBe(true);
        expect(dualConfirmed.level).toBe('critical');
        expect(dualConfirmed.fusedScore).toBeGreaterThanOrEqual(20.0);
    });

    it('dampens single-sided static complexity on cold paths', () => {
        const staticComplexColdIssue = computeStaticIssueRisk(
            {
                id: 'cpx-cold-tool',
                analyzer: 'complexity',
                rule: 'CPX-CC-001',
                severity: 'warning',
                message: 'High cyclomatic complexity in admin script',
                detail: {},
                location: {
                    file: 'src/admin/cleaner.ts',
                    start: { line: 5, column: 1 },
                    end: { line: 5, column: 20 },
                },
            },
            { impactScope: 'file' },
        );

        const dynamicColdTrace = computeDynamicHotspotRisk('trace_cleaner', {
            behavioralScope: 1.0,
            invocationsPerHour: 1,
            resourceConsumption: 1.0,
            businessSensitivity: 1.0,
        });

        const dampened = fuseIssueRisks(staticComplexColdIssue, dynamicColdTrace, 1.0);
        expect(dampened.suppressionApplied).toBe(true);
        expect(['low', 'informational']).toContain(dampened.level);
        expect(dampened.fusedScore).toBeLessThan(4.0);
    });

    it('elevates risk score for hidden runtime bottlenecks on minor static issues', () => {
        const staticMinorIssue = computeStaticIssueRisk(
            {
                id: 'minor-call',
                analyzer: 'hygiene',
                rule: 'HYG-NAM-001',
                severity: 'info',
                message: 'Minor variable name issue',
                detail: {},
                location: {
                    file: 'src/core/loop.ts',
                    start: { line: 12, column: 1 },
                    end: { line: 12, column: 10 },
                },
            },
            { impactScope: 'local' },
        );

        const dynamicHeavyBottleneck = computeDynamicHotspotRisk('trace_lock_bottleneck', {
            behavioralScope: 4.0,
            invocationsPerHour: 500000,
            resourceConsumption: 9.0,
            businessSensitivity: 5.0,
        });

        const bottleneck = fuseIssueRisks(staticMinorIssue, dynamicHeavyBottleneck, 1.0);
        expect(bottleneck.fusedScore).toBeGreaterThanOrEqual(1.5);
    });

    it('resolves adaptive weights and computes unified quality score Q_total', () => {
        const frameworkWeights = resolveAdaptiveFusionWeights(
            { domain: 'core_framework', stage: 'production' },
            true,
            true,
        );
        expect(frameworkWeights.Ws).toBe(0.55);
        expect(frameworkWeights.Wd).toBe(0.3);
        expect(frameworkWeights.Wf).toBe(0.15);

        const algorithmWeights = resolveAdaptiveFusionWeights(
            { domain: 'algorithm_lib', stage: 'production' },
            true,
            true,
        );
        expect(algorithmWeights.Ws).toBe(0.35);
        expect(algorithmWeights.Wd).toBe(0.5);
        expect(algorithmWeights.Wf).toBe(0.15);

        const pureStaticWeights = resolveAdaptiveFusionWeights(
            { domain: 'core_framework' },
            false,
            false,
        );
        expect(pureStaticWeights.Wd).toBe(0.0);
        expect(pureStaticWeights.Wf).toBe(0.0);
        expect(pureStaticWeights.Ws).toBe(1.0);

        const missingTelemetryWeights = resolveAdaptiveFusionWeights(
            { domain: 'core_framework' },
            false,
            true,
        );
        expect(missingTelemetryWeights.Wd).toBe(0.0);
        expect(missingTelemetryWeights.Ws).toBe(0.79);
        expect(missingTelemetryWeights.Wf).toBe(0.21);

        const staticVector = {
            A: 90.0,
            M: 85.0,
            P: 95.0,
            D: 90.0,
            T: 80.0,
            R: 85.0,
            S: 95.0,
            E: 90.0,
        };
        const dynamicVector = { L: 95.0, T: 90.0, M: 95.0, C: 92.0, E: 85.0 };

        const assessment = computeUnifiedQualityScore(staticVector, dynamicVector, 100.0, {
            domain: 'algorithm_lib',
        });
        expect(assessment.totalScore).toBeGreaterThanOrEqual(88.0);
        expect(assessment.totalScore).toBeLessThanOrEqual(96.0);
        expect(assessment.explanation).toContain('Unified quality synthesized: Q_total=');
    });
});
