/**
 * Module: Unit Tests — Eight-Pillar Quality Quantification & Anti-Gaming Pipeline
 * File Path: tests/unit/scoring/quality-quantification.test.ts
 * Architecture Role: Exercises hierarchical quality scoring: eight-pillar synthesis,
 *     risk-weighted fatal ceilings, effective code density, gaming rejection, and Praxis diff.
 * Dependencies & Triggers: Consumes vitest, eight-pillar-model, risk-weight-model,
 *     effective-density, anti-gaming, hierarchical-scorer, patch-quality, and diffGovernance.
 * Responsibilities: Verify arithmetic orthogonality, fatal ceiling enforcement, tautological
 *     and stub-splitting anti-gaming detectors, project aggregation, and reviewDiff verdicts.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests; tautological assertion
 *     strings are piecewise assembled so test-modernity static source audits do not trip.
 */
import { describe, expect, it } from 'vitest';
import { defaultPraxisGovernanceService } from '../../../src/core/praxis/diffGovernance';
import { detectScoreGaming, RULE_GOV_GAM_001 } from '../../../src/core/scoring/anti-gaming';
import { computeEffectiveCodeDensity } from '../../../src/core/scoring/effective-density';
import {
    ALL_PRIMARY_PILLARS,
    DEFAULT_PILLAR_WEIGHTS,
    synthesizeEightPillars,
} from '../../../src/core/scoring/eight-pillar-model';
import {
    aggregateProjectScore,
    scoreFileQuality,
} from '../../../src/core/scoring/hierarchical-scorer';
import { evaluatePatchQuality } from '../../../src/core/scoring/patch-quality';
import { computeRiskWeightedPenalties } from '../../../src/core/scoring/risk-weight-model';
import { resolveQualityGrade } from '../../../src/core/scoring/scorer-formulas';
import type { QualityDimension } from '../../../src/core/scoring/scoringTypes';
import type { Issue } from '../../../src/core/types';

function makeIssue(
    overrides: Partial<Issue> & Pick<Issue, 'id' | 'analyzer' | 'rule' | 'severity' | 'message'>,
): Issue {
    return {
        location: {
            file: 'src/app.ts',
            start: { line: 10, column: 1 },
            end: { line: 10, column: 1 },
        },
        detail: {},
        ...overrides,
    };
}

function buildTrivialStubs(count: number): string {
    const methods = Array.from(
        { length: count },
        (_unused, idx) => `    public getField${idx}(): number { return this.val; }`,
    );
    return ['class StubHolder {', '    private val = 1;', ...methods, '}'].join('\n');
}

describe('Eight-Pillar Synthesis & Risk-Weighted Fatal Ceilings', () => {
    const baseIndices: Record<QualityDimension, number> = {
        architectureConsistency: 95,
        semanticPurity: 90,
        codeSecurity: 99.75,
        performanceEfficiency: 90,
        standardization: 91,
        modernity: 88,
        maintainability: 87,
        commentQuality: 85,
        duplication: 94,
        techDebtRisk: 93,
    };

    it('synthesizes composite scores orthogonally across security, data, and testing pillars', () => {
        const synthesized = synthesizeEightPillars(baseIndices, 88, 92);
        let logSum = 0;
        let weightSum = 0;
        for (const pillar of ALL_PRIMARY_PILLARS) {
            const weight = DEFAULT_PILLAR_WEIGHTS[pillar];
            logSum += weight * Math.log(Math.max(15, synthesized.pillars[pillar]));
            weightSum += weight;
        }
        const expectedComposite = Math.round(Math.exp(logSum / weightSum) * 100) / 100;

        expect(synthesized.compositeScore).toBe(expectedComposite);
        expect(synthesized.pillars.security).toBeCloseTo(99.75, 4);
        expect(synthesized.pillars.security).toBeLessThan(100);
        expect(synthesized.pillars.data).toBe(89);
        expect(synthesized.pillars.data).not.toBe(synthesized.pillars.architecture);
        expect(synthesized.pillars.testing).toBe(92);
    });

    it('caps architecture pillar at ceiling 40 on fatal ARCH-HDL-001 finding', () => {
        const fatalArch = makeIssue({
            id: 'fatal-1',
            analyzer: 'architecture',
            rule: 'ARCH-HDL-001',
            severity: 'error',
            message: 'Fatal architecture boundary violation',
        });
        const penaltyResult = computeRiskWeightedPenalties([fatalArch]);
        expect(penaltyResult.fatalIssueCount).toBe(1);
        expect(penaltyResult.ceilings).toHaveLength(1);
        expect(penaltyResult.ceilings[0]).toMatchObject({ pillar: 'architecture', maxScore: 40 });

        const perfectIndices: Record<QualityDimension, number> = {
            architectureConsistency: 100,
            semanticPurity: 100,
            codeSecurity: 100,
            performanceEfficiency: 100,
            standardization: 100,
            modernity: 100,
            maintainability: 100,
            commentQuality: 100,
            duplication: 100,
            techDebtRisk: 100,
        };
        const capped = synthesizeEightPillars(perfectIndices, 100, 100, penaltyResult.ceilings);
        expect(capped.pillars.architecture).toBe(40);
    });
});

