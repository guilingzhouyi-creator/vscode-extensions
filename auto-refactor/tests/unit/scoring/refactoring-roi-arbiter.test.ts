/**
 * Module: Unit Tests — Agent Refactoring ROI & Patch Safety Arbiter
 * File Path: tests/unit/scoring/refactoring-roi-arbiter.test.ts
 * Architecture Role: Verifies automated agent patch arbitration (AUTO_APPLY, HUMAN_REVIEW,
 *   AUTO_REJECT), refactoring ROI, patch safety index, anti-gaming safeguards, and breaking
 *   API drift deterrence.
 * Dependencies & Triggers: Vitest unit suite; consumes `arbitrateAgentPatch` and
 *   `ChangeQualityArbiter` from `src/core/scoring/change-quality-arbiter`.
 * Responsibilities:
 *   1. Verify AUTO_APPLY verdict for high-ROI, safe, regression-free refactoring patches;
 *   2. Verify AUTO_REJECT verdict for breaking API drift and score-gaming attempts;
 *   3. Verify HUMAN_REVIEW verdict for borderline or partially-covered changes;
 *   4. Verify `ChangeQualityArbiter` class facade and mathematical ROI/safety invariants.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    ChangeQualityArbiter,
    arbitrateAgentPatch,
    type ChangeEvaluationInput,
} from '../../../src/core/scoring/change-quality-arbiter';
import { SEVERITY_WARNING } from '../../../src/core/types';

describe('Agent Refactoring ROI & Patch Safety Arbiter', () => {
    it('returns AUTO_APPLY for a high-ROI, safe, regression-free refactoring patch', () => {
        const input: ChangeEvaluationInput = {
            filePath: 'src/core/math-parser.ts',
            beforeContent: 'function parseExpression() { /* 80 lines of nested ifs */ }',
            afterContent:
                'function parseExpression() { return cleanPipeline(); }\nfunction cleanPipeline() {}',
            beforeScore: 65,
            afterScore: 85,
            existingIssues: [
                {
                    id: 'complexity:CPX-HOP-001:src/core/math-parser.ts:1',
                    analyzer: 'complexity',
                    rule: 'CPX-HOP-001',
                    severity: SEVERITY_WARNING,
                    message: 'jump',
                    location: {
                        file: 'src/core/math-parser.ts',
                        start: { line: 1, column: 1 },
                        end: { line: 1, column: 10 },
                    },
                    detail: {},
                },
            ],
            newIssues: [],
            regressionIssues: [],
        };

        const arbiter = new ChangeQualityArbiter();
        const result = arbiter.arbitratePatch(input, {
            centralityMultiplier: 1.5,
            hasApiDrift: false,
            uncoveredRiskScore: 0.0,
            semanticBleedScore: 0.0,
        });

        expect(result.decision).toBe('AUTO_APPLY');
        expect(result.safety.safetyIndex).toBeGreaterThanOrEqual(0.95);
        expect(result.roi.roi).toBeGreaterThanOrEqual(2.0);
        expect(result.baseEvaluation.verdict).toBe('approved');
    });

    it('returns AUTO_REJECT for breaking API drift and maintenance debt injection', () => {
        const driftInput: ChangeEvaluationInput = {
            filePath: 'src/api/public-client.ts',
            beforeContent: 'export function queryUser(id: string, token: string) {}',
            afterContent: 'export function queryUser(id: number) {}',
            beforeScore: 80,
            afterScore: 90,
        };

        const driftResult = arbitrateAgentPatch(driftInput, {
            hasApiDrift: true,
        });
        expect(driftResult.decision).toBe('AUTO_REJECT');
        expect(driftResult.safety.safetyIndex).toBeLessThan(0.7);

        const gamingInput: ChangeEvaluationInput = {
            filePath: 'src/utils.ts',
            beforeContent: 'const a = 1;',
            afterContent: 'const a = 1;\n// eslint-disable-next-line\n// @ts-ignore',
            beforeScore: 80,
            afterScore: 80,
        };

        const gamingResult = arbitrateAgentPatch(gamingInput);
        expect(gamingResult.decision).toBe('AUTO_REJECT');
    });

    it('returns HUMAN_REVIEW for borderline and partially uncovered changes', () => {
        const input: ChangeEvaluationInput = {
            filePath: 'src/service/order.ts',
            beforeContent: 'function processOrder() { return 1; }',
            afterContent:
                'function processOrder() { return calculateTax() + 1; }\nfunction calculateTax() { return 0; }',
            beforeScore: 75,
            afterScore: 80,
            existingIssues: [],
            newIssues: [],
        };

        const result = arbitrateAgentPatch(input, {
            uncoveredRiskScore: 0.45,
            centralityMultiplier: 1.0,
        });

        expect(result.decision).toBe('HUMAN_REVIEW');
        expect(result.safety.safetyIndex).toBeGreaterThanOrEqual(0.7);
        expect(result.safety.safetyIndex).toBeLessThan(0.9);
    });
});
