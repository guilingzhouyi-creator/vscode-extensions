/**
 * Module: Unit Tests — Change Quality Arbiter & Anti-Gaming Guard
 * File Path: tests/unit/scoring/change-quality-arbiter.test.ts
 * Architecture Role: Verifies `evaluateChangeQuality` mathematical scoring
 *     (`deltaQ - Regression - ComplexityCost - MaintenanceDebt`), verdict classification
 *     (`approved`, `degraded`, `gaming_rejected`, `neutral`), and micro-increment precision.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `evaluateChangeQuality` from `src/core/scoring/change-quality-arbiter`.
 * Responsibilities:
 *     1. Approve genuine refactorings with positive `deltaQ` and zero regression penalty;
 *     2. Penalize regression findings and suppression maintenance debt accurately;
 *     3. Reject mechanical forwarding splitting (`G-03`) with `gaming_rejected`;
 *     4. Preserve `0.01`-scale micro-increments (`+0.04` -> `'neutral'`).
 * Exit Semantics & Design Rationale: Pure deterministic source-diff evaluation tests.
 */

import { describe, expect, it } from 'vitest';
import { evaluateChangeQuality } from '../../../src/core/scoring/change-quality-arbiter';
import type { Issue } from '../../../src/core/types';

const GENUINE_BEFORE = [
    'export function processItems(items: string[]): string[] {',
    '    const collected: string[] = [];',
    '    for (let idx = 0; idx < items.length; idx++) {',
    '        if (items[idx] && items[idx].length > 0) {',
    '            collected.push(items[idx].trim().toLowerCase());',
    '        }',
    '    }',
    '    return collected;',
    '}',
].join('\n');

const GENUINE_AFTER = [
    'export function processItems(items: readonly string[]): string[] {',
    '    return items',
    '        .filter((item): item is string => Boolean(item && item.trim()))',
    '        .map((item) => item.trim().toLowerCase());',
    '}',
].join('\n');

describe('ChangeQualityArbiter approval and micro-increment precision', () => {
    it('approves genuine refactoring with positive changeScore and zero regression penalty', () => {
        const evaluation = evaluateChangeQuality({
            filePath: 'src/utils/cleaner.ts',
            beforeContent: GENUINE_BEFORE,
            afterContent: GENUINE_AFTER,
            beforeScore: 78.0,
            afterScore: 92.0,
        });
        expect(evaluation.deltaQ).toBe(14.0);
        expect(evaluation.regressionPenalty).toBe(0);
        expect(evaluation.verdict).toBe('approved');
        expect(evaluation.changeScore).toBeGreaterThanOrEqual(10.0);
    });

    it('preserves 0.01-scale micro-increments without collapsing small gains to zero', () => {
        const evaluation = evaluateChangeQuality({
            filePath: 'src/utils/math.ts',
            beforeContent: GENUINE_BEFORE,
            afterContent: GENUINE_AFTER,
            beforeScore: 85.12,
            afterScore: 85.16,
        });
        expect(evaluation.deltaQ).toBe(0.04);
        expect(evaluation.changeScore).toBe(0.04);
        expect(evaluation.verdict).toBe('neutral');
    });
});

describe('ChangeQualityArbiter regression, debt, and anti-gaming guards', () => {
    it('penalizes introduced error regressions and suppression maintenance debt', () => {
        const regressionIssue: Issue = {
            id: 'reg-1',
            analyzer: 'architecture',
            rule: 'ARCH-CYCLE-001',
            severity: 'error',
            message: 'Introduced circular dependency',
            detail: {},
            location: {
                file: 'src/core/solver.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 10 },
            },
        };
        const regressed = evaluateChangeQuality({
            filePath: 'src/core/solver.ts',
            beforeContent: GENUINE_BEFORE,
            afterContent: GENUINE_AFTER,
            beforeScore: 80.0,
            afterScore: 85.0,
            regressionIssues: [regressionIssue],
        });
        expect(regressed.deltaQ).toBe(5.0);
        expect(regressed.regressionPenalty).toBe(15.0);
        expect(regressed.changeScore).toBe(-10.0);
        expect(regressed.verdict).toBe('degraded');

        const debtChange = evaluateChangeQuality({
            filePath: 'src/app.ts',
            beforeContent: 'const a = 1;',
            afterContent: '// @ts-ignore\nconst a = 1;\n// @ts-nocheck\nconst b = 2;',
            beforeScore: 80.0,
            afterScore: 82.0,
        });
        expect(debtChange.maintenanceDebt).toBe(20.0);
        expect(debtChange.changeScore).toBe(-18.0);
        expect(debtChange.verdict).toBe('degraded');
    });
});

describe('ChangeQualityArbiter anti-gaming forwarding-splitting guard', () => {
    it('rejects mechanical forwarding splitting attempts with gaming_rejected', () => {
        const gamingBefore = [
            'export class HeavyService {',
            '    public doWork(): void {',
            '        console.log("step 1");',
            '        console.log("step 2");',
            '        console.log("step 3");',
            '    }',
            '}',
        ].join('\n');
        const gamingAfter = [
            'export class HeavyService {',
            '    public getA(): string { return this.rawA; }',
            '    public getB(): string { return this.rawB; }',
            '    public getC(): string { return this.rawC; }',
            '    public getD(): string { return this.rawD; }',
            '    public getE(): string { return this.rawE; }',
            '    public getF(): string { return this.rawF; }',
            '}',
        ].join('\n');

        const gaming = evaluateChangeQuality({
            filePath: 'src/services/heavy.ts',
            beforeContent: gamingBefore,
            afterContent: gamingAfter,
            beforeScore: 70.0,
            afterScore: 88.0,
        });
        expect(gaming.isGamingRejected).toBe(true);
        expect(gaming.verdict).toBe('gaming_rejected');
        expect(gaming.changeScore).toBeLessThanOrEqual(-50.0);
        expect(gaming.gamingKinds).toContain('artificial_function_splitting');
    });
});
