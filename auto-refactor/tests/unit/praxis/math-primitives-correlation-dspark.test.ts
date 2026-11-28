/**
 * Module: Unit Test — Praxis Linear Correlation Clustering & Jeffreys DSpark Calibration
 * File Path: tests/unit/praxis/math-primitives-correlation-dspark.test.ts
 * Architecture Role: Verifies Kudla 2-pass bipartite linear semantic clustering against the
 *   quadratic reference implementation and empirical-Bayes DSpark confidence calibration.
 * Dependencies & Triggers: Consumes vitest, semantic-correlation, overlap-clusters, and dspark.
 * Responsibilities: Enforce 100% clustering parity and hard syntax safety cap under calibration.
 * Exit Semantics & Design Rationale: Pure in-memory differential tests with zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { DSparkConfidenceScheduler } from '../../../src/core/praxis/mcts/dspark-confidence-scheduler';
import { aggregateSemanticOverlappingCards } from '../../../src/core/praxis/presentation/semantic-correlation';
import type {
    PraxisDiagnosticCard,
    PraxisPresentationSeverity,
} from '../../../src/core/praxis/presentation/presentation-types';
import { rulesShareCluster } from '../../../src/core/rules/overlap-clusters';
import {
    calibrateRuleConfidence,
    type RuleCalibrationStats,
} from '../../../src/core/scoring/confidence-calibration';

function makeCard(
    ruleId: string,
    severity: PraxisPresentationSeverity,
    index: number,
    file = 'src/target.ts',
    line = 42,
): PraxisDiagnosticCard {
    return {
        id: `${file}:${line}:${ruleId}:${index}`,
        ruleId,
        severity,
        badgeText: `[${severity.toUpperCase()}]`,
        badgeColor: severity === 'block' ? 'red' : severity === 'warn' ? 'yellow' : 'blue',
        file,
        line,
        title: `Rule ${ruleId}`,
        message: `Diagnostic ${ruleId} #${index}`,
        remediation: `Fix ${ruleId}`,
        sourceAgentDirective: `[GUARD|${severity.toUpperCase()}|${ruleId}]`,
    };
}

function severityWeight(s: PraxisPresentationSeverity): number {
    if (s === 'block') return 4;
    if (s === 'warn') return 3;
    return s === 'info' ? 2 : 1;
}

function mergeReferenceCluster(cluster: PraxisDiagnosticCard[]): PraxisDiagnosticCard {
    if (cluster.length === 1) return cluster[0];
    let primary = cluster[0];
    for (let i = 1; i < cluster.length; i++) {
        if (severityWeight(cluster[i].severity) > severityWeight(primary.severity)) {
            primary = cluster[i];
        }
    }
    const correlatedRules: string[] = [];
    const seen = new Set<string>();
    for (const secondary of cluster) {
        if (secondary === primary || secondary.ruleId === primary.ruleId) continue;
        if (!seen.has(secondary.ruleId)) {
            seen.add(secondary.ruleId);
            correlatedRules.push(secondary.ruleId);
        }
    }
    return { ...primary, correlatedRules, correlationCount: correlatedRules.length };
}

function referenceQuadraticAggregateAtLoc(
    cardsAtLoc: PraxisDiagnosticCard[],
): PraxisDiagnosticCard[] {
    if (cardsAtLoc.length <= 1) return cardsAtLoc;
    const parent = cardsAtLoc.map((_, idx) => idx);
    const find = (x: number): number => {
        let cur = x;
        while (cur !== parent[cur]) cur = parent[cur];
        return cur;
    };
    let hasOverlap = false;
    for (let i = 0; i < cardsAtLoc.length; i++) {
        for (let j = i + 1; j < cardsAtLoc.length; j++) {
            if (!rulesShareCluster(cardsAtLoc[i].ruleId, cardsAtLoc[j].ruleId)) continue;
            const ri = find(i);
            const rj = find(j);
            if (ri !== rj) {
                parent[rj] = ri;
                hasOverlap = true;
            }
        }
    }
    if (!hasOverlap) return cardsAtLoc;
    const groups = new Map<number, PraxisDiagnosticCard[]>();
    for (let i = 0; i < cardsAtLoc.length; i++) {
        const root = find(i);
        const list = groups.get(root);
        if (list) list.push(cardsAtLoc[i]);
        else groups.set(root, [cardsAtLoc[i]]);
    }
    return Array.from(groups.values(), mergeReferenceCluster);
}

describe('Praxis Linear Semantic Clustering & DSpark Jeffreys Calibration', () => {
    it('Kudla linear clustering + path halving matches quadratic rulesShareCluster semantics across edge cases', () => {
        const cases: PraxisDiagnosticCard[][] = [
            [makeCard('HYG-STB-002', 'block', 0), makeCard('HYG-STB-002', 'warn', 1)],
            [
                makeCard('HYG-STB-002', 'warn', 0),
                makeCard('HYG-STB-002', 'block', 1),
                makeCard('GOV-SAN-001', 'info', 2),
            ],
            [
                makeCard('HYG-STB-002', 'warn', 0),
                makeCard('SEC-LEAK-001', 'block', 1),
                makeCard('GOV-SAN-001', 'info', 2),
            ],
            [
                makeCard('ARCH-ABS-001', 'warn', 0),
                makeCard('PRF-MEM-001', 'info', 1),
                makeCard('SEC-VUL-002', 'block', 2),
                makeCard('HYG-WRAP-001', 'block', 3),
                makeCard('ARCH-FAC-001', 'warn', 4),
                makeCard('GDM-POOL-001', 'warn', 5),
                makeCard('NAM-ABR-001', 'warn', 6),
                makeCard('NAM-ABR-001', 'info', 7),
            ],
        ];

        for (const testCase of cases) {
            expect(aggregateSemanticOverlappingCards(testCase)).toEqual(
                referenceQuadraticAggregateAtLoc(testCase),
            );
        }

        const multiLoc = [
            makeCard('HYG-STB-002', 'block', 0, 'a.ts', 10),
            makeCard('GOV-SAN-001', 'warn', 1, 'a.ts', 11),
            makeCard('CPX-NEST-001', 'warn', 2, 'b.ts', 10),
            makeCard('SIM-GUARD-001', 'block', 3, 'b.ts', 10),
        ];
        const multiRes = aggregateSemanticOverlappingCards(multiLoc);
        expect(multiRes).toHaveLength(3);
        expect(multiRes[2].ruleId).toBe('SIM-GUARD-001');
        expect(multiRes[2].correlatedRules).toEqual(['CPX-NEST-001']);

        const rulePool = [
            'CPX-NEST-001',
            'CPX-NEST-002',
            'SIM-FLAT-002',
            'SIM-GUARD-001',
            'GDM-POOL-001',
            'PRF-MEM-001',
            'PRF-MEM-002',
            'ARCH-ABS-001',
            'ARCH-FAC-001',
            'HYG-WRAP-001',
            'SEC-VUL-002',
        ];
        const stressCards: PraxisDiagnosticCard[] = Array.from({ length: 500 }, (_, idx) =>
            makeCard(rulePool[idx % rulePool.length], idx % 5 === 0 ? 'block' : 'warn', idx),
        );
        expect(aggregateSemanticOverlappingCards(stressCards)).toEqual(
            referenceQuadraticAggregateAtLoc(stressCards),
        );
    });

    it('DSparkConfidenceScheduler calibrates with empirical-Bayes stats, preserves uncalibrated parity, and enforces syntax cap', () => {
        const baseline = new DSparkConfidenceScheduler();
        const seededStats = new Map<string, RuleCalibrationStats>([
            ['UNOBSERVED-RULE', { rule: 'UNOBSERVED-RULE', truePositives: 0, falsePositives: 0 }],
            ['NOISY-RULE', { rule: 'NOISY-RULE', truePositives: 2, falsePositives: 38 }],
            ['TRUSTED-RULE', { rule: 'TRUSTED-RULE', truePositives: 190, falsePositives: 2 }],
        ]);
        const calibrated = new DSparkConfidenceScheduler({ calibrationStats: seededStats });

        const cleanStep = {
            filePath: 'src/ok.ts',
            replacementText: 'if (!x) return 0;\nreturn x;',
            targetText: 'if (x) { return x; }',
        };

        expect(calibrated.scoreStep(cleanStep, 0)).toEqual(baseline.scoreStep(cleanStep, 0));
        expect(calibrated.scoreStep({ ...cleanStep, ruleId: 'UNOBSERVED-RULE' }, 0)).toEqual(
            baseline.scoreStep(cleanStep, 0),
        );

        const rawScore = baseline.scoreStep(cleanStep, 0).compositeConfidence;
        const noisyExpected =
            Math.round(
                calibrateRuleConfidence(rawScore, seededStats.get('NOISY-RULE')).calibrated * 1000,
            ) / 1000;
        const noisyResult = calibrated.scoreStep({ ...cleanStep, ruleId: 'NOISY-RULE' }, 0);
        expect(noisyResult.compositeConfidence).toBe(noisyExpected);
        expect(noisyResult.compositeConfidence).toBeLessThan(0.65);
        expect(noisyResult.isConfident).toBe(false);

        const dynamic = new DSparkConfidenceScheduler({ confidenceThreshold: 0.65 });
        for (let i = 0; i < 20; i++) {
            dynamic.recordOutcome('DYNAMIC-BAD', false);
        }
        const rollout = dynamic.evaluateSafePrefixRollout([
            { id: 's0', filePath: 'a.ts', replacementText: 'return 1;' },
            { id: 's1', ruleId: 'DYNAMIC-BAD', ...cleanStep },
            { id: 's2', filePath: 'a.ts', replacementText: 'return 2;' },
        ]);
        expect(rollout.isTruncated).toBe(true);
        expect(rollout.acceptedCount).toBe(1);
        expect(rollout.prunedCount).toBe(2);

        const brokenSyntax = calibrated.scoreStep(
            {
                ruleId: 'TRUSTED-RULE',
                filePath: 'src/broken.ts',
                replacementText: 'function bad() { const x = "unclosed;',
            },
            0,
        );
        expect(brokenSyntax.syntaxScore).toBeLessThan(0.65);
        expect(brokenSyntax.compositeConfidence).toBeLessThanOrEqual(0.45);
        expect(brokenSyntax.isConfident).toBe(false);
    });
});
