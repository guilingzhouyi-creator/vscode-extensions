/**
 * Module: Unit Test — Praxis Foundation & High-Performance Diff Suite
 * File Path: tests/unit/praxis/praxis-foundation.test.ts
 * Architecture Role: Verifies the Praxis diff, ring-buffer eviction, async diff streaming,
 *   SPI hooks, and atomic hunk / TaskCard rollback primitives exported from `src/api`.
 * Dependencies & Triggers: Vitest; imports `src/api` functions and classes.
 * Responsibilities:
 *   1. Assert FNV-1a / `hashLines` stability and Myers diff edit op counts;
 *   2. Assert `computeDetailedHunks` headers/lines and `CircularDiffBuffer` R4 eviction;
 *   3. Assert `createDefaultPraxisHooks` L3A escalation and `scanDiffStream` event lifecycle;
 *   4. Assert `revertDiffHunk`, `revertTaskCard`, and `PraxisRollbackEngine.checkMergeGate`.
 * Exit Semantics & Design Rationale: Pure in-memory unit checks without disk mutations.
 */

import { expect, test } from 'vitest';
import {
    CircularDiffBuffer,
    PraxisRollbackEngine,
    computeDetailedHunks,
    createDefaultPraxisHooks,
    fnv1a32,
    hashLines,
    myersDiff,
    revertDiffHunk,
    revertTaskCard,
    scanDiffStream,
    type ReviewDiffHunk,
} from '../../../src/api';

function makeDummyHunk(id: number): ReviewDiffHunk {
    return {
        hunkId: `hunk-${id}`,
        header: `@@ -${id},1 +${id},1 @@`,
        oldSpan: { startLine: id, lineCount: 1 },
        newSpan: { startLine: id, lineCount: 1 },
        lines: [{ type: 'insert', lineNoNew: id, content: `new content ${id}` }],
    };
}

interface EvictionCapture {
    evictedPayload: Uint8Array | null;
    archiveId: string | null;
}

function createTestRingBuffer(capture: EvictionCapture): CircularDiffBuffer {
    const appendDiffChunk = (): void => {};
    const flushPeriodicSnapshot = (): void => {};
    const evictToR4Archive = (payload: Uint8Array): { archiveId: string } => {
        capture.evictedPayload = payload;
        return { archiveId: 'r4-test-archive-001' };
    };
    const onEvictToR4 = (_payload: Uint8Array, id: string): void => {
        capture.archiveId = id;
    };
    return new CircularDiffBuffer({
        capacity: 3,
        flushIntervalMs: 0,
        storageAdapter: { appendDiffChunk, flushPeriodicSnapshot, evictToR4Archive },
        onEvictToR4,
    });
}

test('computes FNV-1a hashes, hashLines, Myers ops, and detailed ReviewDiffHunks', () => {
    const lineA = 'function calculateTotal(items) {';
    const lineC = 'function calculateTotal(records) {';
    expect(fnv1a32(lineA)).toBe(fnv1a32(lineA));
    expect(fnv1a32(lineA)).not.toBe(fnv1a32(lineC));

    const linesA = ['const a = 1;', 'const b = 2;', 'const c = 3;'];
    const linesB = ['const a = 1;', 'const b = 20;', 'const c = 3;', 'const d = 4;'];
    expect(hashLines(linesA)).toHaveLength(3);
    expect(hashLines(linesB)).toHaveLength(4);

    const ops = myersDiff(linesA, linesB);
    expect(ops.length).toBeGreaterThan(0);
    expect(ops.filter((diffOp) => diffOp.type === 'delete')).toHaveLength(1);
    expect(ops.filter((diffOp) => diffOp.type === 'insert')).toHaveLength(2);

    const hunks = computeDetailedHunks(
        'line1\nline2\nline3\nline4\nline5',
        'line1\nline2_mod\nline3\nline4\nline5_mod',
        { contextLines: 1 },
    );
    expect(hunks.length).toBeGreaterThanOrEqual(1);
    expect(hunks[0].header.startsWith('@@')).toBe(true);
    expect(hunks[0].lines.length).toBeGreaterThan(0);
});

