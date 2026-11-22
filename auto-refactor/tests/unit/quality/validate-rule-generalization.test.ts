/**
 * Module: Unit Tests — Rule Generalization Candidate Lifecycle & Wrappers
 * File Path: tests/unit/quality/validate-rule-generalization.test.ts
 * Architecture Role: Verifies candidate state machine & 4-tier scrutiny promotion, pattern
 *   normalizer utilities across TS/Python/Rust/Go, and multi-language HYG-WRAP-001/002 rules.
 * Dependencies & Triggers: Imports evolution rule helpers and fixtures from
 *   validate-rule-generalization-fixtures.ts; executed under vitest.
 * Responsibilities:
 *   1. Assert candidate registration, Tier 0 project-specific rejection, and HYG-WRAP-001 promotion.
 *   2. Assert parameter normalization, forwarding detection, and pseudo-catch predicates.
 *   3. Assert HYG-WRAP-001 across TS/Py/Rust/Go and HYG-WRAP-002 across TS/Py/GD.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic unit tests.
 */

import { describe, expect, it } from 'vitest';
import {
    HYG_WRAP_REDUNDANT_RULE_ID,
    HYG_WRAP_RULE_ID,
    RuleGeneralizationPipeline,
    WRAPPER_FIXTURES,
    auditVacuousWrappers,
    defaultGeneralizationPipeline,
    isPseudoCatchStatement,
    isTransparentForwarding,
    normalizeParameterNames,
} from '../../../src/core/rules/evolution';
import {
    GD_ZERO_ARG_DELEGATION_BAD,
    GO_WRAP_BAD,
    GO_WRAP_GOOD,
    PY_WRAP_BAD,
    PY_WRAP_GOOD,
    PY_ZERO_ARG_DELEGATION_BAD,
    RS_WRAP_BAD,
    RS_WRAP_GOOD,
    TS_WRAP_BAD,
    TS_WRAP_DEPRECATED,
    TS_WRAP_GOOD,
    TS_ZERO_ARG_DELEGATION_BAD,
    TS_ZERO_ARG_DELEGATION_GOOD,
    buildEvolutionCtx,
} from './validate-rule-generalization-fixtures';

