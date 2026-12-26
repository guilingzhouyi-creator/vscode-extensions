/**
 * Module: Unit Test Fixtures — Agent Audit Schema (AAS v1.0 / v1.1)
 * File Path: tests/unit/reporting/aas-reporter-fixtures.ts
 * Architecture Role: Shared deterministic ScanReport, QualityScore, AutonomyEvaluation, and
 *   ADR-Q fixture builders consumed by the split `aas-reporter-*.test.ts` suites.
 * Dependencies & Triggers: Imports canonical contracts from `src/api`.
 * Responsibilities:
 *   1. Provide typed baseline `Issue`, `QualityScoreBreakdown`, and `ScanReport` factories;
 *   2. Provide scale report and partial insufficient-sample `quant` builders without casts to `any`.
 * Exit Semantics & Design Rationale: Pure in-memory data factories preserving deterministic
 *   timestamps and strict TypeScript soundness across reporting unit suites.
 */

import {
    DEFAULT_QUALITY_WEIGHTS,
    type AutonomyEvaluation,
    type Issue,
    type QualityDimension,
    type QualityScoreBreakdown,
    type ScanReport,
} from '../../../src/api';

const FIXED_EVALUATED_AT_MS = 1_760_000_000_000;

export const DEFAULT_FILE_MOCK: Readonly<Record<string, string>> = {
    'src/types/index.ts': [
        'export interface State {}',
        'import { View } from "../view";',
        'export const X = 1;',
    ].join('\n'),
    'src/app.ts': 'const a = 1;\n// comment\nconst env = "prod";\n\nconst val = 42;',
    'src/utils.ts': 'export function helper() {}',
};

export interface LineIssueSpec {
    id: string;
    analyzer: string;
    rule: string;
    severity?: 'error' | 'warning' | 'info';
    message: string;
    file?: string;
    line: number;
    colStart?: number;
    colEnd?: number;
}

export function createLineIssueFixture(spec: LineIssueSpec): Issue {
    return {
        id: spec.id,
        analyzer: spec.analyzer,
        rule: spec.rule,
        severity: spec.severity ?? 'warning',
        message: spec.message,
        location: {
            file: spec.file ?? 'src/app.ts',
            start: { line: spec.line, column: spec.colStart ?? 1 },
            end: { line: spec.line, column: spec.colEnd ?? 10 },
        },
        detail: {},
    };
}

function makeDeduction(points: number, entries: Array<{ rule: string; points: number }>) {
    return {
        points,
        effectivePoints: points,
        entries: entries.map((entry) => ({
            ...entry,
            reason: `Penalty from ${entry.rule}`,
        })),
    };
}

export function createBaselineQualityScore(
    overrides: Partial<QualityScoreBreakdown> = {},
): QualityScoreBreakdown {
    const emptyDeduction = makeDeduction(0, []);
    const baseIndices: Record<QualityDimension, number> = {
        architectureConsistency: 90,
        semanticPurity: 95,
        codeSecurity: 98,
        performanceEfficiency: 92,
        standardization: 91,
        modernity: 93,
        maintainability: 90,
        commentQuality: 94,
        duplication: 92,
        techDebtRisk: 90,
    };
    return {
        compositeScore: 92.5,
        grade: 'A',
        confidence: 0.95,
        indices: baseIndices,
        weights: { ...DEFAULT_QUALITY_WEIGHTS },
        deductionsByDimension: {
            architectureConsistency: makeDeduction(10, [{ rule: 'ARCH-CLN-001', points: 10 }]),
            semanticPurity: emptyDeduction,
            codeSecurity: emptyDeduction,
            performanceEfficiency: emptyDeduction,
            standardization: emptyDeduction,
            modernity: emptyDeduction,
            maintainability: emptyDeduction,
            commentQuality: emptyDeduction,
            duplication: makeDeduction(5, [
                { rule: 'hardcoded-string', points: 3 },
                { rule: 'magic-number', points: 2 },
            ]),
            techDebtRisk: emptyDeduction,
        },
        rationales: [],
        evaluatedAt: FIXED_EVALUATED_AT_MS,
        ...overrides,
    };
}