test('enforces CircularDiffBuffer capacity, R4 Uint8Array eviction, and SPI L3A escalation', async () => {
    const capture: EvictionCapture = { evictedPayload: null, archiveId: null };
    const ring = createTestRingBuffer(capture);
    try {
        ring.push(makeDummyHunk(1));
        ring.push(makeDummyHunk(2));
        ring.push(makeDummyHunk(3));
        expect(ring.size()).toBe(3);

        ring.push(makeDummyHunk(4));
        expect(ring.size()).toBe(3);
        expect(capture.evictedPayload).toBeInstanceOf(Uint8Array);
        expect(capture.archiveId).toBe('r4-test-archive-001');
        expect(ring.toArray().map((item) => item.hunkId)).toEqual(['hunk-2', 'hunk-3', 'hunk-4']);
    } finally {
        ring.dispose();
    }

    const hooks = createDefaultPraxisHooks();
    const majorHunk: ReviewDiffHunk = {
        hunkId: 'hunk-threshold-test',
        header: '@@ -1,5 +1,150 @@',
        oldSpan: { startLine: 1, lineCount: 5 },
        newSpan: { startLine: 1, lineCount: 150 },
        lines: Array.from({ length: 120 }, (_, i) => ({
            type: 'insert',
            lineNoNew: i + 1,
            content: `inserted line ${i + 1}`,
        })),
    };
    if (!hooks.contextEnricher || !hooks.thresholdPolicy) {
        throw new Error(
            'createDefaultPraxisHooks must provide contextEnricher and thresholdPolicy',
        );
    }
    const enriched = await hooks.contextEnricher.enrichHunk('test.ts', majorHunk);
    const verdict = await hooks.thresholdPolicy.evaluateChange('test.ts', majorHunk, enriched);
    expect(verdict.isMajorChange).toBe(true);
    expect(verdict.shouldEscalateToL3A).toBe(true);
});

test('emits ordered scanDiffStream events and supports atomic hunk and TaskCard rollback', async () => {
    const events = [];
    for await (const streamEvent of scanDiffStream(
        [
            {
                kind: 'full',
                filePath: 'src/sample.ts',
                oldContent: 'const a = 1;\nconst b = 2;\n',
                newContent: 'const a = 100;\nconst b = 2;\n',
                oldContentHash: 'hash-old',
                newContentHash: 'hash-new',
            },
        ],
        { praxisHooks: createDefaultPraxisHooks() },
    )) {
        events.push(streamEvent);
    }
    const eventTypes = events.map((streamEvent) => streamEvent.type);
    expect(eventTypes).toContain('file_start');
    expect(eventTypes).toContain('hunk_ready');
    expect(eventTypes).toContain('file_done');
    expect(eventTypes).toContain('stream_end');

    const originalContent = 'header\nline_old\nfooter';
    const modifiedContent = 'header\nline_new_inserted\nfooter';
    const hunk = computeDetailedHunks(originalContent, modifiedContent)[0];
    const revertRes = revertDiffHunk(modifiedContent, hunk);
    expect(revertRes.success).toBe(true);
    expect(revertRes.updatedContent).toBe(originalContent);

    const cardId = 'card-task-42';
    for (const line of hunk.lines) {
        line.attribution = {
            cardId,
            cellId: 'cell-alpha',
            agentUid: 'agent-build-1',
            checkpointId: 'chk-99',
        };
    }
    const cardRollback = revertTaskCard(
        new Map([['src/file1.ts', modifiedContent]]),
        cardId,
        new Map([['src/file1.ts', [hunk]]]),
    );
    expect(cardRollback.success).toBe(true);
    expect(cardRollback.affectedFiles).toEqual(['src/file1.ts']);
    expect(cardRollback.rolledBackCheckpoints).toEqual(['chk-99']);
    expect(cardRollback.updatedFiles.get('src/file1.ts')).toBe(originalContent);

    const rollbackEngine = new PraxisRollbackEngine();
    rollbackEngine.registerFileHunks('src/file1.ts', modifiedContent, [hunk]);
    expect(rollbackEngine.checkMergeGate('feat-branch', 'main', [hunk]).approved).toBe(true);
});
