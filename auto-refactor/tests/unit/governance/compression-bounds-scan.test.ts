/**
 * Module: Unit Tests — Compression Lower Bounds Scan, Uncertainty & Negative Corpus FP Guard
 * File Path: tests/unit/governance/compression-bounds-scan.test.ts
 * Architecture Role: Exercises CMP-EXP-001, CMP-LIN-001, CMP-CAL-001, and CMP-DEN-001 across
 *     positive violation fixtures and negative exemption fixtures via live dist/api scan().
 * Dependencies & Triggers: Consumes vitest, node fs/os/path/module, and dist/api scan();
 *     executed under Vitest unit test runs.
 * Responsibilities: Verify exact rule trigger counts, evidence.requiresRuntime accuracy,
 *     summary.uncertainty rollups, and 0% false positives across eight negative exemptions.
 * Exit Semantics & Design Rationale: Uses an isolated os.tmpdir() workspace removed in
 *     afterAll and invokes dist/api scan() with workers=1 and daemon=off.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue, ScanReport } from '../../../src/core/types';

const cjsRequire = createRequire(import.meta.url);
const distApi = cjsRequire('../../../dist/api') as typeof import('../../../src/api');
const SANDBOX_PARENT_DIR = fs.realpathSync(os.tmpdir());

const POSITIVE_FIXTURES: Record<string, string> = {
    'src/pos_exp.ts': [
        'export function routeTier(a: boolean, b: boolean, c: boolean): number {',
        '    return a ? 1 : b ? 2 : c ? 3 : 4;',
        '}',
        'export function checkAll(a: boolean, b: boolean, c: boolean, d: boolean, e: boolean, f: boolean): boolean {',
        '    return a && b && c && d && e && f;',
        '}',
        '',
    ].join('\n'),
    'src/pos_lin.ts': [
        'function stepOne(): number { return 1; }',
        'function stepTwo(): number { return 2; }',
        'export function packedCalls(): number {',
        '    const x = stepOne(); const y = stepTwo(); return x + y;',
        '}',
        'export function packedBranches(): number {',
        '    const first = stepOne(); const second = stepTwo(); return first - second;',
        '}',
        '',
    ].join('\n'),
    'src/pos_cal.ts': [
        'export function deepCallbacks(items: number[][]): void {',
        '    items.forEach((row) => {',
        '        row.map((cell) => {',
        '            [cell].filter((val) => {',
        '                return val > 0;',
        '            });',
        '        });',
        '    });',
        '}',
        '',
    ].join('\n'),
    'src/pos_den.ts': [
        'export function denseFormula(a: number, b: number, c: number, d: number): number {',
        '    return ((a + b) * (c - d) + (a << 2) ^ (b >> 1) + (c & 3) | (~d)) ? a + b : c - d;',
        '}',
        '',
    ].join('\n'),
    'src/clean_code.ts': [
        'export function addSafely(left: number, right: number): number {',
        '    return left + right;',
        '}',
        '',
    ].join('\n'),
};

const NEGATIVE_FIXTURES: Record<string, string> = {
    'src/neg_types.ts': 'export type UnionChoice = string | number | boolean | null | undefined;\n',
    'src/neg_optional.ts':
        'export function readNested(root: { a?: { b?: { c?: string } } }): string {\n    return root?.a?.b?.c ?? "fallback";\n}\n',
    'src/neg_for_loop.ts':
        'export function sumRange(limit: number): number {\n    let sum = 0;\n    for (let i = 0; i < limit; i++) { sum += i; }\n    return sum;\n}\n',
    'src/neg_single_ternary.ts':
        'export function pickLabel(active: boolean): string {\n    return active ? "on" : "off";\n}\n',
    'src/neg_comment_regex.ts': [
        '// a ? (b ? (c ? 1 : 2) : 3) : 4 && x && y && z && w && k;',
        'export const pattern = /a && b && c && d && e && f/;',
        'export const hint = "const a = 1; const b = 2; return a + b;";',
        '',
    ].join('\n'),
    'src/neg_switch.ts': [
        'export function mapCode(code: number): string {',
        '    switch (code) {',
        '        case 1: return "one";',
        '        case 2: return "two";',
        '        default: return "other";',
        '    }',
        '}',
        '',
    ].join('\n'),
    'src/neg_shallow_cb.ts':
        'export function doubleAll(nums: number[]): number[] {\n    return nums.map((n) => n * 2);\n}\n',
    'src/neg_multiline.ts': [
        'export function checkReadable(a: boolean, b: boolean, c: boolean, d: boolean, e: boolean): boolean {',
        '    const primary = a && b;',
        '    const secondary = c && d;',
        '    return primary && secondary && e;',
        '}',
        '',
    ].join('\n'),
};

async function runCompressionScan(): Promise<{
    sandboxDir: string;
    report: ScanReport;
    cmpIssues: Issue[];
}> {
    const sandboxDir = fs.mkdtempSync(path.join(SANDBOX_PARENT_DIR, 'ar-cmp-bounds-'));
    const allFiles = { ...POSITIVE_FIXTURES, ...NEGATIVE_FIXTURES };
    for (const [relPath, content] of Object.entries(allFiles)) {
        const fullPath = path.join(sandboxDir, relPath);
        fs.mkdirSync(path.dirname(fullPath), { recursive: true });
        fs.writeFileSync(fullPath, content, 'utf8');
    }
    const report = await distApi.scan({
        root: sandboxDir,
        include: ['src/**/*.ts'],
        analyzers: ['governance'],
        cache: false,
        daemon: 'off',
        workers: 1,
        logLevel: 'silent',
    });
    const cmpIssues = report.issues.filter((issue) => issue.rule.startsWith('CMP-'));
    return { sandboxDir, report, cmpIssues };
}

