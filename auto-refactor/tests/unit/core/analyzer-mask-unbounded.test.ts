/**
 * Module: Unit Test — Unbounded BigInt Analyzer Mask & Dynamic Slot Scaling
 * File Path: tests/unit/core/analyzer-mask-unbounded.test.ts
 * Architecture Role: Verifies the unbounded AnalyzerMask bigint registry, Bit 31
 *   signed/unsigned legacy bridging, dynamic slot allocation >= 32, GroupedExpertDispatcher
 *   unbounded dispatch, and AdaptiveExpertBiasRouter scaling beyond 32 experts.
 * Dependencies & Triggers: Consumes analyzer-mask, analyzer-bitmask, grouped-dispatcher,
 *   adaptive-bias-router, and BUILTIN_ANALYZERS; runs under Vitest unit suite.
 * Responsibilities:
 *   1. Assert 0..31 deterministic slot mapping and Bit 31 roundtrip with zero negative overflow;
 *   2. Exercise dynamic slot allocation/release for analyzers #33..#70 (1n<<32n .. 1n<<69n);
 *   3. Verify bigint mask arithmetic (popcount, encode/decode, bit membership, full mask);
 *   4. Verify GroupedExpertDispatcher and AdaptiveExpertBiasRouter with slot >= 32 experts.
 * Exit Semantics & Design Rationale: Releases all dynamically registered test slots in
 *   afterEach so the shared module-level registry remains clean across test suites.
 */

import { afterEach, describe, expect, it } from 'vitest';
import {
    AnalyzerBit,
    EMPTY_ANALYZER_MASK,
    allocateAnalyzerSlot,
    analyzerBigMaskToNames,
    analyzerNameToMaskBit,
    analyzerNamesToBigMask,
    getAllRegisteredAnalyzersMask,
    getAnalyzerIdBySlot,
    getAnalyzerSlot,
    getRegisteredAnalyzerCount,
    hasAnalyzerMaskBit,
    maskFromLegacy32,
    maskToLegacy32,
    popcountBigMask,
    releaseAnalyzerSlot,
} from '../../../src/core/constants/analyzer-bitmask';
import { BUILTIN_ANALYZERS } from '../../../src/core/constants/rule-codes';
import { GroupedExpertDispatcher } from '../../../src/core/experts/grouped-dispatcher';
import {
    AdaptiveExpertBiasRouter,
    DEFAULT_ROUTER_EXPERT_PRIORITY,
} from '../../../src/core/router/adaptive-bias-router';

const BUILTIN_COUNT = 32;
const DYNAMIC_FIRST_INDEX = 33;
const DYNAMIC_LAST_INDEX = 70;

