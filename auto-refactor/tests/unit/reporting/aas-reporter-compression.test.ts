/**
 * Module: Unit Test — AAS Token Compression, Scale Ratchet & AAS v1.1 Metrics
 * File Path: tests/unit/reporting/aas-reporter-compression.test.ts
 * Architecture Role: Verifies Contract Groups 3-4 of AAS reporting: deterministic sentence
 *   compression coverage, >= 70% compact scale byte savings, 10D breakdown + Markdown labels,
 *   SQALE/polyglot/gaming-defense projection, and CAI isolation invariants.
 * Dependencies & Triggers: Vitest; imports `src/api`, `aas-remediation`, and fixtures.
 * Responsibilities:
 *   1. Assert all 17 sentence compression rules and 6 scan-derived coverage shapes;
 *   2. Assert 60-defect scale report emits compact JSON achieving >= 70% byte reduction;
 *   3. Assert AAS v1.1 `dimensionDetails`, `dimensionSummary`, and 10 bilingual Markdown labels;
 *   4. Assert `cai` isolation, SQALE, polyglot, gamingDefense, and 5D tensor summary projection.
 * Exit Semantics & Design Rationale: Pure in-memory compression and projection verification.
 */

import { expect, test } from 'vitest';
import { buildAasReport, getReporter, toAasJson, type Issue } from '../../../src/api';
import { compressDiagnosticSentence } from '../../../src/core/reporting/aas-remediation';
import {
    createBaselineAutonomy,
    createBaselineQualityScore,
    createMockScanReport,
} from './aas-reporter-fixtures';

const COMPRESSION_CASES: ReadonlyArray<readonly [string, string]> = [
    [
        "Identifier 'LOOP_HEADER_RE' contains unapproved truncated abbreviation 'RE'.",
        "identifier 'LOOP_HEADER_RE' unapproved abbr 'RE'",
    ],
    [
        "Identifier 'val' is vague and uninformative; lacks domain context.",
        "identifier 'val' lacks domain context",
    ],
    [
        "Cognitive complexity (19) exceeds threshold (15) in function 'dispatchCommand'",
        "CC 19 > 15 in 'dispatchCommand'",
    ],
    ['Effective code volume budget exceeded.', 'ELOC budget exceeded'],
    [
        "Synchronous 'fs.readFileSync' blocks event loop.",
        "sync 'fs.readFileSync' blocks event loop",
    ],
    ['Sync I/O in async method', 'sync IO in async fn'],
    [
        'Zero transient heap allocation in hot loop bodies violated',
        'loop transient heap allocation',
    ],
    ['Control flow nesting depth (5) exceeds limit (4)', 'nesting depth 5 > 4'],
    ['Procedure line count (120) exceeds limit (80)', 'procedure lines 120 > 80'],
    ['Magic number 42 detected without semantic constant.', 'magic number 42'],
    ["Literal string 'prod' should be constant.", "literal string 'prod' not constant"],
    ['Facade method merely delegates to inner without value-add', 'trampoline pass-through'],
    [
        'String literal "\'use strict\'" (len=12) appears to be a hardcoded UI message or config value.',
        'hardcoded string "\'use strict\'" (12c)',
    ],
    ['Numeric literal 42 should be extracted to a named constant.', 'magic number 42'],
    [
        'File has 850 lines (max 600); 12 exports. See split suggestions in detail.',
        'file 850 > 600 lines (12 exports)',
    ],
    [
        "Function 'runTask' declares 5 parameters (limit: 3); pack cohesive options into a parameter object.",
        "fn 'runTask' 5 > 3 params",
    ],
    [
        "CommonJS 'require(...)' detected in TypeScript module; use ES module 'import' syntax.",
        'CommonJS require() in ESM',
    ],
];

