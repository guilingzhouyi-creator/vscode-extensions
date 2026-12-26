/**
 * Module: Unit Test — Diff Fallback & Delta Consistency (D4–D6)
 * File Path: tests/unit/diff/diff-fallback-delta.test.ts
 * Architecture Role: Verifies `scanDiff` fail-safe fallback paths (out-of-bounds edit ranges,
 *   disk content mismatch) against the cold `scan()` oracle, and verifies `scanDiffDelta`
 *   emits a strict, order-preserving subset of `scanDiff`.
 * Dependencies & Triggers: Consumes vitest and `./diff-equivalence-helpers`; executed via
 *   `vitest run` or `npm run validate-diff`.
 * Responsibilities:
 *   1. Assert D4 out-of-bounds fallback (`rangesFallback >= 1`) matches cold oracle;
 *   2. Assert D5 disk-content mismatch fallback (`diffFull >= 1`) matches cold oracle;
 *   3. Assert D6 `scanDiffDelta` emits exact issue/metric subset in preserved order.
 * Exit Semantics & Design Rationale: Isolated `os.tmpdir()` corpus cleaned up in `afterEach`.
 */

import * as fs from 'fs';
import * as path from 'path';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import {
    FILE_BIG,
    buildBigBaselineContent,
    diffApi,
    applyIncrementalEnv,
    makeScanOptions,
    normalizeReport,
    removeOwnedDir,
    setupCorpusWorkspace,
} from './diff-equivalence-helpers';

const { scan, scanDiff, scanDiffDelta } = diffApi;
const OUT_OF_BOUNDS_BYTE_OFFSET = 999999;

describe('Diff Fallback & Delta Consistency (D4–D6)', () => {
    const baseContent = buildBigBaselineContent();
    let restoreEnv: (() => void) | undefined;
    let corpusDir = '';

    beforeAll(() => {
        restoreEnv = applyIncrementalEnv();
    });

    afterAll(() => {
        restoreEnv?.();
    });

    beforeEach(() => {
        corpusDir = setupCorpusWorkspace('ar-diff-fallback-', baseContent);
    });

    afterEach(() => {
        removeOwnedDir(corpusDir, 'ar-diff-fallback-');
        corpusDir = '';
    });

    it('D4: falls back to full scan on out-of-bounds edit ranges and matches cold oracle', async () => {
        const editedContent = baseContent.replaceAll(
            '  const LIMIT1 = 101;',
            '  const LIMIT1 = 555;',
        );
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), editedContent, 'utf8');
        const coldReport = await scan(makeScanOptions(corpusDir));
        const badEditRanges = [
            {
                startLine: 1,
                oldEndLine: 1,
                newEndLine: 1,
                startByte: 0,
                oldEndByte: OUT_OF_BOUNDS_BYTE_OFFSET,
                newEndByte: OUT_OF_BOUNDS_BYTE_OFFSET,
            },
        ];
        const diffResult = await scanDiff(
            [
                {
                    kind: 'ranges',
                    filePath: FILE_BIG,
                    newContent: editedContent,
                    editRanges: badEditRanges,
                },
            ],
            makeScanOptions(corpusDir),
        );
        expect(diffResult.stats.rangesFallback).toBeGreaterThanOrEqual(1);
        expect(normalizeReport(diffResult.report)).toBe(normalizeReport(coldReport));
    });

    it('D5: falls back to full scan on disk content mismatch and matches cold oracle', async () => {
        const editedContent = baseContent.replaceAll(
            '  const LIMIT0 = 100;',
            '  const LIMIT0 = 888;',
        );
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), editedContent, 'utf8');
        const coldReport = await scan(makeScanOptions(corpusDir));
        const diffResult = await scanDiff(
            [
                {
                    kind: 'full',
                    filePath: FILE_BIG,
                    oldContent: baseContent,
                    newContent: baseContent,
                },
            ],
            makeScanOptions(corpusDir),
        );
        expect(diffResult.stats.diffFull).toBeGreaterThanOrEqual(1);
        expect(normalizeReport(diffResult.report)).toBe(normalizeReport(coldReport));
    });

    it('D6: scanDiffDelta emits strict subset and preserved order relative to scanDiff', async () => {
        const editedContent = baseContent.replaceAll(
            '  const LIMIT0 = 100;',
            '  const LIMIT0 = 777;',
        );
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), editedContent, 'utf8');
        const diffs = [
            {
                kind: 'full' as const,
                filePath: FILE_BIG,
                oldContent: baseContent,
                newContent: editedContent,
            },
        ];
        const fullResult = await scanDiff(diffs, makeScanOptions(corpusDir));
        const deltaResult = await scanDiffDelta(diffs, makeScanOptions(corpusDir));

        const fullIssuesById = new Map(fullResult.report.issues.map((issue) => [issue.id, issue]));
        for (const deltaIssue of deltaResult.report.issues) {
            expect(JSON.stringify(deltaIssue)).toBe(
                JSON.stringify(fullIssuesById.get(deltaIssue.id)),
            );
        }
        const fullMetricStrings = new Set(
            (fullResult.report.fileMetrics ?? []).map((metric) => JSON.stringify(metric)),
        );
        for (const deltaMetric of deltaResult.report.fileMetrics ?? []) {
            expect(fullMetricStrings.has(JSON.stringify(deltaMetric))).toBe(true);
        }
        const deltaIds = deltaResult.report.issues.map((issue) => issue.id);
        const deltaIdSet = new Set(deltaIds);
        const fullOrderIds = fullResult.report.issues
            .filter((issue) => deltaIdSet.has(issue.id))
            .map((issue) => issue.id);
        expect(deltaIds).toEqual(fullOrderIds);
        expect(deltaResult.report.fileMetrics).toHaveLength(1);
        expect(deltaResult.report.summary.filesScanned).toBe(
            deltaResult.report.fileMetrics?.length,
        );
    });
});
