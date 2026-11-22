/**
 * Module: Unit Test — AAS Anchor Dedup, Identifier Cleanliness, ADR-Q & Folding
 * File Path: tests/unit/reporting/aas-reporter-adjudication.test.ts
 * Architecture Role: Verifies Contract Group 5 of AAS reporting: same-line anchor slice
 *   deduplication, static identifier hygiene on reporter modules, ADR-Q omission discipline,
 *   per-finding adjudication projection, `moreLines` folding, and `healthOverride.dimensions`.
 * Dependencies & Triggers: Vitest; imports `src/api`, `aas-remediation`, and shared fixtures.
 * Responsibilities:
 *   1. Assert `deduplicateAnchors` omits redundant same-line anchors and shrinks JSON bytes;
 *   2. Assert reporter source files contain zero forbidden single-letter or short abbreviations;
 *   3. Assert ADR-Q omits unmeasured `edb95`/`ptd` and legacy aliases unless opted in;
 *   4. Assert `adjudicatedTier`/`conf`/`also`/`moreLines` folding and `healthOverride.dimensions`.
 * Exit Semantics & Design Rationale: Pure unit checks with deterministic reporter fixture inputs.
 */

import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from 'vitest';
import { buildAasReport, toAasJson, type Issue } from '../../../src/api';
import { cleanSuggestion } from '../../../src/core/reporting/aas-remediation';
import {
    DEFAULT_FILE_MOCK,
    createLineIssueFixture,
    createMockScanReport,
    makeInsufficientQuantReport,
} from './aas-reporter-fixtures';

test('deduplicates same-line anchors by default and reduces serialized JSON byte length', () => {
    const duplicateAnchorReport = createMockScanReport({
        issues: [
            createLineIssueFixture({
                id: 'dup:1',
                analyzer: 'constants',
                rule: 'hardcoded-string',
                severity: 'error',
                message: 'Literal string detected.',
                line: 3,
                colStart: 10,
                colEnd: 16,
            }),
            createLineIssueFixture({
                id: 'dup:2',
                analyzer: 'constants',
                rule: 'magic-number',
                severity: 'error',
                message: 'Magic number detected.',
                line: 3,
                colStart: 12,
                colEnd: 14,
            }),
            createLineIssueFixture({
                id: 'dup:3',
                analyzer: 'complexity',
                rule: 'high-complexity',
                severity: 'error',
                message: 'High complexity on line 5.',
                line: 5,
                colStart: 1,
                colEnd: 10,
            }),
        ],
    });
    const fileReader = (relativePath: string): string | undefined =>
        DEFAULT_FILE_MOCK[relativePath];

    const dedupDoc = buildAasReport(duplicateAnchorReport, {
        baseDir: '/workspace',
        fileReader,
        deduplicateAnchors: true,
    });
    const dedupDefects = dedupDoc.files['src/app.ts'];
    expect(dedupDefects).toHaveLength(3);
    expect(dedupDefects[0].anchor).toBeDefined();
    expect(dedupDefects[1].anchor).toBeUndefined();
    expect(dedupDefects[2].anchor).toBeDefined();

    const nonDedupDoc = buildAasReport(duplicateAnchorReport, {
        baseDir: '/workspace',
        fileReader,
        deduplicateAnchors: false,
    });
    expect(nonDedupDoc.files['src/app.ts'][0].anchor).toBeDefined();
    expect(nonDedupDoc.files['src/app.ts'][1].anchor).toBeDefined();

    const dedupJson = toAasJson(duplicateAnchorReport, {
        baseDir: '/workspace',
        fileReader,
        deduplicateAnchors: true,
        pretty: false,
    });
    const nonDedupJson = toAasJson(duplicateAnchorReport, {
        baseDir: '/workspace',
        fileReader,
        deduplicateAnchors: false,
        pretty: false,
    });
    expect(Buffer.byteLength(dedupJson)).toBeLessThan(Buffer.byteLength(nonDedupJson));
});

