/**
 * Module: Unit Test — Compact Ledger Store & Trajectory Compaction
 * File Path: tests/unit/trajectory/compact-ledger.test.ts
 * Architecture Role: Verifies compact NDJSON record byte bounds (< 350 bytes), rolling active
 *   ledger persistence, ISO 8601 week resolution, weekly/lifetime aggregation, and lossless cold
 *   archival on rolling retention pruning.
 * Dependencies & Triggers: Consumes vitest, src/core/trajectory/compact-ledger-store, and
 *   src/core/trajectory/trajectory-compactor; executed via `vitest run`.
 * Responsibilities:
 *   1. Assert CompactTrajectoryRecord serialization stays strictly under 350 bytes (with/without vrf);
 *   2. Assert real temp-dir NDJSON append and chronological readRecentRecords;
 *   3. Assert ISO 8601 week calculation including year-boundary transitions;
 *   4. Assert compactLedger weekly/lifetime summary aggregation and disk persistence;
 *   5. Assert lossless cold archival when pruneActiveRuns truncates active-runs.ndjson.
 * Exit Semantics & Design Rationale: Isolated os.tmpdir() workspace cleaned up in finally.
 */

import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import {
    LEDGER_RECORD_LIMIT,
    appendTrajectoryRecord,
    formatCompactRecord,
    pruneActiveRuns,
    readArchivedRecords,
    readLifetimeSummary,
    readRecentRecords,
    serializeNdjsonLine,
} from '../../../src/core/trajectory/compact-ledger-store';
import type {
    ElocCounters,
    TrajectoryQualityMetrics,
} from '../../../src/core/trajectory/eloc-types';
import { compactLedger, getIsoWeekId } from '../../../src/core/trajectory/trajectory-compactor';

const SAMPLE_COUNTERS: ElocCounters = {
    processed: 15420,
    unique: 8200,
    changed: 120,
    semantic: 95,
    relocated: 15,
    cosmetic: 10,
    boilerplate: 0,
    added: 60,
    deleted: 60,
    modified: 60,
};

const SAMPLE_METRICS: TrajectoryQualityMetrics = {
    qed: 0.0526,
    reviewYield: 4.85,
    regressionDensity: 0,
    deltaQSemantic: 5.0,
    beforeScore: 82.0,
    afterScore: 87.0,
    scoreVector: [90.5, 88.0, 95.0, 84.5, 86.0, 91.0, 89.5, 80.0, 92.0, 94.0],
    dimensionDeltas: { maintainability: 5.0 },
    debtDelta: {
        addedDebtPoints: 0,
        resolvedDebtPoints: 12,
        netDebtCleared: 12,
        regressionFindingsCount: 0,
        regressionFindingIds: [],
    },
    gamingPenalty: 0,
};

const BASE_TIMESTAMP_MS = 1790840000000;