const UNCOMPRESSIBLE_SHAPES: ReadonlyArray<readonly [string, string]> = [
    [
        'File is large; consider splitting (lines 1001 >= warn threshold 400; functions 31 >= warn threshold 15).',
        'file 1001 >= 400 lines, fns 31 >= 15 (split)',
    ],
    [
        'Function "auditImportShadowing" has cyclomatic complexity 11 (threshold 10).',
        'CC 11 > 10 in auditImportShadowing',
    ],
    [
        "Literal 'High' is repeated 3 times in this file; extract it into a shared constant.",
        "dup literal 'High' x3",
    ],
    [
        'Token density floor breached: tau = 2.16 tokens per effective line, below the 2.5 floor across 299.9 ELOC.',
        'tau 2.16 < 2.5 over 299.9 ELOC',
    ],
    [
        'Dynamic dilution imbalance (ratio 1:3.99 > 1:3): dynamic physical envelope for 140.4 ELOC is 422 LOC, actual is 560 LOC.',
        'dilution 1:3.99 > 1:3 at 140.4 ELOC: 422 vs 560 LOC',
    ],
    [
        "Tautological loop traversal detected in 'printAutonomyAssessment': iteration exhibits zero or negligible state mutation entropy delta (deltaEntropy: 0.00).",
        'tautological loop in printAutonomyAssessment (dH=0.00)',
    ],
];

test('compresses diagnostic prose deterministically across legacy and coverage ratchet shapes', () => {
    for (const [rawInput, expectedOutput] of COMPRESSION_CASES) {
        expect(compressDiagnosticSentence(rawInput)).toBe(expectedOutput);
    }
    for (const [rawShape, expected] of UNCOMPRESSIBLE_SHAPES) {
        const compressed = compressDiagnosticSentence(rawShape);
        expect(compressed).toBe(expected);
        expect(compressed.length).toBeLessThan(rawShape.length);
    }
});

test('achieves >= 70% byte reduction in default compact AAS output at repository scale', () => {
    const scaleIssues: Issue[] = [];
    for (let fileIndex = 0; fileIndex < 10; fileIndex++) {
        const targetFilePath = `src/module_${fileIndex}/service.ts`;
        for (let itemIndex = 0; itemIndex < 6; itemIndex++) {
            const line = itemIndex * 10 + 1;
            scaleIssues.push({
                id: `naming:NAM-ABR-001:${targetFilePath}:${line}`,
                analyzer: 'naming',
                rule: 'NAM-ABR-001',
                severity: 'warning',
                message: `Identifier 'tempItem_${itemIndex}' contains unapproved truncated abbreviation 'tempItem_${itemIndex}'.`,
                location: {
                    file: targetFilePath,
                    start: { line, column: 5 },
                    end: { line, column: 15 },
                },
                detail: {
                    astKind: 'VariableDeclaration',
                    scope: 'BlockScope',
                    token: `tempItem_${itemIndex}`,
                    parentDeclaration: 'FunctionDeclaration',
                },
                actionable: {
                    action: 'rename_symbol',
                    code: 'AR:NAM:001',
                    patch: {
                        range: { startLine: line, startCol: 5, endLine: line, endCol: 15 },
                        replacementText: `temporaryItem_${itemIndex}`,
                    },
                    safeToAutomate: true,
                    templateSnippet: `expand tempItem_${itemIndex}`,
                },
                suggestion: `Expand abbreviation 'tempItem_${itemIndex}' to full descriptive name.`,
            });
        }
    }

    const scaleReport = createMockScanReport({ issues: scaleIssues });
    const scaleVerboseBytes = Buffer.byteLength(JSON.stringify(scaleReport, null, 2), 'utf8');
    const scaleAas = toAasJson(scaleReport, { baseDir: '/workspace' });
    const scaleAasBytes = Buffer.byteLength(scaleAas, 'utf8');
    const scaleSavings = Math.round((1 - scaleAasBytes / scaleVerboseBytes) * 100);

    expect(scaleAasBytes).toBe(Buffer.byteLength(JSON.stringify(JSON.parse(scaleAas)), 'utf8'));
    expect(scaleSavings).toBeGreaterThanOrEqual(70);
});

