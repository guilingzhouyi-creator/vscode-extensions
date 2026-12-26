/**
 * Module: Unit Tests — Closed-Loop Governance & High-Load Stress Fixtures
 * File Path: tests/unit/trajectory/validate-e2e-stress-fixtures.ts
 * Architecture Role: Supplies strongly typed score fixtures, polyglot code snippets, call-graph
 *   factories, and cyclic revision histories for `validate-e2e-stress.test.ts`.
 * Dependencies & Triggers: Imported by `tests/unit/trajectory/validate-e2e-stress.test.ts`.
 * Responsibilities: Centralize deterministic synthetic inputs so the main E2E stress test file
 *   stays concise and within ELOC/LOC/function-length budgets.
 * Exit Semantics & Design Rationale: Pure immutable data builders with zero I/O.
 */

import {
    DEFAULT_QUALITY_WEIGHTS,
    type AgentPatchSlice,
    type FileRevision,
    type Issue,
    type QualityDimension,
    type QualityScoreBreakdown,
} from '../../../src/api';
import { CallGraph } from '../../../src/core/intelligence/callGraph';
import { SymbolIndex } from '../../../src/core/intelligence/symbol-index';

export const PRICING_FILE_PATH = 'src/pricing.ts';

export const ARCH_FATAL_ISSUES: Issue[] = [
    {
        id: 'iss-1',
        analyzer: 'architecture',
        rule: 'ARCH-001',
        severity: 'error',
        message: 'Controller directly accesses raw DB entity bypassing Domain Service',
        location: {
            file: 'src/api/ctrl.ts',
            start: { line: 1, column: 1 },
            end: { line: 1, column: 40 },
        },
        detail: {},
    },
];

export const BASE_TEN_DIMENSION_INDICES: Record<QualityDimension, number> = {
    architectureConsistency: 60,
    maintainability: 82,
    performanceEfficiency: 78,
    codeSecurity: 95,
    semanticPurity: 88,
    techDebtRisk: 65,
    standardization: 90,
    commentQuality: 85,
    duplication: 92,
    modernity: 84,
};

export const ORDER_PROCESSOR_TS = [
    '/**',
    ' * Order processor domain service.',
    ' */',
    'export class OrderProcessor {',
    '    /**',
    '     * Process an order transaction.',
    '     * @param amount - Order total.',
    '     * @returns Processing status.',
    '     */',
    '    public processOrder(amount: number): boolean {',
    '        if (amount <= 0) return false;',
    '        return amount + amount * 0.08 > 0;',
    '    }',
    '}',
].join('\n');

export const DATA_PIPELINE_PY = [
    'class DataPipeline:',
    '    def process_records(self, records):',
    '        return sum(entry["amount"] for entry in records if entry.get("ok"))',
].join('\n');

export const BASE_PRICE_FN = [
    '/**',
    ' * Compute total price.',
    ' * @param price - Base item price.',
    ' * @returns Total calculated price.',
    ' */',
    'export function computeTotal(price: number): number {',
    '  return price * 1.1;',
    '}',
].join('\n');

export const MOD_PRICE_FN = [
    '/**',
    ' * Compute total price.',
    ' * @param price - Base item price.',
    ' * @param discount - Discount amount.',
    ' * @returns Total calculated price.',
    ' */',
    'export function computeTotal(price: number, discount = 0): number {',
    '  return (price - discount) * 1.1;',
    '}',
].join('\n');

export const CONCURRENT_AGENT_PATCHES: AgentPatchSlice[] = [
    {
        agentUid: 'a1',
        patchId: 'p1',
        filePath: 'src/m1.ts',
        timestamp: 1,
        addedLines: 5,
        deletedLines: 1,
        dependenciesAdded: [],
    },
    {
        agentUid: 'a2',
        patchId: 'p2',
        filePath: 'src/m2.ts',
        timestamp: 2,
        addedLines: 8,
        deletedLines: 2,
        dependenciesAdded: [],
    },
];

/** Construct a complete QualityScoreBreakdown for deterministic stress fixtures. */
export function buildStressScore(compositeScore: number): QualityScoreBreakdown {
    return {
        compositeScore,
        grade: compositeScore >= 80 ? 'A' : compositeScore >= 70 ? 'B' : 'C',
        confidence: 0.9,
        indices: { ...BASE_TEN_DIMENSION_INDICES },
        weights: { ...DEFAULT_QUALITY_WEIGHTS },
        rationales: [],
        evaluatedAt: 1_760_000_000_000,
    };
}

/** Construct a two-file call graph linking `billing.ts#processOrder` -> `pricing.ts#computeTotal`. */
export function buildStressCallGraph(): CallGraph {
    const symIndex = new SymbolIndex();
    symIndex.addDefinitions([
        {
            name: 'computeTotal',
            kind: 'function',
            file: PRICING_FILE_PATH,
            line: 6,
        },
        {
            name: 'processOrder',
            kind: 'function',
            file: 'src/billing.ts',
            line: 10,
        },
    ]);
    symIndex.addReferences([
        {
            name: 'computeTotal',
            file: 'src/billing.ts',
            line: 15,
            column: 5,
            kind: 'call',
            caller: 'processOrder',
        },
    ]);
    return new CallGraph(symIndex);
}

/** Construct an A-B-A flip-flop revision series to trigger `GOV-TRJ-001`. */
export function buildFlipFlopRevisions(): FileRevision[] {
    return [
        {
            revisionId: 'r1',
            fileHash: 'hA',
            astDigest: 'dA',
            timestamp: 1,
            agentUid: 'a1',
            qualityScore: buildStressScore(70),
            ruleHitIds: [],
        },
        {
            revisionId: 'r2',
            fileHash: 'hB',
            astDigest: 'dB',
            timestamp: 2,
            agentUid: 'a2',
            qualityScore: buildStressScore(85),
            ruleHitIds: [],
        },
        {
            revisionId: 'r3',
            fileHash: 'hA',
            astDigest: 'dA',
            timestamp: 3,
            agentUid: 'a3',
            qualityScore: buildStressScore(68),
            ruleHitIds: [],
        },
    ];
}

/** Generate one synthetic workload service class for high-load stress iterations. */
export function buildWorkloadClassSource(index: number): string {
    return [
        '/**',
        ' * Workload service.',
        ' */',
        `export class WorkloadService_${index} {`,
        '    /**',
        '     * Execute batch computation.',
        '     * @returns Computed sum.',
        '     */',
        '    public execute(): number {',
        '        let sum = 0;',
        '        for (let step = 0; step < 10; step++) sum += step;',
        '        return sum;',
        '    }',
        '}',
    ].join('\n');
}