describe('Compact Ledger Store & Trajectory Compaction', () => {
    let tempLedgerDir = '';

    beforeEach(() => {
        tempLedgerDir = fs.mkdtempSync(path.join(os.tmpdir(), 'refactor-ledger-test-'));
    });

    afterEach(() => {
        if (tempLedgerDir) {
            fs.rmSync(tempLedgerDir, { recursive: true, force: true });
        }
    });

    it('serializes compact records strictly under the 350-byte NDJSON budget', () => {
        const baseRecord = formatCompactRecord({
            runId: 'run-test-001',
            revision: 'a1b2c3d4e5f6',
            module: 'sample-module-core',
            agent: 'gemini-antigravity',
            timestamp: BASE_TIMESTAMP_MS,
            counters: SAMPLE_COUNTERS,
            metrics: SAMPLE_METRICS,
            gatePass: true,
        });
        const baseLine = serializeNdjsonLine(baseRecord);
        expect(baseRecord.mod).toHaveLength(12);
        expect(Buffer.byteLength(baseLine, 'utf8')).toBeLessThan(LEDGER_RECORD_LIMIT);

        const vrfRecord = formatCompactRecord({
            runId: 'run-test-002',
            revision: 'b2c3d4e5f6a1',
            module: 'auto-refactor',
            agent: 'gemini-antigravity',
            timestamp: BASE_TIMESTAMP_MS + 100_000,
            counters: { ...SAMPLE_COUNTERS, semantic: 40, changed: 50 },
            metrics: { ...SAMPLE_METRICS, qed: 0.1, deltaQSemantic: 4.0, afterScore: 91.0 },
            gatePass: true,
            vrf: { k: 0.94, cr: 98.2, ci: 0.91, dm: 0.14, tau: 8.6 },
        });
        const vrfLine = serializeNdjsonLine(vrfRecord);
        expect(Buffer.byteLength(vrfLine, 'utf8')).toBeLessThan(LEDGER_RECORD_LIMIT);
    });

    it('computes ISO 8601 week identifiers accurately including year-boundary weeks', () => {
        const sampleWeek = getIsoWeekId(BASE_TIMESTAMP_MS);
        expect(sampleWeek).toMatch(/^20\d\d-W\d\d$/);
        expect(sampleWeek).toBe('2026-W40');

        expect(getIsoWeekId(Date.UTC(2025, 11, 29, 0, 0, 0))).toBe('2026-W01');
        expect(getIsoWeekId(Date.UTC(2026, 0, 1, 0, 0, 0))).toBe('2026-W01');
        expect(getIsoWeekId(Date.UTC(2020, 11, 31, 23, 59, 59))).toBe('2020-W53');
        expect(getIsoWeekId(Date.UTC(2021, 0, 1, 0, 0, 0))).toBe('2020-W53');
    });

    it('persists rolling NDJSON runs, compacts weekly/lifetime summaries, and losslessly archives pruned runs', async () => {
        const record1 = formatCompactRecord({
            runId: 'run-test-001',
            revision: 'a1b2c3d4e5f6',
            module: 'sample-module-core',
            agent: 'gemini-antigravity',
            timestamp: BASE_TIMESTAMP_MS,
            counters: SAMPLE_COUNTERS,
            metrics: SAMPLE_METRICS,
            gatePass: true,
        });
        const record2 = formatCompactRecord({
            runId: 'run-test-002',
            revision: 'b2c3d4e5f6a1',
            module: 'auto-refactor',
            agent: 'gemini-antigravity',
            timestamp: BASE_TIMESTAMP_MS + 100_000,
            counters: { ...SAMPLE_COUNTERS, semantic: 40, changed: 50 },
            metrics: { ...SAMPLE_METRICS, qed: 0.1, deltaQSemantic: 4.0, afterScore: 91.0 },
            gatePass: true,
            vrf: { k: 0.94, cr: 98.2, ci: 0.91, dm: 0.14, tau: 8.6 },
        });

        await appendTrajectoryRecord(tempLedgerDir, record1);
        await appendTrajectoryRecord(tempLedgerDir, record2);

        const loaded = await readRecentRecords(tempLedgerDir, 10);
        expect(loaded).toHaveLength(2);
        expect(loaded[0].id).toBe('run-test-001');
        expect(loaded[1].id).toBe('run-test-002');

        const weeklySummaries = await compactLedger(tempLedgerDir);
        expect(weeklySummaries).toHaveLength(1);

        const summary = weeklySummaries[0];
        expect(summary.weekId).toBe('2026-W40');
        expect(summary.totalRuns).toBe(2);
        expect(summary.eloc.semanticTotal).toBe(95 + 40);
        expect(summary.gatePassRate).toBe(100);
        expect(typeof summary.debt.densityYield).toBe('number');
        expect(typeof summary.qed.kMean).toBe('number');
        expect(summary.stability).toBeDefined();
        expect(summary.stability?.zeroRegressionRuns).toBe(2);
        expect(summary.stability?.zeroRegressionStreak).toBe(2);
        expect(summary.verification).toBeDefined();
        expect(summary.verification?.verifiedRuns).toBe(1);
        expect(summary.verification?.meanMutationKillRate).toBe(0.94);
        expect(summary.manifold).toBeDefined();
        expect(summary.manifold?.meanMahalanobisDistance).toBe(0.14);

        const weeklyFile = path.join(tempLedgerDir, 'weekly-summaries', '2026-W40.summary.json');
        expect(fs.existsSync(weeklyFile)).toBe(true);

        const lifetime = await readLifetimeSummary(tempLedgerDir);
        expect(lifetime).not.toBeNull();
        expect(lifetime?.totalRuns).toBe(2);
        expect(lifetime?.stability).toBeDefined();
        expect(lifetime?.verification).toBeDefined();

        const activeFile = path.join(tempLedgerDir, 'active-runs.ndjson');
        await pruneActiveRuns(activeFile, 1);

        const remainingActive = await readRecentRecords(tempLedgerDir, 10);
        expect(remainingActive).toHaveLength(1);
        expect(remainingActive[0].id).toBe('run-test-002');

        const archived = await readArchivedRecords(tempLedgerDir);
        expect(archived).toHaveLength(1);
        expect(archived[0].id).toBe('run-test-001');
    });
});