export function createBaselineAutonomy(compositeAutonomyIndex: number): AutonomyEvaluation {
    return {
        compositeAutonomyIndex,
        grade: 'L4_HIGH_AUTONOMY',
        gradeDescription: 'High autonomy baseline',
        dimensions: {
            effectiveLocAutonomy: compositeAutonomyIndex,
            symbolCallAutonomy: compositeAutonomyIndex,
            domainKernelDensity: compositeAutonomyIndex,
            codeOriginality: compositeAutonomyIndex,
            supplyChainResilience: compositeAutonomyIndex,
            criticalPathAutonomy: compositeAutonomyIndex,
        },
        weights: {
            effectiveLoc: 0.2,
            symbolCall: 0.2,
            domainKernel: 0.15,
            codeOriginality: 0.15,
            supplyChainResilience: 0.15,
            criticalPathAutonomy: 0.15,
        },
        confidence: {
            sampleSufficiency: 1,
            lowerBound: compositeAutonomyIndex - 2,
            upperBound: compositeAutonomyIndex + 2,
            credibleScore: compositeAutonomyIndex,
            isLowConfidence: false,
        },
        supplyChain: {
            hasLockfile: true,
            lockfileType: 'package-lock.json',
            directDependencies: 4,
            transitiveDependencies: 12,
            totalLockfilePackages: 16,
            estimatedDepth: 2,
        },
        externalSdkInventory: [],
        stats: {
            totalFiles: 10,
            proprietaryFiles: 10,
            vendorFiles: 0,
            generatedFiles: 0,
            totalEffectiveLoc: 500,
            proprietaryEffectiveLoc: 500,
            vendorEffectiveLoc: 0,
            generatedEffectiveLoc: 0,
            internalSymbolCalls: 50,
            externalSdkCalls: 2,
            stdlibCalls: 10,
            criticalPathFiles: 2,
            criticalPathInternalCalls: 12,
            criticalPathExternalCalls: 0,
        },
    };
}

function buildBaselineIssues(): Issue[] {
    return [
        {
            id: 'constants:hardcoded-string:src/app.ts:3',
            analyzer: 'constants',
            rule: 'hardcoded-string',
            severity: 'warning',
            message: 'Literal string "prod" should be constant.',
            location: {
                file: 'src/app.ts',
                start: { line: 3, column: 10 },
                end: { line: 3, column: 16 },
            },
            detail: {},
            suggestion: 'const ENV_PROD = "prod";',
            actionable: {
                action: 'extract_constant',
                code: 'AR:CONST:001',
                patch: {
                    range: { startLine: 3, startCol: 10, endLine: 3, endCol: 16 },
                    replacementText: 'ENV_PROD',
                },
                templateSnippet: 'const ENV_PROD = "prod";',
                safeToAutomate: true,
            },
        },
        {
            id: 'architecture:ARCH-CLN-001:src/types/index.ts:2',
            analyzer: 'architecture',
            rule: 'ARCH-CLN-001',
            severity: 'error',
            message: 'Core contract types cannot depend on presentation layer.',
            location: {
                file: 'src/types/index.ts',
                start: { line: 2, column: 1 },
                end: { line: 2, column: 30 },
            },
            detail: {},
            isNew: true,
            actionable: {
                action: 'decouple_facade',
                code: 'AR:ARC:001',
                safeToAutomate: true,
            },
        },
        createLineIssueFixture({
            id: 'constants:magic-number:src/app.ts:5',
            analyzer: 'constants',
            rule: 'magic-number',
            message: 'Magic number 42 detected.',
            line: 5,
            colStart: 8,
            colEnd: 10,
        }),
        createLineIssueFixture({
            id: 'comments:CMT-HDR-001:src/utils.ts:1',
            analyzer: 'comments',
            rule: 'CMT-HDR-001',
            severity: 'info',
            message: 'Missing standard module header.',
            file: 'src/utils.ts',
            line: 1,
            colStart: 1,
            colEnd: 1,
        }),
    ];
}

export function createMockScanReport(overrides: Partial<ScanReport> = {}): ScanReport {
    return {
        tool: 'auto-refactor',
        version: '0.4.0',
        generatedAt: '2026-10-24T12:00:00.000Z',
        root: '/workspace',
        config: {} as ScanReport['config'],
        summary: {
            filesScanned: 10,
            issuesTotal: 4,
            bySeverity: { error: 1, warning: 2, info: 1 },
            byAnalyzer: { architecture: 1, constants: 2, comments: 1 },
            durationMs: 42,
        },
        fileMetrics: [],
        issues: buildBaselineIssues(),
        qualityScore: createBaselineQualityScore(),
        ...overrides,
    };
}

export function makeInsufficientQuantReport(baseCleanReport: ScanReport): ScanReport {
    const partialQuant = {
        financial: {
            principalHours: 10,
            interestDragHours: 0.8,
            interestCoverageRatio: 2.5,
            rcr: 2.5,
            status: 'de-leveraging',
            clearanceStatus: 'active-clearing',
            deficitStockHours: 10,
            frictionDragHours: 0.8,
        },
        riskRatios: {
            isSampleSufficient: false,
            erq: 1.2,
            qsr: 1.2,
            ddr: 999.0,
            sortino: 999.0,
            meanScore: 92.5,
            standardDeviation: 1.2,
            downsideDeviation: 0.4,
        },
        inequality: {
            totalDebtItems: 5,
            dsi: 0.35,
            debtGini: 0.35,
            rcd: 0.25,
            defectEntropy: 0.25,
        },
        stochastic: {
            sampleCount: 3,
            isSampleSufficient: false,
            isFatTailed: false,
            ehl: 1.5,
            halfLifeCommits: 1.5,
            reversionRateTheta: 0.46,
            kurtosisCc: 0.1,
        },
    } as unknown as NonNullable<QualityScoreBreakdown['quant']>;

    return {
        ...baseCleanReport,
        qualityScore: createBaselineQualityScore({
            quant: partialQuant,
        }),
    };
}
