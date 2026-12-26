/**
 * Module: Test Fixtures — Preflight Audit Index & Sparse Review Helpers
 * File Path: tests/unit/scanner/validate-preflight-audit-index-fixtures.ts
 * Architecture Role: Shared deterministic fixture builders for preflight audit bus events,
 *   dimension score matrices, and safe embedded test text construction.
 * Dependencies & Triggers: Consumes core/preflight and scoringTypes contracts; imported
 *   exclusively by tests/unit/scanner/validate-preflight-audit-index.test.ts.
 * Responsibilities: Keep preflight unit tests compact by centralizing repeating scoring and
 *   AuditBus event payload factories.
 * Exit Semantics & Design Rationale: Pure stateless factories with zero I/O.
 */

import type { AuditFindingEvent } from '../../../src/core/preflight';
import type { QualityDimension } from '../../../src/core/scoring/scoringTypes';

export const SAMPLE_WORK_CALL = 'it';
export const SAMPLE_ASSERT_CALL = 'assert';

export function buildUniformDimensionScores(value: number): Record<QualityDimension, number> {
    return {
        architectureConsistency: value,
        semanticPurity: value,
        codeSecurity: value,
        performanceEfficiency: value,
        standardization: value,
        modernity: value,
        maintainability: value,
        commentQuality: value,
        duplication: value,
        techDebtRisk: value,
    };
}

export function buildLocalSliceScores(): Record<QualityDimension, number> {
    return {
        codeSecurity: 70,
        performanceEfficiency: 75,
        architectureConsistency: 72,
        semanticPurity: 70,
        maintainability: 74,
        modernity: 70,
        standardization: 75,
        commentQuality: 70,
        duplication: 70,
        techDebtRisk: 70,
    };
}

export function buildAuditBusSampleEvents(): AuditFindingEvent[] {
    return [
        {
            issue: {
                id: 'syntax:SYNTAX-ERR:src/core/math.ts:10',
                analyzer: 'syntax',
                rule: 'SYNTAX-ERR',
                message: 'Syntax error: unexpected token',
                severity: 'error',
                location: {
                    file: 'src/core/math.ts',
                    start: { line: 10, column: 5 },
                    end: { line: 10, column: 12 },
                },
                detail: {},
            },
            analyzerId: 'syntax-pass-1',
            confidence: 0.95,
        },
        {
            issue: {
                id: 'syntax:SYNTAX-ERR:src/core/math.ts:10',
                analyzer: 'syntax',
                rule: 'SYNTAX-ERR',
                message: 'Duplicate syntax error from parallel worker',
                severity: 'error',
                location: {
                    file: 'src/core/math.ts',
                    start: { line: 10, column: 5 },
                    end: { line: 10, column: 12 },
                },
                detail: {},
            },
            analyzerId: 'syntax-pass-2',
            confidence: 0.95,
        },
        {
            issue: {
                id: 'complexity:NESTING-DEEP:src/core/math.ts:25',
                analyzer: 'complexity',
                rule: 'NESTING-DEEP',
                message: 'Deeply nested block',
                severity: 'warning',
                location: {
                    file: 'src/core/math.ts',
                    start: { line: 25, column: 1 },
                    end: { line: 30, column: 1 },
                },
                detail: {},
            },
            analyzerId: 'complexity-pass',
            confidence: 0.85,
        },
    ];
}