describe('Compression Bounds — Positive Detection & Uncertainty', () => {
    let sandboxDir = '';
    let scanReport: ScanReport;
    let cmpIssues: Issue[] = [];

    beforeAll(async () => {
        const outcome = await runCompressionScan();
        sandboxDir = outcome.sandboxDir;
        scanReport = outcome.report;
        cmpIssues = outcome.cmpIssues;
    });

    afterAll(() => {
        if (sandboxDir && path.resolve(sandboxDir).startsWith(SANDBOX_PARENT_DIR + path.sep)) {
            fs.rmSync(sandboxDir, { recursive: true, force: true });
        }
    });

    it('detects expected counts across CMP-EXP-001, CMP-LIN-001, CMP-CAL-001, and CMP-DEN-001', () => {
        const expHits = cmpIssues.filter((issue) => issue.rule === 'CMP-EXP-001');
        expect(expHits).toHaveLength(2);
        expect(expHits.some((issue) => issue.message.includes('nested ternary'))).toBe(true);
        expect(expHits.some((issue) => issue.message.includes('logical chain'))).toBe(true);

        expect(cmpIssues.filter((issue) => issue.rule === 'CMP-LIN-001')).toHaveLength(2);
        const calHits = cmpIssues.filter((issue) => issue.rule === 'CMP-CAL-001');
        expect(calHits).toHaveLength(1);
        expect(calHits[0].evidence?.requiresRuntime).not.toBe(true);
        expect(cmpIssues.filter((issue) => issue.rule === 'CMP-DEN-001')).toHaveLength(1);
        expect(
            cmpIssues.filter((issue) =>
                issue.location.file.replace(/\\/g, '/').endsWith('src/clean_code.ts'),
            ),
        ).toHaveLength(0);
    });

    it('reconciles summary uncertainty and keeps negative exemption corpus clean', () => {
        const uncertainty = scanReport.summary.uncertainty;
        expect(uncertainty).toBeDefined();
        const runtimeIssues = scanReport.issues.filter((issue) => issue.evidence?.requiresRuntime);
        expect(uncertainty!.requiresRuntimeCount).toBe(runtimeIssues.length);

        const withEvidence = scanReport.issues.filter(
            (issue) => typeof issue.evidence?.confidence === 'number',
        );
        if (withEvidence.length === 0) {
            expect(uncertainty!.averageConfidence).toBe(1);
        } else {
            expect(uncertainty!.averageConfidence).toBeGreaterThan(0);
            expect(uncertainty!.averageConfidence).toBeLessThanOrEqual(1);
        }

        expect(cmpIssues.length).toBeGreaterThanOrEqual(6);
        const negativeNames = new Set(Object.keys(NEGATIVE_FIXTURES));
        const negativeHits = cmpIssues.filter((issue) =>
            negativeNames.has(issue.location.file.replace(/\\/g, '/')),
        );
        expect(negativeHits).toEqual([]);
    });
});
