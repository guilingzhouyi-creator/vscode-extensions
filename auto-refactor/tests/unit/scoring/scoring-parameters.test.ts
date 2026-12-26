/**
 * Module: Unit Test — Scoring Parameters & Operator Invariants
 * File Path: tests/unit/scoring/scoring-parameters.test.ts
 * Architecture Role: Locks the scoring parameter single source of truth and mathematical
 *   invariants: default resolution, deep partial overrides, boundary rejection, macro-file
 *   damping continuity, clone-density originality, non-compensatory CAI aggregation,
 *   canonical anti-gaming conjunction, and TDR pillar prefix closure.
 * Dependencies & Triggers: Consumes vitest, scoring-parameters, scorer-formulas, anti-gaming,
 *   autonomy-scorer, scoringTypes, and repo rule-catalog.json; executed via `vitest run`.
 * Responsibilities: Assert scoring parameter contracts and closure invariants.
 * Exit Semantics & Design Rationale: Isolates synthetic autonomy scans under `os.tmpdir()`
 *   with unconditional path-jailed cleanup in `afterAll`.
 */

import fs from 'node:fs';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { evaluateAntiGamingConjunction } from '../../../src/core/scoring/anti-gaming';
import { evaluateProjectAutonomy } from '../../../src/core/scoring/autonomy-scorer';
import {
    SATURATION_HALFPOINT,
    applyScaleDampedScores,
    computeSecurityCeiling,
    sanitizeScaleFactor,
} from '../../../src/core/scoring/scorer-formulas';
import {
    DEFAULT_SCORING_CONFIG,
    assertValidScoringConfig,
    resolveScoringConfig,
} from '../../../src/core/scoring/scoring-parameters';
import type { FileMetric, ScanConfig } from '../../../src/core/types';
import {
    AUTO_ROOT,
    WORKSPACE_ROOT,
    cleanupSandboxes,
    createTempSandbox,
    deductionsOf,
    makeSyntheticFile,
    makeSyntheticIssues,
} from './scoring-parameters-fixtures';

afterAll(() => cleanupSandboxes());