test('enforces descriptive local identifiers inside core reporting modules', () => {
    const packageRoot = path.resolve(__dirname, '..', '..', '..');
    const coreReportingFiles = [
        path.join(packageRoot, 'src', 'core', 'reporting', 'aas-reporter.ts'),
        path.join(packageRoot, 'src', 'core', 'reporters', 'agent-review-reporter.ts'),
    ];
    const forbiddenSingleLetterRe = /\b(?:const|let|var)\s+([a-zA-Z])\s*[:=]/;
    const forbiddenShortAbbrRe = /\b(?:const|let|var)\s+(?:act|rec|def|sev|col|td|doc|ctx)\b/;

    for (const filePath of coreReportingFiles) {
        const sourceCode = fs.readFileSync(filePath, 'utf8');
        expect(sourceCode.match(forbiddenSingleLetterRe)).toBeNull();
        expect(sourceCode.match(forbiddenShortAbbrRe)).toBeNull();
    }
});

test('omits unmeasured ADR-Q metrics and legacy aliases unless explicitly enabled', () => {
    const cleanReport = createMockScanReport({ issues: [] });
    const quantTestReport = makeInsufficientQuantReport(cleanReport);

    const quantDoc = buildAasReport(quantTestReport);
    expect(quantDoc.health.quant?.rcr).toBe(2.5);
    expect(quantDoc.health.quant?.status).toBe('de-leveraging');
    expect(quantDoc.health.quant?.edb95).toBeUndefined();
    expect(quantDoc.health.quant?.ptd).toBeUndefined();
    expect(quantDoc.health.quant?.icr).toBeUndefined();
    expect(quantDoc.health.quant?.debtGini).toBeUndefined();

    const quantLegacyDoc = buildAasReport(quantTestReport, { includeLegacyQuantAliases: true });
    expect(quantLegacyDoc.health.quant?.icr).toBe(2.5);
    expect(quantLegacyDoc.health.quant?.debtGini).toBe(0.35);
});

test('projects adjudication fields, moreLines folding, cleanSuggestion, and healthOverride dimensions', () => {
    const foldingIssues: Issue[] = Array.from({ length: 7 }, (_, index) => {
        const occurrence = index + 1;
        const line = occurrence * 10;
        return {
            id: `const:hardcoded-string:src/noisy.ts:${line}`,
            analyzer: 'constants',
            rule: 'hardcoded-string',
            severity: 'warning',
            message: `String literal "msg_${occurrence}" (len=5) appears to be a hardcoded UI message or config value.`,
            location: {
                file: 'src/noisy.ts',
                start: { line, column: 5 },
                end: { line, column: 12 },
            },
            detail: {},
            adjudicatedTier: 'T3',
            adjudicatedConfidence: 0.6123,
            correlatedRules: occurrence === 1 ? ['GOV-CFG-001'] : undefined,
            actionable: {
                action: 'extract_constant',
                code: 'AR:CONST:001',
                patch: {
                    range: { startLine: line, startCol: 5, endLine: line, endCol: 12 },
                    replacementText: 'HARDCODED_MSG_TEXT',
                },
                safeToAutomate: true,
            },
            suggestion: 'Extract to constant (e.g. MSG_CONST). Avoid inline strings.',
        };
    });

    const foldingReport = createMockScanReport({ issues: foldingIssues });
    const foldingDoc = buildAasReport(foldingReport, {
        maxPerRulePerFile: 5,
        healthOverride: {
            dimensions: {
                architectureConsistency: 94.2,
                codeSecurity: 99.1,
            },
        },
    });
    const noisyDefects = foldingDoc.files['src/noisy.ts'];
    expect(noisyDefects).toHaveLength(5);
    expect(noisyDefects[0].tier).toBe('T3');
    expect(noisyDefects[0].conf).toBe(0.61);
    expect(noisyDefects[0].also).toEqual(['GOV-CFG-001']);
    expect(noisyDefects[0].fix?.template).toBeUndefined();
    expect(cleanSuggestion('Extract to constant (e.g. MSG_CONST). Avoid inline strings.')).toBe(
        'Extract to constant (e.g. MSG_CONST)',
    );
    expect(noisyDefects[4].moreLines).toEqual([60, 70]);
    expect(foldingDoc.dimensions?.architectureConsistency).toBe(94.2);
});
