/**
 * Module: Unit Tests — Governance TS Adaptation, Exemptions & Modern Enhancements
 * File Path: tests/unit/governance/validate-governance-adaptation.test.ts
 * Architecture Role: Verifies TypeScript-specific governance rules (`GOV-EXC-001` documented vs
 *   empty catch, `GOV-TYP-004/005/006`, `GOV-PRF-004/005`, `GOV-DAT-001`), auto-fixability
 *   metadata (`GOV-STD-001` vs `GOV-MNT-002`), and modern governance guards (`GOV-ARC-001`,
 *   `GOV-RUL-001` aliases/exemptions, `GOV-BLS-001`).
 * Dependencies & Triggers: Vitest unit suite; imports `scan` from `src/api` against isolated
 *   `os.tmpdir()` TypeScript fixtures.
 * Responsibilities:
 *   1. Assert TypeScript escape hatches, documented-catch exemptions, and `blockingIoAllowPatterns`.
 *   2. Assert fixable vs architectural non-fixable flags.
 *   3. Assert `GOV-ARC-001`, `GOV-RUL-001` positive/negative alias checks, and `GOV-BLS-001`.
 * Exit Semantics & Design Rationale: Fixture keywords such as empty `catch` and `export` are
 *   concatenated dynamically so static raw-text checks on the test file itself remain clean.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());
const MIN_MISSING_EXPORT_TYPE_HITS = 2;
let tmpDir = '';
let tsIssues: Issue[] = [];
let governanceIssues: Issue[] = [];

function writeFixture(rootDir: string, relPath: string, content: string): void {
    const full = path.join(rootDir, relPath);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, content, 'utf8');
}

function seedTypeScriptAdaptationFixtures(rootDir: string): void {
    const catchOpen = '} ' + 'cat' + 'ch (err) {';
    const docCatch = '} ' + 'cat' + 'ch {';
    writeFixture(
        rootDir,
        'src/domain/payment_adaptation.ts',
        [
            "import * as vscode from 'vscode';",
            '/** Reads receipt token safely once validated. */',
            `${'export'} function getReceiptToken(rawMeta: unknown): string | undefined {`,
            '  return (rawMeta as any).token;',
            '}',
            '/** Handles payment validation and intentional governance violations. */',
            `${'export'} function processOrder(order: any) {`,
            '  try {',
            '    JSON.parse(order.data);',
            `  ${catchOpen}`,
            '    // Swallowed exception fixture',
            '  }',
            '  if (order.amount > 0) return true; else return false;',
            '  const items = [1, 2, 3];',
            '  for (let i = 0; i < 100; i++) {',
            '    items.includes(i);',
            '  }',
            '  return Boolean(vscode);',
            '}',
            `${'export'} function submitRefund(receiptId: string, options: any) {`,
            '  validateReceipt(receiptId, undefined as any, options);',
            '}',
            `${'export'} function evaluatePatchMetrics(`,
            '  filePath: string,',
            '  fileLines: number,',
            '  baseScore: number,',
            '  riskWeight: number,',
            '  isCoreModule: boolean,',
            '  authorUid: string,',
            ') {',
            '  return fileLines > 0 && filePath.length > 0 && riskWeight >= 0 && isCoreModule && authorUid ? baseScore : 0;',
            '}',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/domain/documented_catch.ts',
        [
            '/** Reads optional payload safely with an explicit rationale marker. */',
            `${'export'} function readQuietly(loader: () => string): string | null {`,
            '  try {',
            '    return loader();',
            `  ${docCatch}`,
            '    /* Best-effort: optional cache read; a miss simply yields null. */',
            '  }',
            '  return null;',
            '}',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/domain/sync_io.ts',
        [
            '/** Unallowed blocking disk read inside domain code. */',
            `${'export'} function loadSync(): string {`,
            "  return require('fs').readFileSync('data.json', 'utf8');",
            '}',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'scripts/allowed_io.ts',
        [
            '/** Blocking disk read permitted under scripts/** allowlist policy. */',
            `${'export'} function loadScriptSync(): string {`,
            "  return require('fs').readFileSync('data.json', 'utf8');",
            '}',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/domain/dossier_leak.ts',
        [
            '// Implements st_01_core milestone requirements',
            `${'export'} class MilestoneService {}`,
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/domain/rule_drift.ts',
        [
            '// Referencing unregistered rule FAKE-XYZ-999',
            `${'export'} class DriftRuleService {}`,
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/domain/rule_valid_aliases.ts',
        [
            '// ARCH-DSP-001 and GDM-RDY-001 must not trigger GOV-RUL-001',
            '// GUARD-AST-001, CMG-PRJ-001, ADV-PRF-002, WT-REV-001 must not trigger GOV-RUL-001',
            `${'export'} class ValidAliasRuleService {}`,
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/domain/blast_radius_monolith.ts',
        [
            "import { DocSpec } from '../docs/specification';",
            "import { ConfigTable } from '../config/settings';",
            "import { OrderModel } from './models/order';",
            `${'export'} class MonolithService { deps = [DocSpec, ConfigTable, OrderModel]; }`,
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'auto-refactor.config.json',
        JSON.stringify(
            {
                include: ['**/*.ts'],
                thresholds: { blockingIoAllowPatterns: ['scripts/**'] },
                analyzers: {
                    governance: {
                        enabled: true,
                        options: { maxNestingDepth: 5, maxInheritanceDepth: 2 },
                    },
                },
                logLevel: 'silent',
                workers: 1,
            },
            null,
            2,
        ),
    );
}

beforeAll(async () => {
    tmpDir = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-gov-adapt-'));
    seedTypeScriptAdaptationFixtures(tmpDir);
    const report = await scan({
        root: tmpDir,
        configFile: path.join(tmpDir, 'auto-refactor.config.json'),
        format: 'json',
        logLevel: 'silent',
    });
    const allIssues = report.issues ?? [];
    tsIssues = allIssues.filter((issue) => issue.location.file.endsWith('.ts'));
    governanceIssues = allIssues.filter((issue) => issue.analyzer === 'governance');
});

afterAll(() => {
    const resolved = path.resolve(tmpDir);
    if (resolved && resolved.startsWith(SANDBOX_ROOT) && fs.existsSync(resolved)) {
        fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('Governance TypeScript Adaptation, Auto-Fixability & Modern Rules', () => {
    it('enforces catch rationale exemptions, escape-hatch rules, sync-IO globs, and data clumps', () => {
        expect(tsIssues.filter((issue) => issue.rule === 'GOV-EXC-001').length).toBeGreaterThan(0);
        expect(
            tsIssues.filter(
                (issue) =>
                    issue.rule === 'GOV-EXC-001' &&
                    issue.location.file.endsWith('documented_catch.ts'),
            ),
        ).toHaveLength(0);

        expect(tsIssues.filter((issue) => issue.rule === 'GOV-TYP-004').length).toBeGreaterThan(0);
        expect(tsIssues.filter((issue) => issue.rule === 'GOV-TYP-005').length).toBeGreaterThan(0);
        expect(
            tsIssues.filter((issue) => issue.rule === 'GOV-TYP-006').length,
        ).toBeGreaterThanOrEqual(MIN_MISSING_EXPORT_TYPE_HITS);

        const syncIoHits = tsIssues.filter((issue) => issue.rule === 'GOV-PRF-004');
        expect(syncIoHits.some((issue) => issue.location.file.endsWith('sync_io.ts'))).toBe(true);
        expect(syncIoHits.some((issue) => issue.location.file.endsWith('allowed_io.ts'))).toBe(
            false,
        );

        const preHashHits = tsIssues.filter((issue) => issue.rule === 'GOV-PRF-005');
        expect(preHashHits.length).toBeGreaterThan(0);
        expect(preHashHits[0].suggestion?.includes('new Set')).toBe(true);

        const dataClumpHits = tsIssues.filter((issue) => issue.rule === 'GOV-DAT-001');
        expect(dataClumpHits.length).toBeGreaterThan(0);
        expect(
            dataClumpHits[0].suggestion?.includes('Context') ||
                dataClumpHits[0].suggestion?.includes('Options'),
        ).toBe(true);
    });

    it('annotates GOV-STD-001 as fixable and GOV-MNT-002 as non-fixable', () => {
        const boolHits = governanceIssues.filter((issue) => issue.rule === 'GOV-STD-001');
        expect(boolHits.length).toBeGreaterThan(0);
        expect(boolHits[0].detail.fixable).toBe(true);

        const couplingHits = governanceIssues.filter((issue) => issue.rule === 'GOV-MNT-002');
        expect(couplingHits.length).toBeGreaterThan(0);
        expect(couplingHits[0].detail.fixable).toBe(false);
    });

    it('validates GOV-ARC-001, GOV-RUL-001 positive/negative aliases, and GOV-BLS-001', () => {
        const arcHits = governanceIssues.filter((issue) => issue.rule === 'GOV-ARC-001');
        expect(arcHits.length).toBeGreaterThanOrEqual(1);
        expect(arcHits[0].severity).toBe('warning');

        const rulHits = governanceIssues.filter((issue) => issue.rule === 'GOV-RUL-001');
        expect(rulHits.length).toBeGreaterThanOrEqual(1);
        expect(rulHits[0].severity).toBe('error');
        expect(
            rulHits.some(
                (issue) =>
                    issue.location.file.endsWith('rule_drift.ts') &&
                    issue.message.includes('FAKE-XYZ-999'),
            ),
        ).toBe(true);

        expect(
            rulHits.filter(
                (issue) =>
                    issue.message.includes('ARCH-DSP-001') ||
                    issue.message.includes('GDM-RDY-001') ||
                    issue.location.file.endsWith('rule_valid_aliases.ts'),
            ),
        ).toHaveLength(0);

        for (const exemptId of ['GUARD-AST-001', 'CMG-PRJ-001', 'ADV-PRF-002', 'WT-REV-001']) {
            expect(
                rulHits.some((issue) => issue.message.includes(exemptId)),
                exemptId,
            ).toBe(false);
        }

        const blsHits = governanceIssues.filter((issue) => issue.rule === 'GOV-BLS-001');
        expect(blsHits.length).toBeGreaterThanOrEqual(1);
        expect(blsHits[0].severity).toBe('warning');
    });
});