describe('Scoring Parameters & Operator Invariants', () => {
    it('resolves frozen defaults and deep-merges partial overrides without mutation', () => {
        const base = resolveScoringConfig();
        expect(base).toBe(DEFAULT_SCORING_CONFIG);
        expect(Object.isFrozen(base)).toBe(true);

        const autonomyMass =
            base.autonomy.weights.effectiveLoc +
            base.autonomy.weights.symbolCall +
            base.autonomy.weights.domainKernel +
            base.autonomy.weights.codeOriginality +
            base.autonomy.weights.supplyChainResilience +
            base.autonomy.weights.criticalPathAutonomy;
        expect(Math.abs(autonomyMass - 1.0)).toBeLessThan(1e-9);
        expect(base.autonomy.aggregationMode).toBe('geometric');

        const tuned = resolveScoringConfig({
            autonomy: { weights: { codeOriginality: 0.4 }, aggregationMode: 'arithmetic' },
            quality: { saturationHalfpoint: 12 },
        });
        expect(tuned.autonomy.weights.codeOriginality).toBe(0.4);
        expect(tuned.autonomy.weights.effectiveLoc).toBe(
            DEFAULT_SCORING_CONFIG.autonomy.weights.effectiveLoc,
        );
        expect(tuned.autonomy.aggregationMode).toBe('arithmetic');
        expect(tuned.quality.saturationHalfpoint).toBe(12);
        expect(tuned.quality.macroFileKneeScale).toBe(
            DEFAULT_SCORING_CONFIG.quality.macroFileKneeScale,
        );
        expect(DEFAULT_SCORING_CONFIG.autonomy.aggregationMode).toBe('geometric');
    });

    it('rejects invalid weights, ratios, and scale constants at the boundary', () => {
        const zeroMass = resolveScoringConfig({
            autonomy: {
                weights: {
                    effectiveLoc: 0,
                    symbolCall: 0,
                    domainKernel: 0,
                    codeOriginality: 0,
                    supplyChainResilience: 0,
                    criticalPathAutonomy: 0,
                },
            },
        });
        expect(() => assertValidScoringConfig(zeroMass)).toThrow(RangeError);

        const negative = resolveScoringConfig({ autonomy: { weights: { effectiveLoc: -0.5 } } });
        expect(() => assertValidScoringConfig(negative)).toThrow(RangeError);

        const badRatio = resolveScoringConfig({
            antiGaming: { semanticChangeRatioThreshold: 1.5 },
        });
        expect(() => assertValidScoringConfig(badRatio)).toThrow(RangeError);

        const badHalfpoint = resolveScoringConfig({ quality: { saturationHalfpoint: 0 } });
        expect(() => assertValidScoringConfig(badHalfpoint)).toThrow(RangeError);

        expect(assertValidScoringConfig(resolveScoringConfig())).toBeTruthy();
    });

    it('preserves scale factor continuity at the knee and macro-file damping', () => {
        expect(Math.abs(sanitizeScaleFactor(1) - 1)).toBeLessThan(1e-9);

        const microTop = sanitizeScaleFactor(0.9999);
        expect(microTop).toBeLessThanOrEqual(1.0);
        expect(microTop).toBeGreaterThan(0.99);

        const microLow = sanitizeScaleFactor(0.0001);
        expect(microLow).toBeGreaterThan(0.19);
        expect(microLow).toBeLessThan(0.21);

        const knee = DEFAULT_SCORING_CONFIG.quality.macroFileKneeScale;
        expect(Math.abs(sanitizeScaleFactor(knee) - sanitizeScaleFactor(knee - 1e-6))).toBeLessThan(
            1e-4,
        );

        const huge = sanitizeScaleFactor(100);
        expect(huge).toBeLessThan(20);
        expect(huge).toBeGreaterThan(knee);

        let previous = 0;
        for (let scale = knee; scale <= 500; scale += 1) {
            const value = sanitizeScaleFactor(scale);
            expect(value).toBeGreaterThanOrEqual(previous);
            previous = value;
        }

        const damped = applyScaleDampedScores(
            deductionsOf({ maintainability: 500 }),
            100,
        ).maintainability;
        const linearEquivalent = (100 * SATURATION_HALFPOINT) / (SATURATION_HALFPOINT + 500 / 100);
        expect(damped).toBeLessThan(linearEquivalent);
    });

    it('parameterizes security attack surface ceiling under symbol and LOC pressure', () => {
        const cleanMetric = {
            file: 'src/clean.ts',
            lines: 0,
            nonBlankLines: 0,
            functions: 0,
            maxNestingDepth: 0,
            topLevelDeclarations: 0,
            exportedSymbols: 0,
        } as FileMetric;
        const exposedMetric = {
            file: 'src/exposed.ts',
            lines: 5000,
            nonBlankLines: 5000,
            functions: 0,
            maxNestingDepth: 0,
            topLevelDeclarations: 0,
            exportedSymbols: 500,
        } as FileMetric;

        const clean = computeSecurityCeiling(cleanMetric);
        expect(clean).toBeGreaterThan(99.4);
        expect(clean).toBeLessThan(100);

        const exposed = computeSecurityCeiling(exposedMetric);
        expect(exposed).toBeGreaterThanOrEqual(99.2);
        expect(exposed).toBeLessThan(clean);

        const tuned = computeSecurityCeiling(exposedMetric, 1, {
            exportWeight: 0.6,
            locWeight: 0.4,
            exportLimit: 30,
            locLimit: 500,
            maxDiscount: 1.0,
            baselineLines: 100,
            epistemicBaseReserve: 0.25,
        });
        expect(tuned).toBeLessThan(exposed);
    });

    it('scales originality by clone density and decouples duplicate-literal counts', () => {
        const tempDir = createTempSandbox('scoring-originality-');
        const config = { root: tempDir } as unknown as ScanConfig;

        const largeClean = evaluateProjectAutonomy([makeSyntheticFile(2000)], [], config);
        expect(largeClean.dimensions.codeOriginality).toBeGreaterThan(99.0);
        expect(largeClean.dimensions.codeOriginality).toBeLessThan(100);

        const literalIssues = makeSyntheticIssues(
            60,
            'duplicate-literal',
            'constants',
            'info',
            'repeated literal',
        );
        const literalHeavy = evaluateProjectAutonomy(
            [makeSyntheticFile(2000)],
            literalIssues,
            config,
        );
        expect(literalHeavy.dimensions.codeOriginality).toBe(largeClean.dimensions.codeOriginality);

        const smallClones = makeSyntheticIssues(
            5,
            'HYG-CLN-001',
            'hygiene',
            'warning',
            'duplicate block',
        );
        const bigClones = makeSyntheticIssues(
            20,
            'HYG-CLN-001',
            'hygiene',
            'warning',
            'duplicate block',
        );
        const smallTree = evaluateProjectAutonomy([makeSyntheticFile(1000)], smallClones, config);
        const bigTree = evaluateProjectAutonomy([makeSyntheticFile(4000)], bigClones, config);
        expect(
            Math.abs(smallTree.dimensions.codeOriginality - bigTree.dimensions.codeOriginality),
        ).toBeLessThan(1.0);

        const hotClones = makeSyntheticIssues(
            80,
            'HYG-CLN-001',
            'hygiene',
            'warning',
            'duplicate block',
        );
        const hotTree = evaluateProjectAutonomy([makeSyntheticFile(1000)], hotClones, config);
        expect(hotTree.dimensions.codeOriginality).toBeLessThan(50);
    });

    it('enforces non-compensatory geometric CAI aggregation for vendor-dominated trees', () => {
        const tempDir = createTempSandbox('scoring-aggregation-');
        const config = { root: tempDir } as unknown as ScanConfig;
        const metrics: FileMetric[] = [
            {
                file: 'src/core/math.ts',
                lines: 800,
                characters: 24000,
                nonBlankLines: 800,
                content: 'export function add(a: number, b: number) { return a + b; }',
            } as unknown as FileMetric,
        ];

        const geometric = evaluateProjectAutonomy(metrics, [], config);
        const arithmetic = evaluateProjectAutonomy(metrics, [], {
            ...config,
            scoring: { autonomy: { aggregationMode: 'arithmetic' } },
        } as unknown as ScanConfig);
        expect(geometric.compositeAutonomyIndex).toBe(arithmetic.compositeAutonomyIndex);

        const webTree = evaluateProjectAutonomy(
            [
                {
                    file: 'src/vendor/lib.js',
                    lines: 3000,
                    characters: 90000,
                    nonBlankLines: 3000,
                    content: '/* vendor */',
                } as unknown as FileMetric,
                {
                    file: 'src/wrapper.ts',
                    lines: 20,
                    characters: 600,
                    nonBlankLines: 20,
                    content: 'import * as sdk from "@aws-sdk/client-s3";\nexport function run() {}',
                } as unknown as FileMetric,
            ],
            [],
            config,
        );
        expect(webTree.compositeAutonomyIndex).toBeLessThan(60);
        expect(webTree.dimensions.effectiveLocAutonomy).toBeLessThan(20);
    });

    it('enforces the canonical anti-gaming conjunction across boundary and hostile inputs', () => {
        const trivialClaim = evaluateAntiGamingConjunction({
            changedEloc: 10,
            totalEloc: 1000,
            netDebtEliminated: 0,
            gamingPenalty: 0,
            claimsScoreGain: true,
        });
        expect(trivialClaim.isGaming).toBe(true);
        expect(trivialClaim.verdictCode).toBe('BLOCK_GAMING_DETECTED');

        expect(
            evaluateAntiGamingConjunction({
                changedEloc: 400,
                totalEloc: 1000,
                netDebtEliminated: 0,
                gamingPenalty: 0,
                claimsScoreGain: true,
            }).isGaming,
        ).toBe(false);

        expect(
            evaluateAntiGamingConjunction({
                changedEloc: 10,
                totalEloc: 1000,
                netDebtEliminated: 12,
                gamingPenalty: 0,
                claimsScoreGain: true,
            }).isGaming,
        ).toBe(false);

        expect(
            evaluateAntiGamingConjunction({
                changedEloc: 5,
                totalEloc: 1000,
                netDebtEliminated: 0,
                gamingPenalty: 0,
                claimsScoreGain: false,
            }).isGaming,
        ).toBe(false);

        expect(
            evaluateAntiGamingConjunction({
                changedEloc: 500,
                totalEloc: 1000,
                netDebtEliminated: 20,
                gamingPenalty: 15,
                claimsScoreGain: false,
            }).isGaming,
        ).toBe(true);

        expect(
            evaluateAntiGamingConjunction({
                changedEloc: 150,
                totalEloc: 1000,
                netDebtEliminated: 0,
                gamingPenalty: 0,
                claimsScoreGain: true,
            }).isGaming,
        ).toBe(true);

        expect(
            evaluateAntiGamingConjunction({
                changedEloc: Number.NaN,
                totalEloc: Number.NaN,
                netDebtEliminated: Number.NaN,
                gamingPenalty: Number.NaN,
                claimsScoreGain: true,
            }).isGaming,
        ).toBe(false);
    });

    it('maintains TDR pillar prefix closure against rule-catalog.json', () => {
        const catalogPath = path.join(WORKSPACE_ROOT, 'scripts', 'common', 'rule-catalog.json');
        const catalog = JSON.parse(fs.readFileSync(catalogPath, 'utf8')) as {
            rules?: Array<{ id?: string }>;
        };
        const prefixes = new Set<string>();
        for (const rule of catalog.rules ?? []) {
            const match = /^([A-Z]{2,4})-/.exec(rule.id ?? '');
            if (match) prefixes.add(match[1]);
        }

        const tdrPath = path.join(AUTO_ROOT, 'src', 'core', 'scoring', 'technical-debt-ratio.ts');
        const source = fs.readFileSync(tdrPath, 'utf8');
        const declared = new Set<string>();
        for (const match of source.matchAll(/'([A-Z]{2,4})-':/g)) {
            declared.add(match[1]);
        }

        const missing = [...prefixes].filter((prefix) => !declared.has(prefix));
        expect(missing).toEqual([]);
    });
});
