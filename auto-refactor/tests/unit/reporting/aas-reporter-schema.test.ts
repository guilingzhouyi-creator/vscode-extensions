/**
 * Module: Unit Test — AAS v1.0 Protocol, Topology, Token Economy & Truncation
 * File Path: tests/unit/reporting/aas-reporter-schema.test.ts
 * Architecture Role: Verifies Contract Groups 1-2 of Agent Audit Schema serialization:
 *   schema metadata, usability tier projection, L1->L5 file topology, file grouping,
 *   anchors, bottlenecks, token economy vs JSON verbose output, clean scans, and truncation.
 * Dependencies & Triggers: Vitest; imports `src/api` and shared fixtures.
 * Responsibilities:
 *   1. Assert AAS-v1 schema discriminator, verdict, counts, dimensions, and omitted usability;
 *   2. Assert arbitration usability block and per-defect `tier`/`conf` projections;
 *   3. Assert L1->L5 topological order, inline anchors, `defaultVerify`, and bottlenecks;
 *   4. Assert byte-level compact defaults, `getReporter('aas')`, empty report, and truncation.
 * Exit Semantics & Design Rationale: Pure in-memory serialization assertions.
 */

import { expect, test } from 'vitest';
import {
    AAS_SCHEMA_ID,
    buildAasReport,
    getReporter,
    render,
    toAasJson,
    type AasUsability,
    type AgentAuditReport,
} from '../../../src/api';
import {
    DEFAULT_FILE_MOCK,
    createBaselineQualityScore,
    createMockScanReport,
} from './aas-reporter-fixtures';

type AasReportWithUsability = AgentAuditReport & { readonly usability?: AasUsability };

function buildArbitratedReport(
    ruleTiers: Record<string, 'T1' | 'T2' | 'T3'>,
    advisoryOnlyRules: string[],
    withEvidence: boolean,
) {
    const report = createMockScanReport();
    return {
        ...report,
        summary: {
            ...report.summary,
            arbitration: {
                totalEvaluated: 4,
                prescriptiveCount: 1,
                actionableCount: 2,
                advisoryCount: 1,
                suppressedCount: 0,
                prunedBySliceCount: 0,
                blockingCount: 1,
                gateVerdict: 'blocked' as const,
                uncalibratedCount: 3,
                reviewQueueCount: 1,
                advisoryOnlyRules,
                ruleTiers,
            },
        },
        issues: withEvidence
            ? report.issues.map((issue) =>
                  issue.rule === 'magic-number'
                      ? { ...issue, evidence: { confidence: 0.873, requiresRuntime: true } }
                      : issue,
              )
            : report.issues,
    };
}

test('emits aas-v1 protocol fields, executive health, dimensions, and omits unrun usability', () => {
    const report = createMockScanReport();
    const aasDoc = buildAasReport(report, {
        baseDir: '/workspace',
        fileReader: (rel) => DEFAULT_FILE_MOCK[rel],
        includeInfo: true,
    }) as AasReportWithUsability;

    expect(aasDoc.schema).toBe(AAS_SCHEMA_ID);
    expect(aasDoc.tool).toBe('auto-refactor');
    expect(aasDoc.verdict).toBe('BLOCK');
    expect(aasDoc.health.score).toBe(92.5);
    expect(aasDoc.health.grade).toBe('A');
    expect(aasDoc.health.counts).toMatchObject({ files: 10, errors: 1, warns: 2, info: 1 });
    expect(aasDoc.dimensions?.architectureConsistency).toBe(90);
    expect(aasDoc.dimensions?.codeSecurity).toBe(98);
    expect(aasDoc.usability).toBeUndefined();
});

test('projects usability block, per-defect rule tiers, and confidence without inventing unrecorded tiers', () => {
    const fileReader = (rel: string): string | undefined => DEFAULT_FILE_MOCK[rel];
    const arbitratedDoc = buildAasReport(
        buildArbitratedReport(
            { 'ARCH-CLN-001': 'T1', 'magic-number': 'T2', 'hardcoded-string': 'T3' },
            ['hardcoded-string'],
            true,
        ),
        { baseDir: '/workspace', fileReader, includeInfo: true },
    ) as AasReportWithUsability;

    expect(arbitratedDoc.usability).toEqual({
        proven: 1,
        patchable: 2,
        advisory: 1,
        uncalibrated: 3,
        needsHuman: 1,
    });
    const defects = Object.values(arbitratedDoc.files).flat();
    expect(defects.find((defect) => defect.rule === 'ARCH-CLN-001')?.tier).toBe('T1');
    expect(defects.find((defect) => defect.rule === 'magic-number')?.conf).toBe(0.87);
    expect(defects.find((defect) => defect.rule === 'hardcoded-string')?.tier).toBe('T3');

    const unrecordedDoc = buildAasReport(buildArbitratedReport({}, [], false), {
        baseDir: '/workspace',
        fileReader,
        includeInfo: true,
    });
    const unrecordedDefect = Object.values(unrecordedDoc.files)
        .flat()
        .find((defect) => defect.rule === 'ARCH-CLN-001');
    expect(unrecordedDefect?.tier).toBeUndefined();
});

