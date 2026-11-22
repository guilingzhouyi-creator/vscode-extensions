/**
 * Module: Unit Test — Agent-Facing Patch Adjudication Validation
 * File Path: tests/unit/reporting/aas-placeholder-patches.test.ts
 * Architecture Role: Verifies that mechanical placeholder names never reach an agent-facing
 *   AAS patch while legitimate domain-derived, single-word, and vocabulary names survive.
 * Dependencies & Triggers: Vitest; imports `buildAasReport` and `resolveConfig` from `src/api`.
 * Responsibilities:
 *   1. Assert mechanical placeholder names drop `fix.template` while keeping reported issues;
 *   2. Assert domain-derived, single-word `_TEXT`, and long vocabulary names keep `fix.template`
 *      and `fix.safeToAutomate === true`;
 *   3. Prove string length is not the weld signal (`UNCONDITIONAL_TEXT` > `INVALIDNAME_TEXT`).
 * Exit Semantics & Design Rationale: Pure in-memory unit checks against `buildAasReport`.
 */

import { expect, test } from 'vitest';
import { buildAasReport, resolveConfig, type Issue, type ScanReport } from '../../../src/api';

function createMockScanReport(issues: Issue[]): ScanReport {
    return {
        tool: 'auto-refactor',
        version: '0.4.0',
        generatedAt: '2026-10-24T12:00:00.000Z',
        root: '/workspace',
        config: resolveConfig({}),
        summary: {
            filesScanned: 1,
            issuesTotal: issues.length,
            bySeverity: { error: 0, warning: issues.length, info: 0 },
            byAnalyzer: { constants: issues.length },
            durationMs: 42,
        },
        fileMetrics: [],
        issues,
    };
}

function buildPlaceholderIssue(
    placeholderName: string,
    literal: string,
    index: number,
    rule = 'hardcoded-string',
): Issue {
    return {
        id: `constants:${rule}:src/placeholder.ts:${index}`,
        analyzer: 'constants',
        rule,
        severity: 'warning',
        message: 'Hardcoded string should be extracted into a named constant.',
        location: {
            file: 'src/placeholder.ts',
            start: { line: index, column: 3 },
            end: { line: index, column: 12 },
        },
        detail: { value: literal, suggestedName: placeholderName },
        suggestion: `const ${placeholderName} = ${JSON.stringify(literal)};`,
        actionable: {
            action: 'extract_constant',
            code: 'AR:CONST:001',
            patch: {
                range: { startLine: index, startCol: 3, endLine: index, endCol: 12 },
                replacementText: placeholderName,
            },
            templateSnippet: placeholderName,
            safeToAutomate: true,
        },
    };
}

test('strips template patches for mechanical placeholder names while preserving findings', () => {
    const placeholderIssues = [
        { name: 'EXTRACTED_STRING', literal: 'a' },
        { name: 'EXTRACTED_NUMBER', literal: '7' },
        { name: 'INVALIDNAME_TEXT', literal: 'invalid name' },
    ].map(({ name, literal }, idx) => buildPlaceholderIssue(name, literal, idx + 1));

    const report = buildAasReport(createMockScanReport(placeholderIssues));
    const defects = report.files['src/placeholder.ts'];
    expect(defects).toHaveLength(placeholderIssues.length);
    for (const defect of defects) {
        expect(defect.fix?.template).toBeUndefined();
        expect(defect.fix?.patch).toBeUndefined();
        expect(defect.fix?.safeToAutomate).toBeUndefined();
    }
});

test('preserves template and safeToAutomate for genuine domain and vocabulary names', () => {
    const domainCases = [
        { name: 'DEFAULT_RETRY_BUDGET', literal: 'default retry budget', index: 99 },
        { name: 'DIALOG_TEXT', literal: 'dialog', index: 100 },
        { name: 'UNCONDITIONAL_TEXT', literal: 'unconditional', index: 101 },
    ];

    for (const item of domainCases) {
        const issue = buildPlaceholderIssue(item.name, item.literal, item.index);
        const doc = buildAasReport(createMockScanReport([issue]));
        const defect = doc.files['src/placeholder.ts'][0];
        expect(defect.fix?.template).toBe(item.name);
        expect(defect.fix?.safeToAutomate).toBe(true);
    }

    expect('UNCONDITIONAL_TEXT'.length).toBeGreaterThan('INVALIDNAME_TEXT'.length);
});
