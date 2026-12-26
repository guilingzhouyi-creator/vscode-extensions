/**
 * Module: Unit Test — Diff Interface Equivalence Oracle (D1–D3)
 * File Path: tests/unit/diff/diff-equivalence.test.ts
 * Architecture Role: Differential oracle verifying that `scanDiff` full, range-based, and
 *   multi-file incremental scans match the cold `scan()` oracle byte-for-byte.
 * Dependencies & Triggers: Consumes vitest and `./diff-equivalence-helpers`; executed via
 *   `vitest run` or `npm run validate-diff`.
 * Responsibilities:
 *   1. Assert D1 full single-line edit matches normalized cold `scan()` report;
 *   2. Assert D2 range-based edit (`computeEditRanges`) matches cold oracle with `rangesProvided=1`;
 *   3. Assert D3 concurrent multi-file edit matches cold oracle with `diffFiles=2, diffIgnored=0`.
 * Exit Semantics & Design Rationale: Each test uses its own isolated `os.tmpdir()` corpus
 *   directory cleaned up in `afterEach`; restores `AR_INCREMENTAL` env vars in `afterAll`.
 */

import * as fs from 'fs';
import * as path from 'path';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import {
    FILE_BIG,
    FILE_SMALL,
    SMALL_BASELINE,
    buildBigBaselineContent,
    computeEditRanges,
    diffApi,
    applyIncrementalEnv,
    makeScanOptions,
    normalizeReport,
    removeOwnedDir,
    setupCorpusWorkspace,
} from './diff-equivalence-helpers';

const { scan, scanDiff } = diffApi;

describe('Diff Interface Equivalence Oracle (D1–D3)', () => {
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
        corpusDir = setupCorpusWorkspace('ar-diff-oracle-', baseContent);
    });

    afterEach(() => {
        removeOwnedDir(corpusDir, 'ar-diff-oracle-');
        corpusDir = '';
    });

    it('D1: matches cold oracle on full single-line edit', async () => {
        const editedContent = baseContent.replaceAll(
            '  const LIMIT0 = 100;',
            '  const LIMIT0 = 777;',
        );
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), editedContent, 'utf8');
        const coldReport = await scan(makeScanOptions(corpusDir));
        const diffResult = await scanDiff(
            [
                {
                    kind: 'full',
                    filePath: FILE_BIG,
                    oldContent: baseContent,
                    newContent: editedContent,
                },
            ],
            makeScanOptions(corpusDir),
        );
        expect(normalizeReport(diffResult.report)).toBe(normalizeReport(coldReport));
        expect(diffResult.stats.diffFiles).toBe(1);
    });

    it('D2: matches cold oracle on range-based single-line edit', async () => {
        const editedContent = baseContent.replaceAll(
            '  if (x < -50) return -100;',
            '  if (x < -50) return -999;',
        );
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), editedContent, 'utf8');
        const coldReport = await scan(makeScanOptions(corpusDir));
        const editRanges = computeEditRanges(baseContent, editedContent) as Array<{
            startLine: number;
            oldEndLine: number;
            newEndLine: number;
            startByte: number;
            oldEndByte: number;
            newEndByte: number;
        }>;
        const diffResult = await scanDiff(
            [{ kind: 'ranges', filePath: FILE_BIG, newContent: editedContent, editRanges }],
            makeScanOptions(corpusDir),
        );
        expect(normalizeReport(diffResult.report)).toBe(normalizeReport(coldReport));
        expect(diffResult.stats.rangesProvided).toBe(1);
    });

    it('D3: matches cold oracle on concurrent multi-file edits', async () => {
        const bigEdited = baseContent.replaceAll('  return x + 100;', '  return x + 424242;');
        const smallEdited = "export const A = 42;\nexport const B = 'changed exported string';\n";
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), bigEdited, 'utf8');
        fs.writeFileSync(path.join(corpusDir, FILE_SMALL), smallEdited, 'utf8');
        const coldReport = await scan(makeScanOptions(corpusDir));
        const diffResult = await scanDiff(
            [
                {
                    kind: 'full',
                    filePath: FILE_BIG,
                    oldContent: baseContent,
                    newContent: bigEdited,
                },
                {
                    kind: 'full',
                    filePath: FILE_SMALL,
                    oldContent: SMALL_BASELINE,
                    newContent: smallEdited,
                },
            ],
            makeScanOptions(corpusDir),
        );
        expect(normalizeReport(diffResult.report)).toBe(normalizeReport(coldReport));
        expect(diffResult.stats.diffFiles).toBe(2);
        expect(diffResult.stats.diffIgnored).toBe(0);
    });
});
