/**
 * Module: Unit & Differential Parity Tests — Adaptive Expert Bias Router (Wave A4)
 * File Path: tests/unit/router/math-primitives-bias-router.test.ts
 * Architecture Role: Verifies scratch-buffer insertion ranking, deterministic tie-breaking,
 *   dynamic multi-word (> 64) slot ranking, and Bargmann-Fock Jeffreys yield shrinkage.
 * Dependencies & Triggers: Vitest unit suite; consumes adaptive-bias-router & analyzer-bitmask.
 * Responsibilities: Prove zero stale scratch leakage, common-mode cancellation, and bounded bias.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory tests cleaning dynamic slots.
 */

import { afterEach, describe, expect, it } from 'vitest';
import {
    AnalyzerBit,
    allocateAnalyzerSlot,
    releaseAnalyzerSlot,
} from '../../../src/core/constants/analyzer-bitmask';
import { EXPERT_BASE_SCORES } from '../../../src/core/experts/expert-activation-library';
import {
    AdaptiveExpertBiasRouter,
    MAX_DYNAMIC_BIAS,
    MIN_DYNAMIC_BIAS,
    TOTAL_ROUTER_EXPERTS,
} from '../../../src/core/router/adaptive-bias-router';

describe('Wave A4-Router: AdaptiveExpertBiasRouter Scratch Sort & Jeffreys Calibration', () => {
    const allocatedSlots: string[] = [];

    function registerDynamic(id: string): number {
        const slot = allocateAnalyzerSlot(id);
        if (!allocatedSlots.includes(id)) {
            allocatedSlots.push(id);
        }
        return slot;
    }

    afterEach(() => {
        while (allocatedSlots.length > 0) {
            const id = allocatedSlots.pop();
            if (id !== undefined) {
                releaseAnalyzerSlot(id);
            }
        }
    });

    it('ranks 32-bit candidate bits via scratch insertion sort with deterministic tie-breaking', () => {
        const router = new AdaptiveExpertBiasRouter();
        expect(router.scoreAndRankCandidateBits(0)).toEqual([]);
        expect(router.selectSingleTopBit(0)).toBe(0);

        const allMask = 0xffff_ffff >>> 0;
        const allRanked = router.scoreAndRankCandidateBits(allMask);
        expect(allRanked).toHaveLength(TOTAL_ROUTER_EXPERTS);

        for (let i = 1; i < allRanked.length; i++) {
            const prev = allRanked[i - 1];
            const curr = allRanked[i];
            expect(prev.score).toBeGreaterThanOrEqual(curr.score);
            if (prev.score === curr.score) {
                const prevSlot = 31 - Math.clz32(prev.bit);
                const currSlot = 31 - Math.clz32(curr.bit);
                expect(prevSlot).toBeLessThan(currSlot);
            }
        }

        const twoBits = (AnalyzerBit.CONSTANTS | AnalyzerBit.CONCURRENCY) >>> 0;
        const smallRanked = router.scoreAndRankCandidateBits(twoBits);
        expect(smallRanked).toHaveLength(2);
        const topBit = router.selectSingleTopBit(twoBits);
        expect(topBit).toBe(smallRanked[0].bit);
        expect(smallRanked[0].score).toBe(
            Math.max(
                EXPERT_BASE_SCORES[AnalyzerBit.CONSTANTS],
                EXPERT_BASE_SCORES[AnalyzerBit.CONCURRENCY >>> 0],
            ),
        );
    });

    it('ranks unbounded candidate masks across >= 32 and >= 64 dynamic slots', () => {
        let slot65 = 31;
        for (let idx = 32; idx <= 65; idx++) {
            slot65 = registerDynamic(`bias-plugin-${idx}`);
        }
        expect(slot65).toBe(65);

        const router = new AdaptiveExpertBiasRouter();
        expect(router.scoreAndRankCandidateMask(0n)).toEqual([]);
        expect(router.scoreAndRankCandidateMask(-1n)).toEqual([]);

        router.calibrateBiases([
            {
                bit: 0,
                slot: 32,
                currentQueueDepth: 0,
                rollingAvgLatencyUs: 100,
                totalDispatches: 20,
                actionableFindingsYield: 2,
            },
            {
                bit: 0,
                slot: 65,
                currentQueueDepth: 0,
                rollingAvgLatencyUs: 100,
                totalDispatches: 20,
                actionableFindingsYield: 18,
            },
        ]);

        const mask = (1n << 0n) | (1n << 31n) | (1n << 32n) | (1n << 65n);
        const ranked = router.scoreAndRankCandidateMask(mask);
        expect(ranked).toHaveLength(4);
        const idx65 = ranked.findIndex((entry) => entry.slot === 65);
        const idx32 = ranked.findIndex((entry) => entry.slot === 32);
        expect(idx65).toBeGreaterThanOrEqual(0);
        expect(idx32).toBeGreaterThan(idx65);
    });

    it('cancels common-mode batch baseline yield and respects Jeffreys shrinkage bounds', () => {
        const router = new AdaptiveExpertBiasRouter();

        router.calibrateBiases([
            {
                bit: AnalyzerBit.CONSTANTS,
                currentQueueDepth: 2,
                rollingAvgLatencyUs: 500,
                totalDispatches: 10,
                actionableFindingsYield: 10,
            },
            {
                bit: AnalyzerBit.COMPLEXITY,
                currentQueueDepth: 2,
                rollingAvgLatencyUs: 500,
                totalDispatches: 10,
                actionableFindingsYield: 10,
            },
        ]);
        expect(router.getYieldRewardForBit(AnalyzerBit.CONSTANTS)).toBe(0);
        expect(router.getYieldRewardForBit(AnalyzerBit.COMPLEXITY)).toBe(0);

        router.calibrateBiases([
            {
                bit: AnalyzerBit.CONSTANTS,
                currentQueueDepth: 2,
                rollingAvgLatencyUs: 500,
                totalDispatches: 1,
                actionableFindingsYield: 1,
            },
            {
                bit: AnalyzerBit.COMPLEXITY,
                currentQueueDepth: 2,
                rollingAvgLatencyUs: 500,
                totalDispatches: 100,
                actionableFindingsYield: 100,
            },
        ]);
        expect(router.getYieldRewardForBit(AnalyzerBit.COMPLEXITY)).toBeGreaterThan(
            router.getYieldRewardForBit(AnalyzerBit.CONSTANTS),
        );
        expect(router.getYieldRewardForBit(AnalyzerBit.CONSTANTS)).toBe(0);

        router.calibrateBiases([
            {
                bit: AnalyzerBit.CONCURRENCY,
                currentQueueDepth: Number.NaN,
                rollingAvgLatencyUs: 0,
                totalDispatches: 0,
                actionableFindingsYield: Number.POSITIVE_INFINITY,
            },
            {
                bit: AnalyzerBit.HYGIENE,
                currentQueueDepth: -10000,
                rollingAvgLatencyUs: 0,
                totalDispatches: 10,
                actionableFindingsYield: 500,
            },
        ]);
        for (let iter = 0; iter < 150; iter++) {
            router.calibrateBiases([
                {
                    bit: AnalyzerBit.HYGIENE,
                    currentQueueDepth: 0,
                    rollingAvgLatencyUs: 0,
                    totalDispatches: 1,
                    actionableFindingsYield: 1000,
                },
                {
                    bit: AnalyzerBit.NAMING,
                    currentQueueDepth: 1000,
                    rollingAvgLatencyUs: 0,
                    totalDispatches: 100,
                    actionableFindingsYield: 0,
                },
            ]);
        }

        const hygieneBias = router.getBiasForBit(AnalyzerBit.HYGIENE);
        const namingBias = router.getBiasForBit(AnalyzerBit.NAMING);
        const hygieneYield = router.getYieldRewardForBit(AnalyzerBit.HYGIENE);
        const concYield = router.getYieldRewardForBit(AnalyzerBit.CONCURRENCY);

        expect(Number.isFinite(concYield)).toBe(true);
        expect(hygieneBias).toBeLessThanOrEqual(MAX_DYNAMIC_BIAS);
        expect(namingBias).toBeGreaterThanOrEqual(MIN_DYNAMIC_BIAS);
        expect(hygieneYield).toBeGreaterThanOrEqual(0);
        expect(hygieneYield).toBeLessThanOrEqual(MAX_DYNAMIC_BIAS);

        const snap = router.exportSnapshot();
        const restored = new AdaptiveExpertBiasRouter();
        restored.importSnapshot(snap);
        expect(restored.getYieldRewardForBit(AnalyzerBit.HYGIENE)).toBeCloseTo(hygieneYield, 5);
    });
});