test('projects AAS v1.1 ten-dimensional metrics and all Markdown bilingual labels', () => {
    const report = createMockScanReport();
    const doc11 = buildAasReport(report, { includeDimensionDetails: true });

    expect(typeof doc11.dimensionDetails?.codeSecurity?.score).toBe('number');
    expect(typeof doc11.dimensionDetails?.codeSecurity?.grade).toBe('string');
    expect(typeof doc11.dimensionDetails?.codeSecurity?.weight).toBe('number');
    expect(typeof doc11.health.dimensionSummary?.healthyCount).toBe('number');

    const mdReporter = getReporter('markdown');
    expect(mdReporter).toBeDefined();
    const mdOutput = mdReporter?.format(report) ?? '';
    const expectedLabels = [
        '代码安全',
        '架构一致',
        '可维护性',
        '性能预算',
        '技术债风险',
        '语义纯度',
        '重复率',
        '标准化',
        '现代化',
        '注释质量',
    ];
    for (const label of expectedLabels) {
        expect(mdOutput).toContain(label);
    }
});

test('preserves truthful SQALE, polyglot, gaming-defense, tensor, and isolated CAI metrics', () => {
    const baseReport = createMockScanReport();
    const enrichedReport = createMockScanReport({
        autonomy: createBaselineAutonomy(88.4),
        qualityScore: createBaselineQualityScore({
            technicalDebt: {
                totalRemediationMinutes: 120,
                totalRemediationHours: 2,
                totalRemediationDays: 0.25,
                developmentCostMinutes: 2667,
                technicalDebtRatio: 4.5,
                sqaleGrade: 'A',
                highDebtRemediationMinutes: 60,
                effortBySeverity: { error: 60, warning: 60, info: 0 },
                effortByPillar: {
                    architecture: 60,
                    maintainability: 60,
                    performance: 0,
                    data: 0,
                    testing: 0,
                    reliability: 0,
                    security: 0,
                    extensibility: 0,
                },
            },
            polyglotGeneralization: {
                index: 91.2,
                meanScore: 89.5,
                dispersionPenalty: 0.95,
                standardDeviation: 5.2,
                languageCount: 3,
            },
            densityTensorSummary: {
                compositeDensity: 0.85,
                averageTspr: 0.72,
                averagePor: 0.28,
                averageColumnDensity: 0.65,
                averageMahalanobisDistance: 1.42,
                averageFisherSimplexDistance: 0.31,
            },
        }),
        summary: {
            ...baseReport.summary,
            arbitration: {
                totalEvaluated: 1,
                prescriptiveCount: 1,
                actionableCount: 0,
                advisoryCount: 0,
                suppressedCount: 0,
                prunedBySliceCount: 0,
                blockingCount: 0,
                gateVerdict: 'passed',
                uncalibratedCount: 0,
                reviewQueueCount: 0,
                advisoryOnlyRules: [],
                ruleTiers: {},
                isGamingBlocked: false,
                semanticChangeRatio: 0.25,
                netDebtDelta: 5,
            },
        },
    });

    const enrichedDoc = buildAasReport(enrichedReport);
    expect(enrichedDoc.health.cai).toBe(88.4);
    expect(enrichedDoc.health.sqale).toEqual({ tdr: 4.5, remediationMinutes: 120, grade: 'A' });
    expect(enrichedDoc.health.polyglot).toEqual({
        index: 91.2,
        meanScore: 89.5,
        dispersionPenalty: 0.95,
        standardDeviation: 5.2,
        languageCount: 3,
    });
    expect(enrichedDoc.health.gamingDefense).toEqual({
        isBlocked: false,
        semanticRatio: 0.25,
        netDebtDelta: 5,
    });
    expect(enrichedDoc.health.tensorSummary?.averageFisherSimplexDistance).toBe(0.31);

    const nonAutonomyReport = createMockScanReport({
        autonomy: undefined,
        qualityScore: createBaselineQualityScore({
            polyglotGeneralization: {
                index: 95.0,
                meanScore: 95.0,
                dispersionPenalty: 1.0,
                standardDeviation: 0,
                languageCount: 1,
            },
        }),
    });
    expect(buildAasReport(nonAutonomyReport).health.cai).toBeUndefined();
});
