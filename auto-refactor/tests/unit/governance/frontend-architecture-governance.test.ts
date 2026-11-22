/**
 * Module: Unit Tests — Frontend Architecture & Modernization Governance
 * File Path: tests/unit/governance/frontend-architecture-governance.test.ts
 * Architecture Role: Preserves all 29 validation cases covering pure frontend health metrics,
 *     GDM rule registry integrity, family dimension routing, trajectory recipe synthesis,
 *     WebGames boundary guard declarations, <900 LOC / jargon budgets, and GDScript view scans.
 * Dependencies & Triggers: Vitest unit suite; consumes `src/core/scoring`, `src/core/rules`,
 *     `src/core/trajectory`, `src/analyzers/gdscript-modern`, and `./frontend-architecture-fixtures`.
 * Responsibilities:
 *     1. Run pure mathematical invariant checks (CASE-01..06, CASE-17..20, CASE-25..27, CASE-29);
 *     2. Verify `RULE_REGISTRY` GDM rules, uniqueness, and `familyDimensionOf` routing;
 *     3. Verify `TrajectoryRecipeExtractor` synthesis across all 11 presentation recipe families;
 *     4. Verify `GdscriptModernAnalyzer` synthetic triggers (CASE-23) separately from the live
 *        `WebGames/frontend/views` workspace audit (CASE-24).
 * Exit Semantics & Design Rationale: Separates deterministic unit cases from the real
 *     `WebGames/frontend/views` check so external dirty edits never mask unrelated unit signals.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { GdscriptModernAnalyzer } from '../../../src/analyzers/gdscript-modern';
import { RULE_REGISTRY } from '../../../src/core/rules/registry';
import { detectScoreGaming } from '../../../src/core/scoring/anti-gaming';
import { ArchetypeWeightTuner } from '../../../src/core/scoring/archetype-weight-tuner';
import { familyDimensionOf } from '../../../src/core/scoring/dimension-deductions';
import {
    calculateAstLocDensityIndex,
    calculateBoundaryInteroperabilityFactor,
    calculateComponentAdoptionIndex,
    calculateDebounceProtectionIndex,
    calculateDesignTokenComplianceIndex,
    calculateFsmDeterminismScore,
    calculateI18nSymmetryIndex,
    calculateLayoutNestingDensityIndex,
    calculateObserverWeakRefHygiene,
    calculatePresentationDecouplingIndex,
    calculateProfileCompositeScore,
    calculateResponsiveScalabilityIndex,
    calculateShannonEntropy,
    calculateUnidirectionalFlowIntegrity,
} from '../../../src/core/scoring/modernization-formulas';
import { TrajectoryRecipeExtractor } from '../../../src/core/trajectory/recipe-extractor';
import {
    BUDGET_SOURCE_PATHS,
    COMPONENT_RECIPE_SPECS,
    CORE_FRONTEND_RECIPE_SPECS,
    EXPECTED_BOUNDARY_GUARD_TESTS,
    EXTENDED_GDM_RULES,
    EXTENDED_GDM_RULE_SET,
    GDM_VIOLATION_FIXTURES,
    JARGON_AUDIT_PATHS,
    ORIGINAL_GDM_RULES,
    PRESENTATION_RECIPE_SPECS,
    buildGdscriptContext,
    collectGdscriptFiles,
    type RecipeCaseSpec,
} from './frontend-architecture-fixtures';

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_REFACTOR_ROOT = path.resolve(HERE_DIR, '../../..');
const WORKSPACE_ROOT = path.resolve(AUTO_REFACTOR_ROOT, '..');
const RULE_REGISTRY_MAP = new Map(RULE_REGISTRY.map((ruleEntry) => [ruleEntry.id, ruleEntry]));

function verifyRecipeExtraction(extractor: TrajectoryRecipeExtractor, spec: RecipeCaseSpec): void {
    const synthesized = extractor.extractRecipeFromTrajectory({
        trajectoryId: spec.trajectoryId,
        filePath: spec.filePath,
        beforeContent: spec.beforeContent,
        afterContent: spec.afterContent,
    });
    expect(synthesized, `${spec.caseLabel}: Must synthesize ${spec.category} recipe`).toBeDefined();
    expect(synthesized!.category, `${spec.caseLabel}: Wrong category for ${spec.prefix}`).toBe(
        spec.category,
    );
    expect(
        synthesized!.recipeId.startsWith(spec.prefix),
        `${spec.caseLabel}: Recipe ID must start with ${spec.prefix}`,
    ).toBe(true);
}

describe('Frontend architecture & modernization governance (29 cases)', () => {
    it('preserves pure frontend health index invariants across zero and boundary inputs (CASE-01..06)', () => {
        expect(calculateDebounceProtectionIndex(10, 5, 10)).toBe(100);
        expect(calculateDebounceProtectionIndex(0, 0, 0)).toBe(100);
        expect(calculateDebounceProtectionIndex(0, 0, 10)).toBe(0);

        expect(calculateFsmDeterminismScore(0, 10, 5, 5)).toBe(100);
        expect(calculateFsmDeterminismScore(10, 1, 5, 5)).toBeLessThan(20);

        expect(calculateLayoutNestingDensityIndex([1, 2, 3, 4])).toBe(100);
        expect(calculateLayoutNestingDensityIndex([6, 7, 8], 4, 10.0, 1)).toBeLessThan(50);

        expect(calculateObserverWeakRefHygiene(10, 9, 0, 0)).toBe(100);
        expect(calculateObserverWeakRefHygiene(0, 10, 5, 5)).toBe(0);

        expect(calculateResponsiveScalabilityIndex(0, 20, 1.0, 1.0)).toBe(100);
        expect(calculateResponsiveScalabilityIndex(15, 15, 0.2, 0.2)).toBeLessThan(20);

        expect(calculateUnidirectionalFlowIntegrity(0, 0, 1000)).toBe(100);
        expect(calculateUnidirectionalFlowIntegrity(5, 3, 1000)).toBeLessThan(40);
    });

    it('verifies RULE_REGISTRY membership and modernity family routing for original GDM rules (CASE-07..08)', () => {
        for (const ruleId of ORIGINAL_GDM_RULES) {
            const found = RULE_REGISTRY_MAP.get(ruleId);
            expect(found, `Expected rule ${ruleId} in RULE_REGISTRY`).toBeDefined();
            expect(found!.family).toBe('GDM');
            expect(familyDimensionOf(ruleId)).toBe('modernity');
        }
    });

    it('synthesizes REC-DEB, REC-FSM, REC-WEAK, and REC-UNI recipes from diffs (CASE-09..12)', () => {
        const extractor = new TrajectoryRecipeExtractor();
        for (const spec of CORE_FRONTEND_RECIPE_SPECS) {
            const synthesized = extractor.extractRecipeFromTrajectory({
                trajectoryId: spec.trajectoryId,
                filePath: spec.filePath,
                beforeContent: spec.beforeContent,
                afterContent: spec.afterContent,
            });
            expect(
                synthesized,
                `${spec.caseLabel}: Must synthesize ${spec.category} recipe`,
            ).toBeDefined();
            expect(
                synthesized!.category,
                `${spec.caseLabel}: Wrong category for ${spec.prefix}`,
            ).toBe(spec.category);
            expect(
                synthesized!.recipeId.startsWith(spec.prefix),
                `${spec.caseLabel}: Recipe ID must start with ${spec.prefix}`,
            ).toBe(true);
        }
    });

    it('verifies WebGames boundary guard, <900 LOC budget, zero banned jargon, and unique rule IDs (CASE-13..16)', () => {
        const guardPath = path.join(
            WORKSPACE_ROOT,
            'WebGames',
            'tests',
            'guards',
            'test_frontend_boundary_guard.gd',
        );
        if (fs.existsSync(guardPath)) {
            const guardContent = fs.readFileSync(guardPath, 'utf8');
            for (const testName of EXPECTED_BOUNDARY_GUARD_TESTS) {
                expect(guardContent, `Missing guard test ${testName}`).toContain(testName);
            }
        }

        for (const relPath of BUDGET_SOURCE_PATHS) {
            const absPath = path.join(AUTO_REFACTOR_ROOT, relPath);
            if (fs.existsSync(absPath)) {
                const lineCount = fs.readFileSync(absPath, 'utf8').split('\n').length;
                expect(lineCount, `${path.basename(absPath)} exceeds 900 LOC`).toBeLessThan(900);
            }
        }

        const bannedJargonPattern = /\b(?:p0[1-9]|phase0[1-9]|temp_impl|wip_test)\b/i;
        for (const relPath of JARGON_AUDIT_PATHS) {
            const absPath = path.join(AUTO_REFACTOR_ROOT, relPath);
            if (fs.existsSync(absPath)) {
                const content = fs.readFileSync(absPath, 'utf8');
                expect(
                    bannedJargonPattern.test(content),
                    `Found banned construction jargon in ${path.basename(absPath)}`,
                ).toBe(false);
            }
        }

        const seenRuleIds = new Set<string>();
        for (const ruleEntry of RULE_REGISTRY) {
            expect(seenRuleIds.has(ruleEntry.id), `Duplicate rule ID: ${ruleEntry.id}`).toBe(false);
            seenRuleIds.add(ruleEntry.id);
        }
        expect(seenRuleIds.size).toBe(RULE_REGISTRY.length);
    });

    it('verifies CAI, DTC, ISI, and PDI mathematical invariants (CASE-17..20)', () => {
        expect(calculateComponentAdoptionIndex(10, 10, 0)).toBe(100);
        expect(calculateComponentAdoptionIndex(0, 10, 10)).toBe(0);
        expect(calculateComponentAdoptionIndex(5, 10, 5)).toBe(25);
        expect(calculateComponentAdoptionIndex(0, 0, 0)).toBe(100);

        expect(calculateDesignTokenComplianceIndex(20, 0, 0)).toBe(100);
        expect(calculateDesignTokenComplianceIndex(0, 10, 10)).toBe(0);
        expect(calculateDesignTokenComplianceIndex(10, 2, 4)).toBe(50);

        expect(calculateI18nSymmetryIndex(20, 0, 0)).toBe(100);
        expect(calculateI18nSymmetryIndex(0, 10, 0)).toBe(0);
        const expectedSymmetry = Math.round((10 / (10 + 2.5 * 2)) * 100 * 100) / 100;
        expect(calculateI18nSymmetryIndex(10, 2, 0)).toBe(expectedSymmetry);

        expect(calculatePresentationDecouplingIndex(0, 0, 5)).toBe(100);
        expect(calculatePresentationDecouplingIndex(2, 1, 1)).toBeLessThan(10);
    });

    it('synthesizes extended REC-BAR/TOK/EXT recipes, verifies 8 GDM rules, and triggers live GdscriptModernAnalyzer detections (CASE-21..23)', () => {
        const extractor = new TrajectoryRecipeExtractor();
        for (const spec of COMPONENT_RECIPE_SPECS) {
            verifyRecipeExtraction(extractor, spec);
        }

        for (const ruleId of EXTENDED_GDM_RULES) {
            const found = RULE_REGISTRY_MAP.get(ruleId);
            expect(found, `Rule ${ruleId} not registered in RULE_REGISTRY`).toBeDefined();
            expect(found!.family).toBe('GDM');
            expect(found!.defaultSeverity).toBe('warning');
        }

        const analyzer = new GdscriptModernAnalyzer();
        for (const fixture of GDM_VIOLATION_FIXTURES) {
            const issues = analyzer.finalize(
                buildGdscriptContext(fixture.filePath, fixture.sourceCode),
            );
            const matched = issues.find((issue) => issue.rule === fixture.ruleId);
            expect(
                matched,
                `Analyzer did not emit ${fixture.ruleId} on ${fixture.filePath}`,
            ).toBeDefined();
        }

        const longFileCode = Array.from(
            { length: 452 },
            (_, idx) => `var value_${idx} = ${idx}`,
        ).join('\n');
        const locIssues = analyzer.finalize(
            buildGdscriptContext('views/large_view.gd', longFileCode),
        );
        expect(
            locIssues.some((issue) => issue.rule === 'GDM-LOC-001'),
            'Analyzer must emit GDM-LOC-001 on LOC > 450',
        ).toBe(true);
    });

    it('audits real WebGames presentation views for zero violations across the 8 GDM rules (CASE-24)', () => {
        const viewsDir = path.join(WORKSPACE_ROOT, 'WebGames', 'frontend', 'views');
        if (!fs.existsSync(viewsDir)) {
            return;
        }

        const analyzer = new GdscriptModernAnalyzer();
        const viewFiles = collectGdscriptFiles(viewsDir);
        let totalViolations = 0;
        const violationDetails: string[] = [];

        for (const viewFile of viewFiles) {
            const sourceCode = fs.readFileSync(viewFile, 'utf8');
            const issues = analyzer.finalize(buildGdscriptContext(viewFile, sourceCode));
            const matchingHits = issues.filter((issue) => EXTENDED_GDM_RULE_SET.has(issue.rule));
            if (matchingHits.length > 0) {
                totalViolations += matchingHits.length;
                violationDetails.push(
                    `${path.basename(viewFile)}: ${matchingHits.map((hit) => hit.rule).join(', ')}`,
                );
            }
        }

        expect(
            totalViolations,
            `CASE-24 Failed: WebGames presentation views had ${totalViolations} violations:\n  ${violationDetails.join('\n  ')}`,
        ).toBe(0);
    });

    it('verifies BIF, composite profile scoring, Shannon entropy/anti-gaming, REC-VRT/I18N/NOD/BND recipes, and archetype weights (CASE-25..29)', () => {
        expect(calculateBoundaryInteroperabilityFactor(0, 10)).toBe(1.0);
        expect(calculateBoundaryInteroperabilityFactor(10, 10)).toBeLessThan(0.5);

        expect(calculateProfileCompositeScore(100, 100, 1.0, 1.0, 1.0)).toBe(100);
        expect(calculateProfileCompositeScore(80, 80, 1.0, 1.0, 0.5)).toBe(40);

        expect(calculateShannonEntropy('aaaaaaaa')).toBe(0);
        expect(calculateShannonEntropy('abcdefgh')).toBe(3.0);
        expect(calculateAstLocDensityIndex(500, 100)).toBe(5.0);

        const gamingSample = Array.from({ length: 10 }, (_, idx) => `var a${idx} = ${idx};`).join(
            '\n',
        );
        const gamingAudit = detectScoreGaming('src/sample.ts', gamingSample);
        expect(gamingAudit.hasGaming).toBe(true);
        expect(gamingAudit.gamingKinds).toContain('naming_entropy_anomaly');

        const extractor = new TrajectoryRecipeExtractor();
        for (const spec of PRESENTATION_RECIPE_SPECS) {
            verifyRecipeExtraction(extractor, spec);
        }

        const tuner = new ArchetypeWeightTuner();
        const frontendWeights = tuner.tuneWeights('frontend');
        expect(frontendWeights.techDebtRisk).toBeGreaterThan(frontendWeights.codeSecurity);
        expect(frontendWeights.standardization).toBeGreaterThan(
            frontendWeights.architectureConsistency,
        );

        const backendWeights = tuner.tuneWeights('backend');
        expect(backendWeights.performanceEfficiency).toBeGreaterThan(
            backendWeights.standardization,
        );
        expect(backendWeights.maintainability).toBeGreaterThan(backendWeights.commentQuality);

        const compositeWeights = tuner.tuneWeights('composite');
        expect(compositeWeights.architectureConsistency).toBeGreaterThan(0);
    });
});
