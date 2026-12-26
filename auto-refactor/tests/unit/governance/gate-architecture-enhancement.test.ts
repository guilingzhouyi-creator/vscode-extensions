/**
 * Module: Unit Tests — Gate Architecture Enhancement & Quantification Model
 * File Path: tests/unit/governance/gate-architecture-enhancement.test.ts
 * Architecture Role: Verifies gate-infrastructure preflight indexing, sparse activation,
 *     extended gate rules (`GUARD-MSG-002`, `GUARD-AST-001`, `GUARD-FAC-001`, `GUARD-PROC-001`),
 *     ten-dimensional deductions, Bayesian scope normalization, 32-analyzer registry closure,
 *     and composite anti-gaming gate resolution.
 * Dependencies & Triggers: Vitest unit suite; consumes `src/core/{analyzer-registry,governance,
 *     intelligence,praxis,preflight,scoring}` and `./gate-enhancement-fixtures`.
 * Responsibilities:
 *     1. Verify `FileRoleInference`, `AuditIndex`, `SparseActivator`, and `SlicePartitioner`;
 *     2. Verify `GUARD-MSG-002`, `GUARD-AST-001`, `GUARD-FAC-001`, and `GUARD-PROC-001`;
 *     3. Verify deduction rows, `familyDimensionOf`, compounding, and `classifyDebtTier`;
 *     4. Verify Bayesian scope completeness, confidence clamping `[0.60, 1.00]`, and `CHANGESET`;
 *     5. Verify 32/32 `BUILTIN_FACTORIES` wiring into `DIMENSION_ANALYZERS`;
 *     6. Verify `evaluateCompositeGate` anti-gaming rejection and clean pass.
 * Exit Semantics & Design Rationale: Pure deterministic assertions with `os.tmpdir()` sandboxes
 *     cleaned via path-jailed `afterAll` removal.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { BUILTIN_FACTORIES } from '../../../src/core/analyzer-registry';
import { auditGateArchitecture } from '../../../src/core/governance/gate-governance';
import {
    inferFileRole,
    isGateInfrastructure,
} from '../../../src/core/intelligence/file-role-inference';
import { evaluateCompositeGate } from '../../../src/core/praxis/composite-quality-gate';
import {
    resolveFileAuditType,
    resolveLanguageFromPath,
} from '../../../src/core/preflight/audit-index';
import type { AuditScopeDecision } from '../../../src/core/preflight/scope-decision';
import {
    calculateCompositeConfidence,
    calculateScopeCompleteness,
    normalizeScopeQuality,
} from '../../../src/core/preflight/scope-normalizer';
import { ANALYZER_SLICE_DOMAIN } from '../../../src/core/preflight/slice-partitioner';
import { activateSparseAnalyzers } from '../../../src/core/preflight/sparse-activator';
import {
    calculateCompoundedDeduction,
    classifyDebtTier,
    familyDimensionOf,
} from '../../../src/core/scoring/dimension-deductions';
import { DIMENSION_RULES } from '../../../src/core/scoring/dimension-rule-table';
import { DIMENSION_ANALYZERS } from '../../../src/core/scoring/scoringTypes';
import {
    applyHardenedGateWorkspace,
    buildAuditIndexEntry,
    createUnhardenedGateWorkspace,
    makeClassificationIssue,
    makeElocCounters,
    makeTrajectoryMetrics,
    makeUniformDimensionScores,
} from './gate-enhancement-fixtures';

const createdDirs: string[] = [];

afterAll(() => {
    const scratchRoot = path.resolve(os.tmpdir());
    for (const dir of createdDirs) {
        const resolved = path.resolve(dir);
        if (resolved.startsWith(scratchRoot)) {
            fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    }
});

describe('Gate architecture enhancement & quantification model', () => {
    it('integrates gate infrastructure into preflight index, sparse activator, and slice partitioner', () => {
        const gateFiles = [
            '.githooks/pre-commit',
            'scripts/sh/pre-commit-gate.sh',
            'scripts/ps1/commit-msg-gate.ps1',
            'scripts/pre-push-gate.sh',
        ];
        for (const filePath of gateFiles) {
            expect(isGateInfrastructure(filePath)).toBe(true);
            expect(inferFileRole(filePath).role).toBe('gate_infrastructure');
        }

        expect(resolveFileAuditType('scripts/sh/pre-commit-gate.sh', 'gate_infrastructure')).toBe(
            'gate',
        );
        expect(resolveLanguageFromPath('service.go')).toBe('go');
        expect(resolveLanguageFromPath('pre-commit-gate.sh')).toBe('shell');
        expect(resolveLanguageFromPath('commit-msg-gate.ps1')).toBe('shell');

        const gateIndexEntry = buildAuditIndexEntry({
            filePath: 'scripts/sh/pre-commit-gate.sh',
            type: 'gate',
            role: 'gate_infrastructure',
            lang: 'shell',
            physicalLines: 120,
            nonBlankLines: 100,
            estimatedEloc: 80,
            fanIn: 1,
            fanOut: 0,
            inherentRisk: 0.9,
        });
        const businessEntry = buildAuditIndexEntry({
            filePath: 'src/services/billing.ts',
            type: 'source',
            role: 'business_module',
            lang: 'typescript',
            physicalLines: 200,
            nonBlankLines: 180,
            estimatedEloc: 150,
            fanIn: 2,
            fanOut: 1,
            inherentRisk: 0.3,
        });

        const scopeDecision: AuditScopeDecision = {
            mode: 'CHANGESET',
            reason: 'test-changeset',
            targetFiles: [],
            totalProjectFilesCount: 2,
            selectedFilesCount: 1,
            coverageRatio: 0.5,
            isFallbackFromRisk: false,
        };
        const gateResult = activateSparseAnalyzers({
            availableAnalyzers: ['gate-architecture'],
            fileEntries: [gateIndexEntry],
            scopeDecision,
            changedFiles: new Set(['scripts/sh/pre-commit-gate.sh']),
        });
        expect(gateResult.activatedAnalyzers).toContain('gate-architecture');

        const businessResult = activateSparseAnalyzers({
            availableAnalyzers: ['gate-architecture'],
            fileEntries: [businessEntry],
            scopeDecision,
            changedFiles: new Set(['src/services/billing.ts']),
        });
        expect(businessResult.activatedAnalyzers).not.toContain('gate-architecture');

        expect(ANALYZER_SLICE_DOMAIN['gate-architecture']).toBe('architecture_coupling');
        expect(ANALYZER_SLICE_DOMAIN['go-modern']).toBe('modernity_governance');
        expect(ANALYZER_SLICE_DOMAIN['performance']).toBe('ast_complexity');
    });

    it('enforces GUARD-MSG-002, GUARD-AST-001, GUARD-FAC-001, and GUARD-PROC-001 rules', () => {
        const dir = createUnhardenedGateWorkspace(createdDirs);
        const unhardenedRules = auditGateArchitecture(dir).issues.map((issue) => issue.rule);
        expect(unhardenedRules).toContain('GUARD-MSG-002');
        expect(unhardenedRules).toContain('GUARD-AST-001');
        expect(unhardenedRules).toContain('GUARD-FAC-001');

        fs.writeFileSync(
            path.join(dir, 'scripts', 'ps1', 'interactive-gate.ps1'),
            '$ErrorActionPreference = \'Stop\'\nRead-Host "Enter confirmation"\n',
        );
        const procResult = auditGateArchitecture(dir);
        expect(procResult.issues.some((issue) => issue.rule === 'GUARD-PROC-001')).toBe(true);

        applyHardenedGateWorkspace(dir);
        const remainingNewIssues = auditGateArchitecture(dir).issues.filter((issue) =>
            ['GUARD-MSG-002', 'GUARD-AST-001', 'GUARD-FAC-001', 'GUARD-PROC-001'].includes(
                issue.rule,
            ),
        );
        expect(remainingNewIssues).toHaveLength(0);
    });

    it('wires ten-dimensional deductions, family routing, compounding, and debt tiers', () => {
        const gateRows = DIMENSION_RULES.filter((row) => row.analyzer === 'gate-architecture');
        expect(gateRows.length).toBeGreaterThanOrEqual(3);
        expect(gateRows.some((row) => row.dimension === 'architectureConsistency')).toBe(true);
        expect(gateRows.some((row) => row.dimension === 'maintainability')).toBe(true);
        expect(gateRows.some((row) => row.dimension === 'standardization')).toBe(true);
        expect(
            DIMENSION_RULES.filter((row) => row.analyzer === 'shell-lint').length,
        ).toBeGreaterThanOrEqual(2);
        expect(
            DIMENSION_RULES.filter((row) => row.analyzer === 'simplify').length,
        ).toBeGreaterThanOrEqual(3);
        expect(
            DIMENSION_RULES.filter((row) => row.analyzer === 'go-modern').length,
        ).toBeGreaterThanOrEqual(1);

        expect(familyDimensionOf('GUARD-SYS-001')).toBe('architectureConsistency');
        expect(familyDimensionOf('GUARD-ERR-001')).toBe('maintainability');
        expect(familyDimensionOf('GUARD-MSG-002')).toBe('standardization');
        expect(familyDimensionOf('SH-ERR-001')).toBe('maintainability');
        expect(familyDimensionOf('SH-001')).toBe('standardization');
        expect(familyDimensionOf('SIM-BOOL-001')).toBe('maintainability');
        expect(familyDimensionOf('GOM-CTX-001')).toBe('modernity');

        const basePoints = 15;
        const deductionInitial = calculateCompoundedDeduction(basePoints, 0, 0.5);
        const deductionRepeated = calculateCompoundedDeduction(basePoints, 1, 0.5);
        const deductionCompound = calculateCompoundedDeduction(basePoints, 5, 0.5);
        expect(deductionInitial).toBe(15);
        expect(deductionRepeated).toBeGreaterThan(deductionInitial);
        expect(deductionCompound).toBeGreaterThan(deductionRepeated);

        expect(
            classifyDebtTier(
                makeClassificationIssue('GUARD-SYS-001', 'gate-architecture', 'error', 'crit'),
            ),
        ).toBe(1);
        expect(
            classifyDebtTier(
                makeClassificationIssue('CPX-NEST-001', 'complexity', 'warning', 'evo'),
            ),
        ).toBe(2);
        expect(
            classifyDebtTier(makeClassificationIssue('HYG-NAM-001', 'hygiene', 'info', 'smell')),
        ).toBe(3);
    });

    it('normalizes Bayesian scope completeness, confidence bounds, and changeset belief update', () => {
        expect(calculateScopeCompleteness(1000, 1000, 1000)).toBe(1.0);
        const partialCompleteness = calculateScopeCompleteness(50, 100, 10000);
        expect(partialCompleteness).toBeGreaterThanOrEqual(0.1);
        expect(partialCompleteness).toBeLessThanOrEqual(1.0);

        expect(calculateCompositeConfidence(0.01, 0.01, 0.01)).toBe(0.6);
        expect(calculateCompositeConfidence(1.0, 1.0, 1.0)).toBe(1.0);

        const priorMean = 90.0;
        const assessment = normalizeScopeQuality({
            mode: 'CHANGESET',
            priorProjectMean: priorMean,
            priorProjectConfidence: 0.85,
            sliceBeforeScores: makeUniformDimensionScores(85),
            sliceAfterScores: makeUniformDimensionScores(95),
            elocAudited: 40,
            elocBlastRadius: 80,
            elocTotalProject: 10000,
            elocSemantic: 35,
            averageEvidenceConfidence: 0.95,
        });

        expect(assessment.mode).toBe('CHANGESET');
        expect(assessment.changesetDelta).toBeDefined();
        expect(assessment.changesetDelta?.deltaQ).toBe(10);
        expect(assessment.projectBaseline.mean).toBeGreaterThanOrEqual(priorMean);
        const [ciLower, ciUpper] = assessment.projectBaseline.confidenceInterval95;
        expect(ciLower).toBeLessThanOrEqual(assessment.projectBaseline.mean);
        expect(ciUpper).toBeGreaterThanOrEqual(assessment.projectBaseline.mean);
        expect(assessment.projectBaseline.confidence).toBeGreaterThanOrEqual(0.6);
    });

    it('verifies 32/32 BUILTIN_FACTORIES completeness and DIMENSION_ANALYZERS wiring', () => {
        const factoryKeys = Object.keys(BUILTIN_FACTORIES);
        expect(factoryKeys).toHaveLength(32);

        const allDeclaredAnalyzers = new Set<string>();
        for (const analyzers of Object.values(DIMENSION_ANALYZERS)) {
            for (const analyzerName of analyzers) allDeclaredAnalyzers.add(analyzerName);
        }

        for (const name of factoryKeys) {
            const factory = BUILTIN_FACTORIES[name];
            expect(typeof factory).toBe('function');
            const instance = factory();
            expect(instance.name).toBe(name);
            expect(
                typeof instance.analyze === 'function' || typeof instance.finalize === 'function',
            ).toBe(true);
            expect(allDeclaredAnalyzers.has(name)).toBe(true);
        }
    });

    it('evaluates composite quality gate anti-gaming rejection and legitimate pass', () => {
        const gamedResult = evaluateCompositeGate({
            stage: 'pre-push',
            staticPass: true,
            dynamicPass: true,
            counters: makeElocCounters(200, 10, 200),
            metrics: makeTrajectoryMetrics({
                qed: 0.05,
                deltaQSemantic: 0.5,
                reviewYield: 0.8,
                gamingPenalty: 0.45,
                beforeScore: 88,
                afterScore: 88.5,
            }),
        });
        expect(gamedResult.passed).toBe(false);
        expect(gamedResult.verdictCode).toBe('BLOCK_GAMING_DETECTED');

        const validResult = evaluateCompositeGate({
            stage: 'pre-commit',
            staticPass: true,
            dynamicPass: true,
            counters: makeElocCounters(100, 80, 100),
            metrics: makeTrajectoryMetrics({
                qed: 0.12,
                deltaQSemantic: 2.0,
                reviewYield: 0.9,
                gamingPenalty: 0.0,
                beforeScore: 88,
                afterScore: 90,
            }),
        });
        expect(validResult.passed).toBe(true);
        expect(validResult.verdictCode).toBe('PASS');
    });
});