describe('Unbounded AnalyzerMask (bigint) & >32 expert scaling', () => {
    const allocatedDynamicIds: string[] = [];

    function registerTestPlugin(analyzerId: string): number {
        const slot = allocateAnalyzerSlot(analyzerId);
        if (!allocatedDynamicIds.includes(analyzerId)) {
            allocatedDynamicIds.push(analyzerId);
        }
        return slot;
    }

    afterEach(() => {
        while (allocatedDynamicIds.length > 0) {
            const analyzerId = allocatedDynamicIds.pop();
            if (analyzerId !== undefined) {
                releaseAnalyzerSlot(analyzerId);
            }
        }
    });

    it('maps built-in slots 0..31 deterministically and bridges Bit 31 without negative overflow', () => {
        expect(getRegisteredAnalyzerCount()).toBe(BUILTIN_COUNT);

        for (let idx = 0; idx < BUILTIN_ANALYZERS.length; idx++) {
            const analyzerId = BUILTIN_ANALYZERS[idx];
            expect(getAnalyzerSlot(analyzerId)).toBe(idx);
            expect(getAnalyzerIdBySlot(idx)).toBe(analyzerId);
            expect(analyzerNameToMaskBit(analyzerId)).toBe(1n << BigInt(idx));
        }

        // Bit 31 signed (-2147483648) must normalize to unsigned 1n << 31n
        expect(AnalyzerBit.CONCURRENCY).toBe(-2147483648);
        const concurrencyBig = maskFromLegacy32(AnalyzerBit.CONCURRENCY);
        expect(concurrencyBig).toBe(1n << 31n);
        expect(concurrencyBig > 0n).toBe(true);
        expect(analyzerBigMaskToNames(concurrencyBig)).toEqual(['concurrency']);

        const roundtripped32 = maskToLegacy32(concurrencyBig);
        expect(roundtripped32).toBe((1 << 31) >>> 0);
        expect(roundtripped32).toBe(2147483648);
        expect(maskFromLegacy32(roundtripped32)).toBe(1n << 31n);
    });

    it('allocates and releases dynamic slots #33..#70 (1n << 32n .. 1n << 69n)', () => {
        const expectedSlots: Array<{ id: string; slot: number }> = [];
        for (let num = DYNAMIC_FIRST_INDEX; num <= DYNAMIC_LAST_INDEX; num++) {
            const pluginId = `plugin-expert-${num}`;
            const slot = registerTestPlugin(pluginId);
            const expectedSlot = num - 1;
            expect(slot).toBe(expectedSlot);
            expect(analyzerNameToMaskBit(pluginId)).toBe(1n << BigInt(expectedSlot));
            expect(getAnalyzerIdBySlot(expectedSlot)).toBe(pluginId);
            expectedSlots.push({ id: pluginId, slot });
        }

        expect(getRegisteredAnalyzerCount()).toBe(DYNAMIC_LAST_INDEX);
        // Re-allocating an existing analyzer is idempotent
        expect(registerTestPlugin('plugin-expert-70')).toBe(69);

        // Built-in slots cannot be released
        expect(releaseAnalyzerSlot('concurrency')).toBe(false);
        expect(releaseAnalyzerSlot('constants')).toBe(false);
        expect(releaseAnalyzerSlot('non-existent-plugin')).toBe(false);

        // Release middle dynamic slot (#40 -> slot 39) and verify reuse
        expect(releaseAnalyzerSlot('plugin-expert-40')).toBe(true);
        expect(getAnalyzerSlot('plugin-expert-40')).toBeUndefined();
        expect(getAnalyzerIdBySlot(39)).toBeUndefined();

        const reusedSlot = registerTestPlugin('plugin-expert-replacement');
        expect(reusedSlot).toBe(39);
        expect(getAnalyzerIdBySlot(39)).toBe('plugin-expert-replacement');
    });

    it('evaluates popcountBigMask, encoding/decoding, and bit tests accurately', () => {
        const slot32 = registerTestPlugin('plugin-alpha');
        const slot64 = registerTestPlugin('plugin-beta');
        expect(slot32).toBe(32);
        expect(slot64).toBe(33);

        const mask = analyzerNamesToBigMask([
            'constants',
            'concurrency',
            'plugin-alpha',
            'plugin-beta',
            'unknown-ignored',
        ]);

        expect(popcountBigMask(mask)).toBe(4);
        expect(popcountBigMask(EMPTY_ANALYZER_MASK)).toBe(0);
        expect(popcountBigMask(-1n)).toBe(0);

        expect(hasAnalyzerMaskBit(mask, analyzerNameToMaskBit('concurrency'))).toBe(true);
        expect(hasAnalyzerMaskBit(mask, analyzerNameToMaskBit('plugin-beta'))).toBe(true);
        expect(hasAnalyzerMaskBit(mask, analyzerNameToMaskBit('complexity'))).toBe(false);
        expect(hasAnalyzerMaskBit(mask, EMPTY_ANALYZER_MASK)).toBe(false);

        expect(analyzerBigMaskToNames(mask)).toEqual([
            'constants',
            'concurrency',
            'plugin-alpha',
            'plugin-beta',
        ]);

        const fullMask = getAllRegisteredAnalyzersMask();
        expect(popcountBigMask(fullMask)).toBe(34);
        expect(hasAnalyzerMaskBit(fullMask, 1n << 33n)).toBe(true);
    });

    it('dispatches mixed built-in and slot >= 32 analyzers in GroupedExpertDispatcher', async () => {
        const slotA = registerTestPlugin('plugin-rust-extra');
        const slotB = registerTestPlugin('plugin-wasm-audit');
        expect(slotA).toBe(32);
        expect(slotB).toBe(33);

        const dispatcher = new GroupedExpertDispatcher();
        const plan = dispatcher.buildDispatchPlan([
            {
                id: 'item-1',
                filePath: 'src/lib.rs',
                activeMask: AnalyzerBit.CONCURRENCY,
                activeMaskBigInt: analyzerNamesToBigMask(['plugin-rust-extra']),
            },
            {
                id: 'item-2',
                filePath: 'src/runtime.ts',
                activeMask: 0,
                activeMaskBigInt: analyzerNamesToBigMask([
                    'constants',
                    'plugin-rust-extra',
                    'plugin-wasm-audit',
                ]),
            },
        ]);

        expect(plan.totalItems).toBe(2);
        expect(plan.activeExpertIds).toEqual([
            'constants',
            'concurrency',
            'plugin-rust-extra',
            'plugin-wasm-audit',
        ]);
        expect(plan.activeExpertMask).toBe((AnalyzerBit.CONSTANTS | AnalyzerBit.CONCURRENCY) >>> 0);
        expect(plan.activeExpertMaskBigInt).toBe(
            (1n << 0n) | (1n << 31n) | (1n << 32n) | (1n << 33n),
        );

        const batchById = new Map(plan.batches.map((batch) => [batch.expertId, batch]));
        expect(batchById.get('concurrency')?.expertBit).toBe((1 << 31) >>> 0);
        expect(batchById.get('concurrency')?.expertSlot).toBe(31);
        expect(batchById.get('plugin-rust-extra')?.expertBit).toBe(0);
        expect(batchById.get('plugin-rust-extra')?.expertSlot).toBe(32);
        expect(batchById.get('plugin-rust-extra')?.items.map((item) => item.id)).toEqual([
            'item-1',
            'item-2',
        ]);
        expect(batchById.get('plugin-wasm-audit')?.expertSlot).toBe(33);

        const executed = await dispatcher.executeBatches(plan, (expertId, batchItems) =>
            batchItems.map((item) => `${expertId}:${item.id}`),
        );
        expect(executed.get('plugin-rust-extra')).toEqual([
            'plugin-rust-extra:item-1',
            'plugin-rust-extra:item-2',
        ]);
    });

    it('scores, calibrates, and snapshots dynamic experts >= 32 in AdaptiveExpertBiasRouter', () => {
        const slotHigh = registerTestPlugin('plugin-high-yield');
        const slotOverloaded = registerTestPlugin('plugin-overloaded');
        expect(slotHigh).toBe(32);
        expect(slotOverloaded).toBe(33);

        const router = new AdaptiveExpertBiasRouter();
        expect(router.exportSnapshot().dynamicBiases).toHaveLength(BUILTIN_COUNT);

        router.calibrateBiases([
            {
                bit: 0,
                slot: slotHigh,
                currentQueueDepth: 0,
                rollingAvgLatencyUs: 200,
                totalDispatches: 10,
                actionableFindingsYield: 20,
            },
            {
                bit: 0,
                slot: slotOverloaded,
                currentQueueDepth: 22,
                rollingAvgLatencyUs: 9000,
                totalDispatches: 10,
                actionableFindingsYield: 0,
            },
        ]);

        const candidateMask = analyzerNamesToBigMask([
            'plugin-overloaded',
            'plugin-high-yield',
            'concurrency',
        ]);
        const ranked = router.scoreAndRankCandidateMask(candidateMask);

        expect(ranked.map((entry) => entry.id)).toEqual([
            'concurrency',
            'plugin-high-yield',
            'plugin-overloaded',
        ]);
        expect(ranked[1].slot).toBe(slotHigh);
        expect(ranked[1].score).toBeGreaterThan(DEFAULT_ROUTER_EXPERT_PRIORITY);
        expect(ranked[2].slot).toBe(slotOverloaded);
        expect(ranked[2].score).toBeLessThan(DEFAULT_ROUTER_EXPERT_PRIORITY);

        const snapshot = router.exportSnapshot();
        expect(snapshot.dynamicBiases.length).toBeGreaterThan(BUILTIN_COUNT);

        const restored = new AdaptiveExpertBiasRouter();
        restored.importSnapshot(snapshot);
        expect(restored.getBiasForSlot(slotHigh)).toBeCloseTo(router.getBiasForSlot(slotHigh), 5);
        expect(restored.getYieldRewardForSlot(slotHigh)).toBeCloseTo(
            router.getYieldRewardForSlot(slotHigh),
            5,
        );
        expect(restored.getBiasForSlot(slotOverloaded)).toBeCloseTo(
            router.getBiasForSlot(slotOverloaded),
            5,
        );
    });
});
