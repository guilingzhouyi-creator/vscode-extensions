/**
 * Module: Unit Test — Native Rust vs TypeScript Diff Parity & Boundary Contract
 * File Path: tests/unit/core/native-histogram-parity.test.ts
 * Architecture Role: Locks down verified equivalence subsets and documented semantic
 *   divergences between Rust `computeHistogramDiff` (`ops-diff`) and TypeScript's
 *   normal diff entrypoints (`computeDetailedHunks`, `computeEditRangesWithOps`,
 *   `fastDiff`, `histogramDiff`), plus regression tests for fixed diff bugs.
 * Dependencies & Triggers: Consumes vitest, `src/core/diff/*`, and pre-built
 *   `crates/auto-refactor-core/index.node` via `fastNativeDiff`/`nativeCore`.
 * Responsibilities:
 *   1. Verify exact hunk parity on the aligned LF-only non-empty subset;
 *   2. Document and lock CRLF, trailing-newline, empty-input, lone-surrogate/UTF-16,
 *      Myers-vs-Histogram anchor divergence, and hunk-schema/contextLines differences;
 *   3. Regression-test TS `histogramDiff` small-bucket `startB` filtering and
 *      `myersDiffCore` degraded-fallback prefix offset alignment.
 * Exit Semantics & Design Rationale: Deterministic fixed-expectation suite; never
 *   modifies shared `.node` or `dist/` and asserts only verified contracts.
 */

import { describe, it, expect } from 'vitest';
import {
    computeDetailedHunks,
    computeEditRangesWithOps,
    computeLineStartsAndHashes,
    extractLinesOf,
    fastDiff,
    fastNativeDiff,
    histogramDiff,
    type DiffOp,
} from '../../../src/core/diff/edit-diff';
import { nativeHistogramDiff, type NativeDiffHunk } from '../../../src/core/native';
import { SMALL_BUCKET_NEW_LINES, SMALL_BUCKET_OLD_LINES } from './native-histogram-parity-fixtures';

function toNativeHunkShape(oldContent: string, newContent: string): NativeDiffHunk[] {
    return computeDetailedHunks(oldContent, newContent).map((hunk) => ({
        oldStart: hunk.oldSpan.startLine,
        oldLines: hunk.oldSpan.lineCount,
        newStart: hunk.newSpan.startLine,
        newLines: hunk.newSpan.lineCount,
        lines: hunk.lines.map((line) => {
            const prefix = line.type === 'insert' ? '+' : line.type === 'delete' ? '-' : ' ';
            return `${prefix}${line.content}`;
        }),
    }));
}

function reconstructNewLines(oldLines: string[], newLines: string[], ops: DiffOp[]): string[] {
    const out: string[] = [];
    for (const op of ops) {
        if (op.type === 'equal') {
            expect(oldLines[op.aIdx]).toBe(newLines[op.bIdx]);
            out.push(oldLines[op.aIdx]);
        } else if (op.type === 'equal_span') {
            const len = op.length ?? 1;
            for (let k = 0; k < len; k++) {
                expect(oldLines[op.aIdx + k]).toBe(newLines[op.bIdx + k]);
                out.push(oldLines[op.aIdx + k]);
            }
        } else if (op.type === 'insert') {
            out.push(newLines[op.bIdx]);
        }
    }
    return out;
}

