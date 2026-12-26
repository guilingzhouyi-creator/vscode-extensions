/**
 * Module: Unit Tests — Elastic Technical Debt Budget Engine
 * File Path: tests/unit/governance/validate-elastic-debt-budget.test.ts
 * Architecture Role: Verifies role-aware and scale-aware elastic technical debt envelopes,
 *   sub-linear square-root scaling, health elasticity dampening, circuit breakers,
 *   composite weighted growth limits, and baseline-aware delta debt evaluation.
 * Dependencies & Triggers: Imports evaluateElasticDebtBudget and computeWeightedDebtPoints
 *   from src/api; executed under vitest.
 * Responsibilities:
 *   1. Assert PERMITTED_ZERO_DEBT, scaleFactor sqrt scaling, and health elasticity tiers.
 *   2. Assert PERMITTED_ELASTIC allowance vs BLOCKED_EXCEEDED_BUDGET circuit breaker.
 *   3. Assert weighted points formula, composite growth breach, and baseline delta debt.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic unit tests.
 */

import { describe, expect, it } from 'vitest';
import { computeWeightedDebtPoints, evaluateElasticDebtBudget } from '../../../src/api';

describe('Elastic Technical Debt Budget Engine', () => {
    it('evaluates zero debt, sub-linear square-root scaling, and health elasticity tiers', () => {
        const zeroEval = evaluateElasticDebtBudget(
            { critical: 0, high: 0, medium: 0, low: 0 },
            { totalFiles: 200, compositeScore: 95.0 },
        );
        expect(zeroEval.isWithinBudget).toBe(true);
        expect(zeroEval.verdict).toBe('PERMITTED_ZERO_DEBT');
        expect(zeroEval.violations).toHaveLength(0);

        const smallProject = evaluateElasticDebtBudget({}, { totalFiles: 50 });
        const refProject = evaluateElasticDebtBudget({}, { totalFiles: 200 });
        const largeProject = evaluateElasticDebtBudget({}, { totalFiles: 800 });
        const hugeProject = evaluateElasticDebtBudget({}, { totalFiles: 1800 });
        expect(smallProject.scaleFactor).toBe(1.0);
        expect(refProject.scaleFactor).toBe(1.0);
        expect(largeProject.scaleFactor).toBe(2.0);
        expect(hugeProject.scaleFactor).toBe(3.0);
        expect(largeProject.dynamicLimits.critical).toBeGreaterThan(
            refProject.dynamicLimits.critical,
        );
        expect(largeProject.dynamicLimits.high).toBeGreaterThan(refProject.dynamicLimits.high);

        const aPlus = evaluateElasticDebtBudget({}, { totalFiles: 200, compositeScore: 99.0 });
        const aGrade = evaluateElasticDebtBudget({}, { totalFiles: 200, compositeScore: 96.0 });
        const bGrade = evaluateElasticDebtBudget({}, { totalFiles: 200, compositeScore: 91.0 });
        const cGrade = evaluateElasticDebtBudget({}, { totalFiles: 200, compositeScore: 82.0 });
        const degraded = evaluateElasticDebtBudget({}, { totalFiles: 200, compositeScore: 70.0 });
        expect(aPlus.healthElasticityFactor).toBe(1.25);
        expect(aGrade.healthElasticityFactor).toBe(1.1);
        expect(bGrade.healthElasticityFactor).toBe(1.0);
        expect(cGrade.healthElasticityFactor).toBe(0.7);
        expect(degraded.healthElasticityFactor).toBe(0.4);
        expect(aPlus.dynamicLimits.high).toBeGreaterThan(degraded.dynamicLimits.high);
    });

    it('permits bounded Critical/High debt under healthy envelopes and trips circuit breaker on breach', () => {
        const elasticEval = evaluateElasticDebtBudget(
            { critical: 1, high: 2, medium: 5, low: 20 },
            { totalFiles: 800, compositeScore: 99.0 },
        );
        expect(elasticEval.isWithinBudget).toBe(true);
        expect(elasticEval.verdict).toBe('PERMITTED_ELASTIC');
        expect(elasticEval.violations).toHaveLength(0);

        const breachedEval = evaluateElasticDebtBudget(
            { critical: 10, high: 25 },
            { totalFiles: 800, compositeScore: 99.0 },
        );
        expect(breachedEval.isWithinBudget).toBe(false);
        expect(breachedEval.verdict).toBe('BLOCKED_EXCEEDED_BUDGET');
        expect(breachedEval.violations.length).toBeGreaterThanOrEqual(2);
        const tiers = breachedEval.violations.map((v) => v.tier);
        expect(tiers).toContain('critical');
        expect(tiers).toContain('high');
    });

    it('enforces composite weighted growth limits and baseline-aware delta evaluation', () => {
        const points = computeWeightedDebtPoints({ critical: 2, high: 5, medium: 20, low: 50 });
        expect(points).toBe(2 * 10 + 5 * 3 + 20 * 1 + 50 * 0.2);

        const growthBreach = evaluateElasticDebtBudget(
            { critical: 2, high: 4, medium: 30, low: 50 },
            { totalFiles: 800, compositeScore: 99.0, maxWeightedGrowth: 40 },
        );
        expect(growthBreach.isWithinBudget).toBe(false);
        expect(
            growthBreach.violations.some((v) =>
                v.message.includes('Composite weighted debt growth'),
            ),
        ).toBe(true);

        const baseline = { critical: 1, high: 4, medium: 100, low: 500 };
        const currentScan = { critical: 2, high: 6, medium: 105, low: 520 };
        const deltaEval = evaluateElasticDebtBudget(currentScan, {
            baselineDebt: baseline,
            totalFiles: 800,
            compositeScore: 98.0,
        });
        expect(deltaEval.deltaDebt).toEqual({ critical: 1, high: 2, medium: 5, low: 20 });
        expect(deltaEval.isWithinBudget).toBe(true);
        expect(deltaEval.verdict).toBe('PERMITTED_ELASTIC');
    });
});
