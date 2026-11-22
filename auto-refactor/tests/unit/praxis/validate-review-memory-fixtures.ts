/**
 * Module: Test Fixtures — Review Memory & Quality System Helpers
 * File Path: tests/unit/praxis/validate-review-memory-fixtures.ts
 * Architecture Role: Shared deterministic fixture builders and typed record helpers for
 *   review memory, domain reuse, trajectory modeling, and quality scoring assertions.
 * Dependencies & Triggers: Consumes core memory/scoring/trajectory types; imported exclusively
 *   by tests/unit/praxis/validate-review-memory.test.ts.
 * Responsibilities: Provide deterministic timestamps, sample code strings, mock issues,
 *   and strictly typed ReviewMemoryRecord constructors.
 * Exit Semantics & Design Rationale: Pure test helper module with zero side effects.
 */

import type { QualityScorer } from '../../../src/core/scoring/qualityScorer';
import type { CodeDomainFingerprint, ReviewMemoryRecord } from '../../../src/core/memory/types';
import type { Issue } from '../../../src/core/types';

export const FIXED_AUDIT_TIMESTAMP_MS = 1_700_000_000_000;

export const SAMPLE_TAX_AND_ORDER_CODE = `
/**
 * Calculate income tax for a single filer using a three-bracket progressive schedule.
 * Income at or below the tax-free threshold yields zero, including negative amounts.
 *
 * @param income - Taxable income in the bracket's currency units.
 * @returns The tax owed for the supplied income.
 */
export function calculateTax(income: number): number {
  if (income <= 10000) return 0;
  if (income <= 50000) return (income - 10000) * 0.1;
  return 4000 + (income - 50000) * 0.2;
}

/**
 * Domain service that validates order identifiers before an order is accepted.
 * The class itself holds no state; every call is independent of previous calls.
 */
export class OrderService {
  processOrder(id: string): boolean {
    return Boolean(id);
  }
}
`;

export function buildMinimalMemoryRecord(params: {
    filePath: string;
    fileHash: string;
    astDigest: string;
    scorer: QualityScorer;
    codeDomains?: CodeDomainFingerprint[];
    exports?: string[];
    revisionId?: string;
    layer?: string;
    agentUid?: string;
}): ReviewMemoryRecord {
    return {
        filePath: params.filePath,
        fileHash: params.fileHash,
        astDigest: params.astDigest,
        codeDomains: params.codeDomains ?? [],
        ruleHits: [],
        qualityScores: params.scorer.evaluateFile(params.filePath, []),
        lastAudited: FIXED_AUDIT_TIMESTAMP_MS,
        revisionId: params.revisionId ?? 'rev-1',
        agentUid: params.agentUid,
        contextWindows: {
            imports: [],
            exports: params.exports ?? [],
            layer: params.layer,
        },
        fixResults: [],
    };
}

export function buildMockScoringIssues(): Issue[] {
    return [
        {
            id: 'architecture:layer-violation:src/domain/user.ts:10',
            analyzer: 'architecture',
            rule: 'layer-violation',
            severity: 'error',
            message: 'Domain layer imports infrastructure',
            location: {
                file: 'src/domain/user.ts',
                start: { line: 10, column: 1 },
                end: { line: 10, column: 20 },
            },
            detail: {},
        },
        {
            id: 'complexity:cyclomatic-complexity:src/domain/user.ts:25',
            analyzer: 'complexity',
            rule: 'high-complexity',
            severity: 'warning',
            message: 'Cyclomatic complexity is 18',
            location: {
                file: 'src/domain/user.ts',
                start: { line: 25, column: 1 },
                end: { line: 40, column: 1 },
            },
            detail: { complexity: 18 },
        },
        {
            id: 'secrets:secret-detected:src/domain/user.ts:50',
            analyzer: 'secrets',
            rule: 'secret-detected',
            severity: 'error',
            message: 'Hardcoded API Key',
            location: {
                file: 'src/domain/user.ts',
                start: { line: 50, column: 1 },
                end: { line: 50, column: 30 },
            },
            detail: {},
        },
    ];
}

export function buildTrajectoryBadIssues(): Issue[] {
    return [
        {
            id: 'secrets:secret-detected:src/service.ts:5',
            analyzer: 'secrets',
            rule: 'secret-detected',
            severity: 'error',
            message: 'Token found',
            location: {
                file: 'src/service.ts',
                start: { line: 5, column: 1 },
                end: { line: 5, column: 20 },
            },
            detail: {},
        },
        {
            id: 'comments:banned-jargon:src/service.ts:12',
            analyzer: 'comments',
            rule: 'banned-jargon',
            severity: 'warning',
            message: 'Temporary blacklisted keyword used',
            location: {
                file: 'src/service.ts',
                start: { line: 12, column: 1 },
                end: { line: 12, column: 20 },
            },
            detail: {},
        },
    ];
}

export const LINE_SHIFT_CODE_V1 = `
/**
 * Add two numeric operands and return their arithmetic sum.
 *
 * @param a - Left operand of the addition.
 * @param b - Right operand of the addition.
 * @returns The sum a + b.
 */
export function add(a: number, b: number): number {
  return a + b;
}
`;

export const LINE_SHIFT_CODE_V2 = `
// Added header comments
// and extra whitespace

/**
 * Add two numeric operands and return their arithmetic sum.
 *
 * @param a - Left operand of the addition.
 * @param b - Right operand of the addition.
 * @returns The sum a + b.
 */
export function add(a: number, b: number): number {
  return a + b;
}
`;

export const SELECTIVE_REAUDIT_CODE_V1 = `
export function untouched(x: number): number {
  return x * 2;
}

export function modified(y: number): number {
  return y + 1;
}
`;

export const SELECTIVE_REAUDIT_CODE_V2 = `
export function untouched(x: number): number {
  return x * 2;
}

export function modified(y: number): number {
  if (y > 10) return y * 10;
  return y - 1;
}
`;

export function buildOrderConstraintMemory(scorer: QualityScorer): ReviewMemoryRecord {
    return buildMinimalMemoryRecord({
        filePath: 'src/domain/order.ts',
        fileHash: 'order-hash',
        astDigest: 'order-ast',
        scorer,
        exports: ['calculateDiscount'],
        layer: 'domain',
        codeDomains: [
            {
                domainId: 'function:calculateDiscount:15',
                kind: 'function',
                name: 'calculateDiscount',
                span: { startLine: 15, endLine: 35, startCol: 1, endCol: 1 },
                semanticHash: 'hash-fn',
                cyclomaticComplexity: 6,
                ruleViolations: [
                    {
                        rule: 'allocation-in-loop',
                        analyzer: 'performance',
                        severity: 'warning',
                        line: 22,
                        message: 'Avoid allocation inside loop',
                    },
                ],
            },
        ],
    });
}
