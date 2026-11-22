/**
 * Module: Unit Tests — Feedback Adaptive Supervisor & Incident Ledger
 * File Path: tests/unit/governance/feedback-adaptive-supervisor.test.ts
 * Architecture Role: Verifies incident & rollback accounting, rule confidence dampening
 *     (`0.2 <= multiplier <= 0.6`), architectural stability boost (`[1.15, 1.25]`),
 *     gradient-descent tri-plane weight evolution (`Ws + Wd + Wf = 1.0`), and serialization.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `FeedbackIncidentLedger` and `FeedbackAdaptiveSupervisor`.
 * Responsibilities:
 *     1. Verify adoption, rollback dampening, and stability milestone boost intervals;
 *     2. Verify gradient-descent weight updates across dynamic and static attributions;
 *     3. Verify state export/import fidelity and governance summary counters.
 * Exit Semantics & Design Rationale: Pure in-memory ledger and supervisor assertions; zero I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    FeedbackAdaptiveSupervisor,
    FeedbackIncidentLedger,
} from '../../../src/core/praxis/feedback-adaptive-supervisor';

/** Seed a ledger with adoption, two rollbacks, and three stability milestones. */
function buildSeededLedger(): FeedbackIncidentLedger {
    const ledger = new FeedbackIncidentLedger();
    ledger.recordRuleAdoption('RULE-LOOP-001');
    ledger.recordRuleAdoption('RULE-LOOP-001');
    ledger.recordRuleRollback(
        'RULE-MAP-CONVERT',
        'src/core/engine/hot-loop.ts',
        'Reverted: map allocation caused 120ms GC pause in 60fps frame cycle',
        90.0,
        15.0,
    );
    ledger.recordRuleRollback(
        'RULE-MAP-CONVERT',
        'src/core/network/packet-processor.ts',
        'Reverted: performance regression in high-throughput network loop',
        88.0,
        22.0,
    );
    ledger.recordStabilityMilestone('zero_transient_pooling', 'WebGames/scripts/bullet_spawner.gd');
    ledger.recordStabilityMilestone(
        'zero_transient_pooling',
        'WebGames/scripts/particle_pipeline.gd',
    );
    ledger.recordStabilityMilestone(
        'zero_transient_pooling',
        'WebGames/scripts/state_broadcaster.gd',
    );
    return ledger;
}

describe('FeedbackIncidentLedger reliability dampening and stability boosts', () => {
    it('tracks adoptions, dampens rolled-back rules, and boosts proven stability patterns', () => {
        const ledger = buildSeededLedger();

        const adopted = ledger.getRuleReliability('RULE-LOOP-001');
        expect(adopted.adoptions).toBe(2);
        expect(adopted.rollbacks).toBe(0);
        expect(adopted.confidenceMultiplier).toBe(1.0);

        const dampened = ledger.getRuleReliability('RULE-MAP-CONVERT');
        expect(dampened.rollbacks).toBe(2);
        expect(dampened.confidenceMultiplier).toBeLessThanOrEqual(0.6);
        expect(dampened.confidenceMultiplier).toBeGreaterThanOrEqual(0.2);

        const stability = ledger.getPatternStability('zero_transient_pooling');
        expect(stability.milestoneCount).toBe(3);
        expect(stability.stabilityBoostFactor).toBeGreaterThanOrEqual(1.15);
        expect(stability.stabilityBoostFactor).toBeLessThanOrEqual(1.25);

        const exported = ledger.exportState();
        expect(exported.incidents.length).toBeGreaterThanOrEqual(3);
        expect(exported.ruleRollbacks['RULE-MAP-CONVERT']).toBe(2);

        const restored = new FeedbackIncidentLedger();
        restored.importState(exported);
        const restoredStats = restored.getRuleReliability('RULE-MAP-CONVERT');
        expect(restoredStats.rollbacks).toBe(2);
        expect(restoredStats.confidenceMultiplier).toBe(dampened.confidenceMultiplier);
    });
});

describe('FeedbackAdaptiveSupervisor gradient weight evolution and summary', () => {
    it('evolves tri-plane weights with unit sum and adjusts confidence/score', () => {
        const ledger = buildSeededLedger();
        const initialWeights = { Ws: 0.5, Wd: 0.35, Wf: 0.15 };
        const supervisor = new FeedbackAdaptiveSupervisor(ledger, initialWeights, 0.02);
        expect(supervisor.getWeights()).toEqual(initialWeights);

        const stepOne = supervisor.evolveFromOutcome({
            predictedScore: 92.0,
            actualOutcomeScore: 25.0,
            attributionPlane: 'dynamic',
            reason: 'Thread lock under heavy concurrent load',
        });
        const weightsOne = supervisor.getWeights();
        expect(stepOne.stepIndex).toBe(1);
        expect(stepOne.error).toBe(-67.0);
        expect(weightsOne.Wd).toBeGreaterThan(initialWeights.Wd);
        expect(weightsOne.Ws).toBeLessThan(initialWeights.Ws);
        expect(Math.round((weightsOne.Ws + weightsOne.Wd + weightsOne.Wf) * 1000) / 1000).toBe(1.0);

        const stepTwo = supervisor.evolveFromOutcome({
            predictedScore: 88.0,
            actualOutcomeScore: 40.0,
            attributionPlane: 'static',
            reason: 'Cyclic dependency caused build break and cross-domain pollution',
        });
        const weightsTwo = supervisor.getWeights();
        expect(stepTwo.stepIndex).toBe(2);
        expect(weightsTwo.Ws).toBeGreaterThan(weightsOne.Ws);
        expect(Math.round((weightsTwo.Ws + weightsTwo.Wd + weightsTwo.Wf) * 1000) / 1000).toBe(1.0);

        expect(supervisor.adjustRuleConfidence('RULE-MAP-CONVERT', 0.9)).toBeLessThan(0.9);
        expect(supervisor.applyArchitectureBoost('zero_transient_pooling', 80.0)).toBeGreaterThan(
            80.0,
        );

        const summary = supervisor.generateGovernanceSummary();
        expect(summary.totalIncidents).toBeGreaterThanOrEqual(3);
        expect(summary.rollbacksCount).toBeGreaterThanOrEqual(2);
        expect(summary.evolutionStepsCount).toBe(2);
        expect(summary.dampenedRulesCount).toBeGreaterThanOrEqual(1);
        expect(summary.boostedPatternsCount).toBeGreaterThanOrEqual(1);
    });
});