describe('Rule Generalization Candidates, Normalizers & Wrappers', () => {
    it('evaluates candidate state machine, Tier 0 rejection, and Layer 1 universal promotion', () => {
        const candidates = defaultGeneralizationPipeline.listCandidates();
        expect(candidates.length).toBeGreaterThanOrEqual(3);

        const wrapCand = defaultGeneralizationPipeline.getCandidate('cand-hyg-wrap');
        expect(wrapCand?.canonicalRuleId).toBe('HYG-WRAP-001');
        expect(wrapCand?.level).toBe('universal');

        const excCand = defaultGeneralizationPipeline.getCandidate('cand-gov-exc');
        expect(excCand?.canonicalRuleId).toBe('GOV-EXC-003');
        expect(excCand?.level).toBe('language_family');

        const dispCand = defaultGeneralizationPipeline.getCandidate('cand-arch-disp');
        expect(dispCand?.canonicalRuleId).toBe('ARCH-DISP-001');
        expect(dispCand?.level).toBe('universal');

        const customPipeline = new RuleGeneralizationPipeline();
        customPipeline.registerCandidate({
            id: 'cand-project-custom-probe',
            canonicalRuleId: 'CUSTOM-PROBE-001',
            title: 'Project Specific Custom Probe',
            family: 'HYG',
            targetAnalyzer: 'hygiene',
            level: 'project_specific',
            status: 'draft',
            origin: 'Test',
            badPattern: 'Specific bad pattern',
            goodPattern: 'Specific good pattern',
            fixtures: [],
        });

        const scrutiny = customPipeline.evaluateScrutiny('cand-project-custom-probe');
        expect(scrutiny.passed).toBe(false);
        expect(scrutiny.eligibleForPromotion).toBe(false);

        const promotion = defaultGeneralizationPipeline.promoteCandidate('cand-hyg-wrap');
        expect(promotion.canonicalRuleId).toBe('HYG-WRAP-001');
        expect(promotion.ruleLayer).toBe('layer1_universal');
        expect(promotion.verifiedLanguages).toEqual(
            expect.arrayContaining(['typescript', 'python', 'rust', 'go']),
        );
        expect(WRAPPER_FIXTURES.some((f) => f.language === 'go')).toBe(true);
    });

    it('normalizes multi-language parameters and classifies forwarding/pseudo-catch tokens', () => {
        expect(normalizeParameterNames('a: string, b: number, c = 10')).toEqual(['a', 'b', 'c']);
        expect(normalizeParameterNames('self, user_id, mode: str = "default"')).toEqual([
            'user_id',
            'mode',
        ]);
        expect(normalizeParameterNames('&mut self, id: u64, code: usize')).toEqual(['id', 'code']);
        expect(normalizeParameterNames('id string, count int')).toEqual(['id', 'count']);

        expect(isTransparentForwarding(['a', 'b'], 'a, b')).toBe(true);
        expect(isTransparentForwarding(['a', 'b'], 'b, a')).toBe(false);
        expect(isTransparentForwarding(['a'], 'a + 1')).toBe(false);

        expect(isPseudoCatchStatement('void 0;')).toBe(true);
        expect(isPseudoCatchStatement('pass')).toBe(true);
        expect(isPseudoCatchStatement('const _ = err;')).toBe(true);
        expect(isPseudoCatchStatement('logger.error(err);')).toBe(false);
        expect(isPseudoCatchStatement('throw err;')).toBe(false);
    });

    it('detects HYG-WRAP-001 across TS/Python/Rust/Go and HYG-WRAP-002 across TS/Python/GDScript', () => {
        const tsBadIssues = auditVacuousWrappers(
            TS_WRAP_BAD,
            'src/service.ts',
            buildEvolutionCtx(TS_WRAP_BAD, 'src/service.ts'),
        );
        expect(tsBadIssues).toHaveLength(1);
        expect(tsBadIssues[0].rule).toBe(HYG_WRAP_RULE_ID);
        expect(
            auditVacuousWrappers(
                TS_WRAP_GOOD,
                'src/service.ts',
                buildEvolutionCtx(TS_WRAP_GOOD, 'src/service.ts'),
            ),
        ).toHaveLength(0);

        const tsDeprecatedIssues = auditVacuousWrappers(
            TS_WRAP_DEPRECATED,
            'src/service.ts',
            buildEvolutionCtx(TS_WRAP_DEPRECATED, 'src/service.ts'),
        );
        expect(tsDeprecatedIssues).toHaveLength(1);
        expect(tsDeprecatedIssues[0].rule).toBe(HYG_WRAP_RULE_ID);

        expect(
            auditVacuousWrappers(
                PY_WRAP_BAD,
                'app/client.py',
                buildEvolutionCtx(PY_WRAP_BAD, 'app/client.py'),
            ),
        ).toHaveLength(1);
        expect(
            auditVacuousWrappers(
                PY_WRAP_GOOD,
                'app/client.py',
                buildEvolutionCtx(PY_WRAP_GOOD, 'app/client.py'),
            ),
        ).toHaveLength(0);
        expect(
            auditVacuousWrappers(
                RS_WRAP_BAD,
                'src/lib.rs',
                buildEvolutionCtx(RS_WRAP_BAD, 'src/lib.rs'),
            ),
        ).toHaveLength(1);
        expect(
            auditVacuousWrappers(
                RS_WRAP_GOOD,
                'src/lib.rs',
                buildEvolutionCtx(RS_WRAP_GOOD, 'src/lib.rs'),
            ),
        ).toHaveLength(0);

        const goBadIssues = auditVacuousWrappers(
            GO_WRAP_BAD,
            'pkg/query.go',
            buildEvolutionCtx(GO_WRAP_BAD, 'pkg/query.go'),
        );
        expect(goBadIssues).toHaveLength(1);
        expect(goBadIssues[0].rule).toBe(HYG_WRAP_RULE_ID);
        expect(
            auditVacuousWrappers(
                GO_WRAP_GOOD,
                'pkg/query.go',
                buildEvolutionCtx(GO_WRAP_GOOD, 'pkg/query.go'),
            ),
        ).toHaveLength(0);

        const tsRedundant = auditVacuousWrappers(
            TS_ZERO_ARG_DELEGATION_BAD,
            'src/service.ts',
            buildEvolutionCtx(TS_ZERO_ARG_DELEGATION_BAD, 'src/service.ts'),
        );
        expect(tsRedundant).toHaveLength(2);
        expect(tsRedundant[0].rule).toBe(HYG_WRAP_REDUNDANT_RULE_ID);
        expect(tsRedundant[0].severity).toBe('info');
        expect(tsRedundant[1].rule).toBe(HYG_WRAP_REDUNDANT_RULE_ID);
        expect(
            auditVacuousWrappers(
                TS_ZERO_ARG_DELEGATION_GOOD,
                'src/service.ts',
                buildEvolutionCtx(TS_ZERO_ARG_DELEGATION_GOOD, 'src/service.ts'),
            ),
        ).toHaveLength(0);

        const pyRedundant = auditVacuousWrappers(
            PY_ZERO_ARG_DELEGATION_BAD,
            'app/service.py',
            buildEvolutionCtx(PY_ZERO_ARG_DELEGATION_BAD, 'app/service.py'),
        );
        expect(pyRedundant).toHaveLength(1);
        expect(pyRedundant[0].rule).toBe(HYG_WRAP_REDUNDANT_RULE_ID);
        expect(pyRedundant[0].severity).toBe('info');

        const gdRedundant = auditVacuousWrappers(
            GD_ZERO_ARG_DELEGATION_BAD,
            'scripts/service.gd',
            buildEvolutionCtx(GD_ZERO_ARG_DELEGATION_BAD, 'scripts/service.gd'),
        );
        expect(gdRedundant).toHaveLength(1);
        expect(gdRedundant[0].rule).toBe(HYG_WRAP_REDUNDANT_RULE_ID);
        expect(gdRedundant[0].severity).toBe('info');
    });
});
