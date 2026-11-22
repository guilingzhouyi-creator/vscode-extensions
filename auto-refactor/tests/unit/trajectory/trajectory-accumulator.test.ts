/**
 * Module: Unit Tests — Trajectory Accumulator & Progressive ELOC
 * File Path: tests/unit/trajectory/trajectory-accumulator.test.ts
 * Architecture Role: Verifies multi-run ELOC accumulation, AST block deduplication across
 *     unchanged revisions, debt/QED/verification metrics, and active NDJSON record bounds.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); exercises
 *     `TrajectoryAccumulator`, `readLifetimeSummary`, and `readRecentRecords` against real
 *     isolated `os.tmpdir()` ledgers.
 * Responsibilities:
 *     1. Assert baseline initialization sets `isFirstBaseline` and initial ELOC totals;
 *     2. Assert repeated identical scans accumulate `processedTotal` while keeping `uniqueTotal`;
 *     3. Assert new files, debt resolution, and verification metrics update QED and lifetime stats;
 *     4. Assert persisted `active-runs.ndjson` lines stay within the <= 350 byte ceiling.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` directories cleaned in
 *     `afterAll` with path-jail validation; never mutates repository workspace directories.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import {
    readLifetimeSummary,
    readRecentRecords,
} from '../../../src/core/trajectory/compact-ledger-store';
import { TrajectoryAccumulator } from '../../../src/core/trajectory/trajectory-accumulator';

const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

const BASE_SCANNED_FILES = [
    {
        filePath: 'src/core/math.ts',
        content: [
            'export function add(a: number, b: number): number {',
            '    return a + b;',
            '}',
            'export function subtract(a: number, b: number): number {',
            '    return a - b;',
            '}',
        ].join('\n'),
    },
    {
        filePath: 'src/core/utils.ts',
        content: [
            'export class Logger {',
            '    public log(msg: string): void {',
            '        console.log(msg);',
            '    }',
            '}',
        ].join('\n'),
    },
];

const EXPANDED_SCANNED_FILES = [
    ...BASE_SCANNED_FILES,
    {
        filePath: 'src/core/extra.ts',
        content: [
            'export function multiply(a: number, b: number): number {',
            '    return a * b;',
            '}',
        ].join('\n'),
    },
];

/** Create a tracked sandbox directory under the canonical OS temp root. */
function makeLedgerSandbox(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(SANDBOX_BASE, prefix));
    createdSandboxes.push(dir);
    return dir;
}

/** Seed three sequential audit runs (baseline, identical repeat, expanded+debt fix). */
async function runThreeAuditSequence(ledgerDir: string) {
    const accumulator = new TrajectoryAccumulator(ledgerDir);
    const baseline = await accumulator.recordAuditRun({
        runId: 'baseline-001',
        revision: 'abc1234',
        module: 'test-module',
        scannedFiles: BASE_SCANNED_FILES,
        beforeScore: 98.0,
        afterScore: 98.0,
    });
    const secondRun = await accumulator.recordAuditRun({
        runId: 'run-002',
        revision: 'def5678',
        module: 'test-module',
        scannedFiles: BASE_SCANNED_FILES,
        beforeScore: 98.0,
        afterScore: 99.0,
    });
    const thirdRun = await accumulator.recordAuditRun({
        runId: 'run-003',
        revision: 'ghi9012',
        module: 'test-module',
        scannedFiles: EXPANDED_SCANNED_FILES,
        beforeScore: 99.0,
        afterScore: 100.0,
        addedDebtPoints: 0,
        resolvedDebtPoints: 10,
        regressionFindingsCount: 0,
        verification: { k: 0.96, cr: 99.1, ci: 0.92, dm: 0.11, tau: 7.8 },
    });
    return { baseline, secondRun, thirdRun };
}

afterAll(() => {
    while (createdSandboxes.length > 0) {
        const dir = createdSandboxes.pop();
        if (!dir) continue;
        const resolved = path.resolve(dir);
        if (!resolved.startsWith(SANDBOX_BASE + path.sep)) continue;
        fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 3, retryDelay: 50 });
    }
});

describe('TrajectoryAccumulator ELOC accumulation and deduplication', () => {
    it('initializes baseline, deduplicates identical runs, and updates QED/debt yields', async () => {
        const { baseline, secondRun, thirdRun } = await runThreeAuditSequence(
            makeLedgerSandbox('ar-traj-acc-'),
        );

        expect(baseline.isFirstBaseline).toBe(true);
        expect(baseline.runEloc.processed).toBeGreaterThan(0);
        expect(baseline.runEloc.unique).toBeGreaterThan(0);
        expect(baseline.lifetimeSummary.totalRuns).toBe(1);
        expect(baseline.lifetimeSummary.eloc.processedTotal).toBe(baseline.runEloc.processed);

        expect(secondRun.isFirstBaseline).toBe(false);
        expect(secondRun.lifetimeSummary.totalRuns).toBe(2);
        expect(secondRun.lifetimeSummary.eloc.processedTotal).toBe(baseline.runEloc.processed * 2);
        expect(secondRun.lifetimeSummary.eloc.uniqueTotal).toBe(baseline.runEloc.unique);

        expect(thirdRun.lifetimeSummary.totalRuns).toBe(3);
        expect(thirdRun.lifetimeSummary.eloc.uniqueTotal).toBeGreaterThan(baseline.runEloc.unique);
        expect(thirdRun.qualityMetrics.qed).toBeGreaterThanOrEqual(0);
        expect(thirdRun.lifetimeSummary.debt.netYield).toBeGreaterThanOrEqual(0);
        expect(typeof thirdRun.lifetimeSummary.debt.densityYield).toBe('number');
        expect(typeof thirdRun.lifetimeSummary.qed.kMean).toBe('number');
    });
});

describe('TrajectoryAccumulator disk persistence and record byte budget', () => {
    it('persists lifetime summary, recent records, and <= 350 byte NDJSON records', async () => {
        const ledgerDir = makeLedgerSandbox('ar-traj-persist-');
        await runThreeAuditSequence(ledgerDir);

        const recentRecords = await readRecentRecords(ledgerDir);
        expect(recentRecords).toHaveLength(3);

        const lifetime = await readLifetimeSummary(ledgerDir);
        expect(lifetime).not.toBeNull();
        expect(lifetime?.totalRuns).toBe(3);
        expect(lifetime?.stability?.zeroRegressionRuns).toBe(3);
        expect(lifetime?.verification?.meanMutationKillRate).toBe(0.96);

        const ndjsonLines = fs
            .readFileSync(path.join(ledgerDir, 'active-runs.ndjson'), 'utf8')
            .trim()
            .split('\n');
        expect(ndjsonLines).toHaveLength(3);
        for (const line of ndjsonLines) {
            expect(Buffer.byteLength(line, 'utf8')).toBeLessThanOrEqual(350);
        }
    });
});
