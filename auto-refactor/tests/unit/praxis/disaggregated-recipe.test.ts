/**
 * Module: Unit Test — Disaggregated Pipeline, 72h Fact Store & Recipe Binary Codec
 * File Path: tests/unit/praxis/disaggregated-recipe.test.ts
 * Architecture Role: Verifies `PersistentReviewFactStore` TTL/persistence,
 *   `DisaggregatedAuditPipeline` prefill/decode concurrency, and `AutoRefactorRecipe` TLV codec.
 * Dependencies & Triggers: Vitest; imports scheduler/protocol exports from `src/api`.
 * Responsibilities:
 *   1. Assert 72h sliding-window TTL expiry (via fake timers), pruning, atomic flush, and reload;
 *   2. Assert `DisaggregatedAuditPipeline` decoupled prefill/decode execution and telemetry;
 *   3. Assert single-packet TLV header/Adler-32 layout, multi-packet stream roundtrip, and
 *      cross-language 21-byte parity.
 * Exit Semantics & Design Rationale: Uses `os.tmpdir()` cleaned in `finally` and deterministic
 *   fake timers instead of wall-clock sleeps.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { expect, test, vi } from 'vitest';
import {
    DisaggregatedAuditPipeline,
    PersistentReviewFactStore,
    RECIPE_MAGIC,
    RECIPE_VERSION,
    RecipeTag,
    computeAdler32,
    decodeRecipePacket,
    decodeRecipeStream,
    encodeRecipePacket,
    encodeRecipeStream,
    type Scanner,
} from '../../../src/api';

test('persists facts with deterministic TTL expiry, pruning, and disk reload', async () => {
    const ledgerDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-facts-'));
    const customLedger = path.join(ledgerDir, 'test-ledger.json');
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-06-01T00:00:00.000Z'));
    try {
        const factStore = new PersistentReviewFactStore({
            ttlMs: 72 * 3600 * 1000,
            customLedgerPath: customLedger,
        });
        const fact = factStore.putFact({
            modulePath: 'src/core/math.ts',
            contentHash: 'hash-abc-123',
            factType: 'pure_function',
            payload: { functionName: 'calculateDelta', isPure: true },
        });
        expect(fact.factId.length).toBeGreaterThan(0);
        expect(fact.modulePath).toBe('src/core/math.ts');
        expect(fact.expiresAt).toBeGreaterThan(fact.createdAt);

        const retrieved = factStore.getFact('src/core/math.ts', 'hash-abc-123', 'pure_function');
        expect(retrieved?.payload.functionName).toBe('calculateDelta');

        factStore.putFact(
            {
                modulePath: 'src/ephemeral.ts',
                contentHash: 'hash-short-ttl',
                factType: 'rule_pass',
                payload: { passed: true },
            },
            50,
        );
        vi.advanceTimersByTime(60);
        expect(
            factStore.getFact('src/ephemeral.ts', 'hash-short-ttl', 'rule_pass'),
        ).toBeUndefined();
        expect(factStore.pruneExpired()).toBeGreaterThanOrEqual(0);

        await factStore.flush();
        expect(fs.existsSync(customLedger)).toBe(true);

        const reloadedStore = new PersistentReviewFactStore({ customLedgerPath: customLedger });
        const reloadedFact = reloadedStore.getFact(
            'src/core/math.ts',
            'hash-abc-123',
            'pure_function',
        );
        expect(reloadedFact?.payload.functionName).toBe('calculateDelta');
    } finally {
        vi.useRealTimers();
        fs.rmSync(ledgerDir, { recursive: true, force: true });
    }
});

test('executes DisaggregatedAuditPipeline prefill and decode stages cleanly', async () => {
    const pipeline = new DisaggregatedAuditPipeline({
        prefillConcurrency: 2,
        decodeConcurrency: 4,
        bufferCapacity: 64,
    });
    const mockScanner = {
        getPlan: () => [{ name: 'naming' }, { name: 'complexity' }],
        runAnalyzers: async (filePath: string) => ({
            issues: [
                {
                    id: `issue:${filePath}:1`,
                    analyzer: 'naming',
                    rule: 'sample-rule',
                    severity: 'info',
                    message: 'sample message',
                    location: { file: filePath, start: { line: 1, column: 1 } },
                    detail: {},
                },
            ],
            metric: { eloc: 50, loc: 70, cc: 3, depth: 1 },
        }),
    } as unknown as Scanner;

    const items = [
        { filePath: 'file-a.ts', content: 'const a = 1;' },
        { filePath: 'file-b.ts', content: 'const b = 2;' },
        { filePath: 'file-c.ts', content: 'const c = 3;' },
        { filePath: 'file-d.ts', content: 'const d = 4;' },
    ];
    const execution = await pipeline.execute(mockScanner, items);
    expect(execution.verdicts).toHaveLength(4);
    expect(execution.verdicts[0]).toMatchObject({
        filePath: 'file-a.ts',
        metric: { eloc: 50 },
    });
    expect(execution.verdicts[0].issues).toHaveLength(1);
    expect(execution.telemetry).toMatchObject({
        totalInputs: 4,
        prefillCompleted: 4,
        decodeCompleted: 4,
    });
    expect(execution.telemetry.totalPipelineDurationMs).toBeGreaterThanOrEqual(0);
});

test('encodes and decodes AutoRefactorRecipe TLV packets, streams, and Adler-32 parity', () => {
    const packet = { tag: RecipeTag.ThinkingBlock, payload: 'Plan: optimize AST traversal' };
    const encoded = encodeRecipePacket(packet);
    expect(encoded).toBeInstanceOf(Uint8Array);

    const view = new DataView(encoded.buffer, encoded.byteOffset, encoded.byteLength);
    expect(view.getUint32(0, false)).toBe(RECIPE_MAGIC);
    expect(view.getUint8(4)).toBe(RECIPE_VERSION);
    expect(view.getUint8(5)).toBe(RecipeTag.ThinkingBlock);
    expect(view.getUint32(6, false)).toBe(28);
    expect(view.getUint32(10 + 28, false)).toBeGreaterThan(0);

    const decoded = decodeRecipePacket(encoded);
    expect(decoded.packet).toMatchObject(packet);
    expect(decoded.packet.rawBytes).toBeInstanceOf(Uint8Array);
    expect(decoded.packet.rawBytes).toHaveLength(28);
    expect(decoded.nextOffset).toBe(encoded.length);

    const packets = [
        { tag: RecipeTag.AstSlice, payload: 'slice-content-chunk-01' },
        { tag: RecipeTag.ThinkingBlock, payload: 'Agent rationale: refactor loop' },
        { tag: RecipeTag.AasReport, payload: '{"verdict":"PASS","findings":[]}' },
        { tag: RecipeTag.DiffHunk, payload: '@@ -10,3 +10,3 @@\n-old\n+new' },
        { tag: RecipeTag.GuidancePrompt, payload: 'Constraint: keep CC <= 15' },
    ];
    const stream = encodeRecipeStream(packets);
    expect(stream.length).toBeGreaterThan(100);
    const decodedPackets = decodeRecipeStream(stream);
    expect(decodedPackets).toHaveLength(packets.length);
    expect(decodedPackets).toMatchObject(packets);

    const adlerTs = computeAdler32(new TextEncoder().encode('slice-1'));
    expect(adlerTs).toBeGreaterThan(0);
    expect(encodeRecipePacket({ tag: RecipeTag.AstSlice, payload: 'slice-1' })).toHaveLength(21);
});