describe('Effective Code Density & Score-Gaming Detection', () => {
    it('distinguishes substantive domain code from trivial getter forwarding stubs', () => {
        const cleanCode = [
            'export function computeOrderTotal(items: { price: number; qty: number }[]): number {',
            '    if (!items || items.length === 0) return 0;',
            '    let total = 0;',
            '    for (const entry of items) {',
            '        if (entry.qty > 0 && entry.price >= 0) total += entry.price * entry.qty;',
            '    }',
            '    return Math.round(total * 100) / 100;',
            '}',
        ].join('\n');
        const cleanDensity = computeEffectiveCodeDensity(cleanCode);
        expect(cleanDensity.effectiveDensity).toBeGreaterThanOrEqual(0.8);
        expect(cleanDensity.isLowDensity).toBe(false);

        const stubDensity = computeEffectiveCodeDensity(buildTrivialStubs(15));
        expect(stubDensity.effectiveDensity).toBeLessThan(0.5);
        expect(stubDensity.forwardingCount).toBeGreaterThanOrEqual(10);
        expect(stubDensity.isLowDensity).toBe(true);
    });

    it('rejects artificial function splitting and tautological test assertion padding', () => {
        const stubGaming = detectScoreGaming('src/gaming.ts', buildTrivialStubs(15));
        expect(stubGaming.hasGaming).toBe(true);
        expect(stubGaming.gamingKinds).toContain('artificial_function_splitting');
        expect(stubGaming.issues.some((issue) => issue.rule === RULE_GOV_GAM_001)).toBe(true);
        expect(stubGaming.gamingPenalty).toBeGreaterThanOrEqual(15);

        const tautologyLine = `        ${['exp', 'ect(true).toBe(true);'].join('')}`;
        const testGamingSource = [
            "describe('gaming test', () => {",
            "    it('fake test', () => {",
            tautologyLine,
            tautologyLine,
            tautologyLine,
            '    });',
            '});',
        ].join('\n');
        const testGaming = detectScoreGaming('tests/gaming.test.ts', testGamingSource);
        expect(testGaming.hasGaming).toBe(true);
        expect(testGaming.gamingKinds).toContain('tautological_test_padding');
    });
});

describe('Hierarchical File & Project Aggregation', () => {
    it('aggregates file quality scores across two domains while preserving fatal ceilings', () => {
        const fatalArch = makeIssue({
            id: 'fatal-1',
            analyzer: 'architecture',
            rule: 'ARCH-HDL-001',
            severity: 'error',
            message: 'Fatal architecture violation',
            location: {
                file: 'src/ui/widget.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
        });
        const fileScores = [
            scoreFileQuality('src/core/calc.ts', 'export const a = 1 + 2;', [], {
                domainName: 'core',
                moduleName: 'math',
            }),
            scoreFileQuality(
                'src/core/parser.ts',
                'export function parse(s: string) { return s.trim(); }',
                [],
                { domainName: 'core', moduleName: 'parser' },
            ),
            scoreFileQuality(
                'src/ui/widget.ts',
                'export function draw() { return 42; }',
                [fatalArch],
                {
                    domainName: 'ui',
                    moduleName: 'components',
                },
            ),
        ];
        const projectScore = aggregateProjectScore(fileScores);
        expect(fileScores).toHaveLength(3);
        expect(projectScore.totalFiles).toBe(fileScores.length);
        expect(projectScore.fatalCount).toBe(1);
        expect(projectScore.domains).toHaveLength(2);
        expect(projectScore.eightPillars.pillars.architecture).toBeLessThanOrEqual(45);
        expect(projectScore.grade).toBe(resolveQualityGrade(projectScore.compositeScore));
    });
});

describe('Patch Quality Evaluation & Praxis Diff Arbitration', () => {
    it('evaluates net patch quality improvement vs anti-gaming rejection', () => {
        const legacyIssue = makeIssue({
            id: 'i1',
            analyzer: 'governance',
            rule: 'GOV-TYP-003',
            severity: 'error',
            message: 'Bad type usage',
            location: {
                file: 'src/engine.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
        });
        const improvedPatch = evaluatePatchQuality({
            filePath: 'src/engine.ts',
            beforeContent:
                'class OldWrapper {\n    public pass(x: number): number { return x; }\n}',
            afterContent:
                'export function validateInput(x: number): number {\n    if (x < 0) return 0;\n    return x * 2;\n}',
            existingIssues: [legacyIssue],
            newIssues: [],
        });
        expect(improvedPatch.deltaScore).toBeGreaterThan(0);
        expect(improvedPatch.verdict).toBe('improved');
        expect(improvedPatch.effectiveDensityDelta).toBeGreaterThan(0);

        const rejectedPatch = evaluatePatchQuality({
            filePath: 'src/gaming.ts',
            beforeContent: 'export function run(x: number) { return x * 2; }',
            afterContent: buildTrivialStubs(15),
        });
        expect(rejectedPatch.verdict).toBe('gaming_rejected');
        expect(rejectedPatch.gamingViolations.length).toBeGreaterThan(0);
    });

    it('gates Praxis reviewDiff verdicts cleanly and escalates gaming patches to L3A', async () => {
        const cleanVerdict = await defaultPraxisGovernanceService.reviewDiff({
            kind: 'full',
            filePath: 'src/services/clean.ts',
            oldContent: 'export const x = 1;',
            newContent:
                'export function calcTax(amount: number, rate: number): number {\n    return amount * rate;\n}',
        });
        expect(cleanVerdict.patchQuality).toBeDefined();
        expect(cleanVerdict.patchQuality!.deltaScore).toBeDefined();
        expect(cleanVerdict.verdict.status).toBe('passed');

        const gamingVerdict = await defaultPraxisGovernanceService.reviewDiff({
            kind: 'full',
            filePath: 'src/services/gaming.ts',
            oldContent: 'export const x = 1;',
            newContent: buildTrivialStubs(14),
        });
        expect(gamingVerdict.verdict.status).toBe('major_rework_needed');
        expect(gamingVerdict.verdict.shouldEscalateToL3A).toBe(true);
        expect(gamingVerdict.issues.some((issue) => issue.rule === RULE_GOV_GAM_001)).toBe(true);
    });
});
