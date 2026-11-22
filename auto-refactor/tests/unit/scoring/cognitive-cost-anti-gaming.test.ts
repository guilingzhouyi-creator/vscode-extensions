/**
 * Module: Unit Tests — Net Cognitive Cost & Anti-Gaming Governance
 * File Path: tests/unit/scoring/cognitive-cost-anti-gaming.test.ts
 * Architecture Role: Validates Net Cognitive Cost modeling, anti-mechanical splitting gaming
 *   safeguards (CPX-HOP-001), and integration with the anti-gaming scoring pipeline.
 * Dependencies & Triggers: Vitest unit suite; consumes `evaluateNetCognitiveCost` and
 *   `isTrivialForwardingWrapper` from `cognitive-cost-model`, and `detectScoreGaming` from
 *   `anti-gaming`.
 * Responsibilities:
 *   1. Assert trivial forwarding wrapper recognition vs branching logic;
 *   2. Assert positive net cognitive gain for authentic refactoring;
 *   3. Assert CPX-HOP-001 emission and hop penalty for mechanical wrapper inflation;
 *   4. Assert integrated `detectScoreGaming` flagging of excessive trivial forwarders;
 *   5. Assert exemption for small pure utility helpers (`loc <= 3`, non-forwarding).
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import { detectScoreGaming } from '../../../src/core/scoring/anti-gaming';
import {
    evaluateNetCognitiveCost,
    isTrivialForwardingWrapper,
    type FunctionDecompositionMetric,
} from '../../../src/core/scoring/cognitive-cost-model';

describe('Net Cognitive Cost & Anti-Gaming Governance', () => {
    it('recognizes trivial forwarding wrappers while excluding branching logic', () => {
        const trivial1 = 'return this.service.fetchData(id);';
        const trivial2 = 'return calculate(a, b);';
        const trivial3 = 'this.logger.log(msg);';
        const nonTrivial = `
            if (a > 10) {
                return a * 2;
            }
            return a + b;
        `;

        expect(isTrivialForwardingWrapper(trivial1)).toBe(true);
        expect(isTrivialForwardingWrapper(trivial2)).toBe(true);
        expect(isTrivialForwardingWrapper(trivial3)).toBe(true);
        expect(isTrivialForwardingWrapper(nonTrivial)).toBe(false);
    });

    it('rewards authentic refactoring with positive net cognitive gain and no gaming issues', () => {
        const functions: FunctionDecompositionMetric[] = [
            { name: 'parseHeader', loc: 15, cc: 4, callDepth: 1, isForwardingWrapper: false },
            { name: 'parseBody', loc: 20, cc: 6, callDepth: 1, isForwardingWrapper: false },
            { name: 'parseTrailer', loc: 10, cc: 3, callDepth: 1, isForwardingWrapper: false },
            { name: 'orchestrate', loc: 12, cc: 4, callDepth: 0, isForwardingWrapper: false },
        ];

        const result = evaluateNetCognitiveCost('src/parser.ts', functions, 25);
        expect(result.isGaming).toBe(false);
        expect(result.netCognitiveGain).toBeGreaterThan(10);
        expect(result.issues).toHaveLength(0);
    });

    it('flags mechanical wrapper explosion with CPX-HOP-001 and hop depth penalty', () => {
        const functions: FunctionDecompositionMetric[] = [
            { name: 'forwardA', loc: 2, cc: 1, callDepth: 1, isForwardingWrapper: true },
            { name: 'forwardB', loc: 2, cc: 1, callDepth: 2, isForwardingWrapper: true },
            { name: 'forwardC', loc: 2, cc: 1, callDepth: 3, isForwardingWrapper: true },
            { name: 'forwardD', loc: 2, cc: 1, callDepth: 4, isForwardingWrapper: true },
            { name: 'actualWork', loc: 30, cc: 15, callDepth: 5, isForwardingWrapper: false },
        ];

        const result = evaluateNetCognitiveCost('src/gaming_controller.ts', functions, 16);
        expect(result.isGaming).toBe(true);
        expect(result.hopPenalty).toBeGreaterThanOrEqual(6);

        const hopIssue = result.issues.find((issue) => issue.rule === 'CPX-HOP-001');
        expect(hopIssue).toBeDefined();
        expect(hopIssue?.message).toContain('trivial forwarding wrappers');
    });

    it('detects integrated score gaming for excessive trivial facade forwarders', () => {
        const gamingSource = `
            export class FacadeService {
                methodA(x) { return this.worker.methodA(x); }
                methodB(x) { return this.worker.methodB(x); }
                methodC(x) { return this.worker.methodC(x); }
                methodD(x) { return this.worker.methodD(x); }
                methodE(x) { return this.worker.methodE(x); }
            }
        `;

        const result = detectScoreGaming('src/facade.ts', gamingSource);
        expect(result.hasGaming).toBe(true);
        const hopIssue = result.issues.find((issue) => issue.rule === 'CPX-HOP-001');
        expect(hopIssue).toBeDefined();
    });

    it('exempts small pure utility helpers that do not forward calls', () => {
        const pureHelpers: FunctionDecompositionMetric[] = [
            { name: 'clamp', loc: 3, cc: 2, callDepth: 1, isForwardingWrapper: false },
            { name: 'min', loc: 2, cc: 1, callDepth: 1, isForwardingWrapper: false },
            { name: 'max', loc: 2, cc: 1, callDepth: 1, isForwardingWrapper: false },
            { name: 'computeSum', loc: 8, cc: 3, callDepth: 1, isForwardingWrapper: false },
        ];

        const result = evaluateNetCognitiveCost('src/math_utils.ts', pureHelpers, 10);
        expect(result.isGaming).toBe(false);
        expect(result.wrapperCount).toBe(0);
        expect(result.issues).toHaveLength(0);
    });
});