describe('Native Rust ops-diff vs TypeScript Diff Parity & Boundary Contract', () => {
    describe('Aligned subset parity (LF-only, non-empty, matching trailing-newline model)', () => {
        it('matches fastNativeDiff, nativeHistogramDiff, and computeDetailedHunks on identical and simple edits', () => {
            expect(fastNativeDiff('', '')).toEqual([]);
            expect(fastNativeDiff('a\nb', 'a\nb')).toEqual([]);
            expect(computeDetailedHunks('a\nb', 'a\nb')).toEqual([]);

            const oldText = 'const a = 1;\nconst b = 2;\nconst c = 3;';
            const newText = 'const a = 1;\nconst b = 20;\nconst c = 3;';
            expect(fastNativeDiff(oldText, newText)).toEqual(toNativeHunkShape(oldText, newText));
            expect(nativeHistogramDiff(oldText, newText)).toEqual(fastNativeDiff(oldText, newText));
        });

        it('matches on valid multi-byte UTF-8 / CJK / astral emoji LF-only lines and separated hunks', () => {
            const oldUnicode = 'const tag = "😀";\nconst msg = "你好";\nconst tail = 1;';
            const newUnicode = 'const tag = "😀";\nconst msg = "你好，世界";\nconst tail = 1;';
            expect(fastNativeDiff(oldUnicode, newUnicode)).toEqual(
                toNativeHunkShape(oldUnicode, newUnicode),
            );

            const oldLines = [
                'HEAD_OLD',
                ...Array.from({ length: 10 }, (_, idx) => `filler_${idx}`),
                'TAIL_OLD',
            ];
            const newLines = [
                'HEAD_NEW',
                ...Array.from({ length: 10 }, (_, idx) => `filler_${idx}`),
                'TAIL_NEW',
            ];
            const oldJoined = oldLines.join('\n');
            const newJoined = newLines.join('\n');
            const nativeHunks = fastNativeDiff(oldJoined, newJoined);
            expect(nativeHunks).toHaveLength(2);
            expect(nativeHunks).toEqual(toNativeHunkShape(oldJoined, newJoined));
        });
    });

    describe('Verified semantic divergences (non-drop-in contract)', () => {
        it('diverges on CRLF vs LF: Rust strips CR while TS preserves CR as line content', () => {
            const crlf = 'alpha\r\nbeta\r\n';
            const lf = 'alpha\nbeta\n';
            expect(fastNativeDiff(crlf, lf)).toEqual([]);

            const tsHunks = toNativeHunkShape(crlf, lf);
            expect(tsHunks).toHaveLength(1);
            expect(tsHunks[0].lines).toEqual(['-alpha\r', '-beta\r', '+alpha', '+beta', ' ']);

            const crlfOld = 'a\r\nb\r\nc\r\n';
            const crlfNew = 'a\r\nB\r\nc\r\n';
            expect(fastNativeDiff(crlfOld, crlfNew)[0].lines).toEqual([' a', '-b', '+B', ' c']);
            expect(toNativeHunkShape(crlfOld, crlfNew)[0].lines).toEqual([
                ' a\r',
                '-b\r',
                '+B\r',
                ' c\r',
                ' ',
            ]);
        });

        it('diverges on trailing newline and empty-input line models', () => {
            // TS models 1 + count('\n') lines, so adding a trailing \n inserts an empty line.
            // Rust split_lines ignores trailing \n, returning [] even when inputs differ.
            expect(fastNativeDiff('a\nb', 'a\nb\n')).toEqual([]);
            const tsTrailing = toNativeHunkShape('a\nb', 'a\nb\n');
            expect(tsTrailing).toHaveLength(1);
            expect(tsTrailing[0]).toEqual({
                oldStart: 1,
                oldLines: 2,
                newStart: 1,
                newLines: 3,
                lines: [' a', ' b', '+'],
            });

            // Empty string is 0 lines in Rust vs 1 empty line [""] in TS.
            expect(fastNativeDiff('', 'x\ny')).toEqual([
                { oldStart: 1, oldLines: 0, newStart: 1, newLines: 2, lines: ['+x', '+y'] },
            ]);
            expect(toNativeHunkShape('', 'x\ny')).toEqual([
                { oldStart: 1, oldLines: 1, newStart: 1, newLines: 2, lines: ['-', '+x', '+y'] },
            ]);
        });

        it('diverges on lone UTF-16 surrogates and provides UTF-16 byte offsets only in TS EditRange', () => {
            const oldLone = 'const s = "\uD800";\n';
            const newLone = 'const s = "\uD801";\n';
            // N-API UTF-8 transcoding collapses distinct lone surrogates to U+FFFD.
            expect(fastNativeDiff(oldLone, newLone)).toEqual([]);
            const tsLone = toNativeHunkShape(oldLone, newLone);
            expect(tsLone).toHaveLength(1);
            expect(tsLone[0].lines).toEqual([`-const s = "\uD800";`, `+const s = "\uD801";`, ' ']);

            // Surrogate pair "😀" occupies 2 UTF-16 code units; EditRange tracks UTF-16 offsets.
            const oldEmoji = 'const tag = "😀";\nconst v = 1;';
            const newEmoji = 'const tag = "😀";\nconst v = 2;';
            const { edits } = computeEditRangesWithOps(oldEmoji, newEmoji);
            expect(edits).toHaveLength(1);
            expect(edits[0].startLine).toBe(2);
            expect(edits[0].startByte).toBe('const tag = "😀";\n'.length);
        });

        it('diverges on duplicate lines + rare anchor when TS normal path uses Myers (<= 1500 mid lines)', () => {
            const braces = Array.from({ length: 40 }, (_, i) => (i % 2 === 0 ? '  {' : '  }'));
            const oldText = ['fn a() {', ...braces, '  return 1;', '}'].join('\n');
            const newText = ['fn b() {', '  return 1;', ...braces, '}'].join('\n');

            // Normal TS path (fastDiff -> myersDiffCore) aligns the 40 braces -> 2 localized hunks.
            const tsMyersHunks = toNativeHunkShape(oldText, newText);
            expect(tsMyersHunks).toHaveLength(2);

            // Rust computeHistogramDiff (like TS histogramDiff) anchors on unique `return 1;` -> 1 hunk.
            const rustHunks = fastNativeDiff(oldText, newText);
            expect(rustHunks).toHaveLength(1);
            expect(rustHunks[0].oldLines).toBe(43);
            expect(rustHunks[0].newLines).toBe(43);
        });

        it('diverges on hunk schema and configurable contextLines', () => {
            const lines = Array.from({ length: 12 }, (_, i) => `line_${i}`);
            const mod = lines.map((l, i) => (i === 6 ? 'line_6_changed' : l));
            const oldText = lines.join('\n');
            const newText = mod.join('\n');

            const tsCtx1 = computeDetailedHunks(oldText, newText, { contextLines: 1 });
            expect(tsCtx1).toHaveLength(1);
            expect(tsCtx1[0].lines).toHaveLength(4); // 1 before + delete + insert + 1 after
            expect(tsCtx1[0].header).toBe('@@ -6,3 +6,3 @@');

            const rustCtx3 = fastNativeDiff(oldText, newText);
            expect(rustCtx3).toHaveLength(1);
            expect(rustCtx3[0].lines).toHaveLength(8); // hardcoded context = 3
        });
    });

    describe('TypeScript histogramDiff & degraded Myers regression guards', () => {
        it('respects span startB when target hash bucket length <= 8 (70-line minimal reproducer)', () => {
            const oldLines = [
                ...Array.from({ length: 35 }, (_, i) => `old_${i}`),
                'ANCHOR',
                ...Array.from({ length: 34 }, (_, i) => (i === 16 ? 'DUP' : `old_r_${i}`)),
            ];
            const newLines = [
                ...Array.from({ length: 35 }, (_, i) => (i === 5 ? 'DUP' : `new_${i}`)),
                'ANCHOR',
                ...Array.from({ length: 34 }, (_, i) => (i === 9 ? 'DUP' : `new_r_${i}`)),
            ];
            const oldJoined = oldLines.join('\n');
            const newJoined = newLines.join('\n');
            const oldIdx = computeLineStartsAndHashes(oldJoined);
            const newIdx = computeLineStartsAndHashes(newJoined);
            const ops = histogramDiff(oldLines, newLines, oldIdx.hashes, newIdx.hashes);
            expect(reconstructNewLines(oldLines, newLines, ops)).toEqual(newLines);
        });

        it('reconstructs deterministic seed-42 76x118 duplicate-line fixture via TS histogramDiff', () => {
            const oldLines = [...SMALL_BUCKET_OLD_LINES];
            const newLines = [...SMALL_BUCKET_NEW_LINES];
            const oi = computeLineStartsAndHashes(oldLines.join('\n'));
            const ni = computeLineStartsAndHashes(newLines.join('\n'));
            const ops = histogramDiff(oldLines, newLines, oi.hashes, ni.hashes);
            expect(reconstructNewLines(oldLines, newLines, ops)).toEqual(newLines);
        });

        it('offsets midOps by prefix when fastDiff degrades to histogramDiff (>1000 mid lines)', () => {
            const pref = Array.from({ length: 10 }, (_, i) => `pref_${i}`);
            const midA = Array.from({ length: 600 }, (_, i) => `old_${i}`);
            const midB = Array.from({ length: 600 }, (_, i) => `new_${i}`);
            const oldLines = [...pref, ...midA];
            const newLines = [...pref, ...midB];
            const oldJoined = oldLines.join('\n');
            const newJoined = newLines.join('\n');

            const oi = computeLineStartsAndHashes(oldJoined);
            const ni = computeLineStartsAndHashes(newJoined);
            const ops = fastDiff(
                extractLinesOf(oldJoined, oi.starts),
                extractLinesOf(newJoined, ni.starts),
                oi.hashes,
                ni.hashes,
            );
            expect(reconstructNewLines(oldLines, newLines, ops)).toEqual(newLines);

            const hunks = computeDetailedHunks(oldJoined, newJoined);
            expect(hunks).toHaveLength(1);
            expect(hunks[0].oldSpan).toEqual({ startLine: 8, lineCount: 603 });
            expect(hunks[0].newSpan).toEqual({ startLine: 8, lineCount: 603 });
            expect(hunks[0].lines[3]).toEqual({
                type: 'delete',
                lineNoOld: 11,
                content: 'old_0',
            });
        });
    });
});