test('ranks L1_CONTRACT files first, groups file defects with anchors, and extracts bottlenecks', () => {
    const report = createMockScanReport();
    const aasDoc = buildAasReport(report, {
        baseDir: '/workspace',
        fileReader: (rel) => DEFAULT_FILE_MOCK[rel],
        includeInfo: true,
    });

    const fileKeys = Object.keys(aasDoc.files);
    expect(fileKeys[0]).toBe('src/types/index.ts');
    expect(fileKeys).toContain('src/app.ts');
    expect(fileKeys).toContain('src/utils.ts');
    expect(aasDoc.topology.L1_CONTRACT?.[0]).toBe('src/types/index.ts');
    expect(aasDoc.defaultVerify).toBe('npm test');

    const typeDefects = aasDoc.files['src/types/index.ts'];
    expect(typeDefects).toHaveLength(1);
    expect(typeDefects[0]).toMatchObject({ rule: 'ARCH-CLN-001', sev: 'BLOCK', isNew: true });
    expect(typeDefects[0].anchor).toContain('> ');
    expect(typeDefects[0].verify).toBeUndefined();
    expect(typeDefects[0].fix?.action).toBe('decouple_facade');

    const appDefects = aasDoc.files['src/app.ts'];
    expect(appDefects).toHaveLength(2);
    expect(appDefects[0].line).toBe(3);
    expect(appDefects[0].fix?.action).toBe('extract_constant');
    expect(appDefects[1].line).toBe(5);

    expect(aasDoc.bottlenecks.length).toBeGreaterThanOrEqual(2);
    expect(aasDoc.bottlenecks[0]).toMatchObject({ rule: 'ARCH-CLN-001', loss: 10 });
});

test('enforces byte-level compact JSON defaults, registry dispatch, empty report, and truncation', () => {
    const report = createMockScanReport();
    const fileReader = (rel: string): string | undefined => DEFAULT_FILE_MOCK[rel];
    const verboseBytes = Buffer.byteLength(JSON.stringify(report, null, 2), 'utf8');
    const defaultBytes = Buffer.byteLength(
        toAasJson(report, { baseDir: '/workspace', fileReader }),
        'utf8',
    );
    const prettyBytes = Buffer.byteLength(
        toAasJson(report, { baseDir: '/workspace', fileReader, pretty: true }),
        'utf8',
    );
    const compactBytes = Buffer.byteLength(
        toAasJson(report, { baseDir: '/workspace', fileReader, pretty: false }),
        'utf8',
    );

    const savingsPercent = Math.round((1 - compactBytes / verboseBytes) * 100);
    expect(savingsPercent).toBeGreaterThanOrEqual(30);
    expect(defaultBytes).toBe(compactBytes);
    expect(prettyBytes).toBeGreaterThan(compactBytes);

    const plugin = getReporter('aas');
    expect(plugin?.name).toBe('aas');
    const renderedFromApi = render(report, 'aas');
    expect(JSON.parse(renderedFromApi).schema).toBe('aas-v1');
    expect(renderedFromApi).not.toContain('\n  "');

    const cleanReport = createMockScanReport({
        issues: [],
        summary: {
            filesScanned: 5,
            issuesTotal: 0,
            bySeverity: { error: 0, warning: 0, info: 0 },
            byAnalyzer: {},
            durationMs: 1,
        },
        qualityScore: createBaselineQualityScore({ compositeScore: 100, grade: 'A+' }),
    });
    const cleanAas = buildAasReport(cleanReport);
    expect(cleanAas.verdict).toBe('PASS');
    expect(cleanAas.health.counts.total).toBe(0);
    expect(Object.keys(cleanAas.files)).toHaveLength(0);

    const truncatedAas = buildAasReport(report, { maxTotalDefects: 2, includeInfo: true });
    expect(truncatedAas.truncated).toBe(2);
});
