/**
 * Module: Core Engine - Adaptive Expert Bias Router (DeepSeekMoE Auxiliary-Loss-Free Alignment)
 * File Path: src/core/router/adaptive-bias-router.ts
 * Architecture Role: Dynamic load-balancing and yield-aware bias controller for Conditional Expert
 *   Dispatching (CED). Adjusts expert routing scores at runtime via online queue depth and
 *   actionable findings feedback, eliminating hot-spot queue stalls without representation loss.
 * Dependencies & Triggers: Consumes EXPERT_BASE_SCORES from expert-activation-library; consumed by
 *   sparseRuleRouter, sparseMoEGate, and execution schedulers.
 * Responsibilities:
 *   1. Track 32-bit expert dynamic load biases (b_i) and yield rewards (rho_i);
 *   2. Rank candidate analyzer bits using zero-heap packed integer sorting;
 *   3. Calibrate biases dynamically via exponential moving average (EMA);
 *   4. Export and import snapshots for trajectory ledger persistence and warm-session restart.
 * Exit Semantics & Design Rationale: Deterministic, bounded floating-point updates [-5.0, 5.0];
 *   pure in-memory hot path with typed array packing; never throws.
 */

import { EMPTY_ANALYZER_MASK, getAnalyzerIdBySlot } from '../constants/analyzer-mask';
import type { AnalyzerMask } from '../constants/analyzer-mask';
import { EXPERT_BASE_SCORES } from '../experts/expert-activation-library';

/** Baseline initial capacity for the 32 built-in MoE experts before dynamic growth. */
export const TOTAL_ROUTER_EXPERTS = 32;
const SINGLE_BIT = 1n;

/** Baseline fallback expert priority score if unmapped in SSOT. */
export const DEFAULT_ROUTER_EXPERT_PRIORITY = 10;

/** Learning rate (gamma) for dynamic bias updates based on queue depth deviations. */
export const BIAS_LEARNING_RATE_GAMMA = 0.05;

/** Target optimal queue depth per analyzer worker before applying negative backpressure. */
export const TARGET_QUEUE_DEPTH = 2.0;

/** Lower bound clamp for dynamic bias to prevent permanent starvation. */
export const MIN_DYNAMIC_BIAS = -5.0;

/** Upper bound clamp for dynamic bias to prevent runaway promotion. */
export const MAX_DYNAMIC_BIAS = 5.0;

/** Discount factor for yield reward exponential moving average. */
export const YIELD_REWARD_DECAY = 0.9;

/** Weight factor for new actionable findings yield in reward update. */
export const YIELD_REWARD_WEIGHT = 0.1;

/** Multiplier for actionable findings bonus per dispatch. */
export const YIELD_BONUS_MULTIPLIER = 2.0;

/** Runtime telemetry snapshot of an individual analyzer expert for bias calibration. */
export interface ExpertTelemetrySnapshot {
    /** 32-bit single-word bitmask (1 << index), or 0 when slot >= 32 is provided. */
    readonly bit: number;
    /** Optional canonical slot index (0..31 built-in, >= 32 dynamic). */
    readonly slot?: number;
    /** Current pending task queue depth waiting for this analyzer. */
    readonly currentQueueDepth: number;
    /** Rolling average execution latency in microseconds. */
    readonly rollingAvgLatencyUs: number;
    /** Total cumulative dispatches received by this analyzer. */
    readonly totalDispatches: number;
    /** Cumulative actionable defects or rule violations detected by this analyzer. */
    readonly actionableFindingsYield: number;
}

/** Persistent snapshot format for serializing and restoring adaptive bias state. */
export interface BiasStateSnapshot {
    /** Snapshot schema version for backward compatibility. */
    readonly version: number;
    /** Timestamp of snapshot creation in epoch milliseconds. */
    readonly timestamp: number;
    /** Array of dynamic load biases across allocated slots. */
    readonly dynamicBiases: readonly number[];
    /** Array of yield rewards across allocated slots. */
    readonly yieldRewards: readonly number[];
}

/** Scored candidate expert bit and computed composite score. */
export interface ScoredExpertBit {
    /** 32-bit single-word bitmask. */
    readonly bit: number;
    /** Computed composite score (base + bias + yield). */
    readonly score: number;
}

/** Scored candidate expert slot and computed composite score for unbounded masks. */
export interface ScoredExpertSlot {
    /** Canonical registry slot index (0..31 built-in, >= 32 dynamic). */
    readonly slot: number;
    /** Canonical string identifier of the expert. */
    readonly id: string;
    /** Computed composite score (base + bias + yield). */
    readonly score: number;
}

/**
 * AdaptiveExpertBiasRouter implements DeepSeek-V3 style auxiliary-loss-free load balancing.
 *
 * Dynamically balances worker utilization across both the 32 built-in experts and unbounded
 * dynamic plugin slots without degrading static rule precision.
 */
export class AdaptiveExpertBiasRouter {
    private dynamicBiases = new Float32Array(TOTAL_ROUTER_EXPERTS);
    private yieldRewards = new Float32Array(TOTAL_ROUTER_EXPERTS);

    /**
     * Ensures internal Float32Array bias and yield buffers can index the requested slot.
     * Grows buffers geometrically while preserving existing slot entries.
     *
     * @param slot - Zero-based expert slot index.
     */
    public ensureSlotCapacity(slot: number): void {
        if (!Number.isInteger(slot) || slot < 0 || slot < this.dynamicBiases.length) {
            return;
        }
        const nextCapacity = Math.max(this.dynamicBiases.length * 2, slot + 1);
        const nextBiases = new Float32Array(nextCapacity);
        nextBiases.set(this.dynamicBiases);
        this.dynamicBiases = nextBiases;

        const nextRewards = new Float32Array(nextCapacity);
        nextRewards.set(this.yieldRewards);
        this.yieldRewards = nextRewards;
    }

    /**
     * Rank candidate routed bits by composite score (base + dynamic bias + yield reward)
     * descending.
     *
     * @param mask - 32-bit candidate analyzer bitmask.
     * @returns Array of scored expert bits sorted in descending priority order.
     */
    public scoreAndRankCandidateBits(mask: number): ScoredExpertBit[] {
        const scored: ScoredExpertBit[] = [];
        for (let i = 0; i < TOTAL_ROUTER_EXPERTS; i++) {
            const bit = (1 << i) >>> 0;
            if ((mask & bit) !== 0) {
                const baseScore = EXPERT_BASE_SCORES[bit] || DEFAULT_ROUTER_EXPERT_PRIORITY;
                const dynamicScore = baseScore + this.dynamicBiases[i] + this.yieldRewards[i];
                scored.push({ bit, score: dynamicScore });
            }
        }
        scored.sort((firstEntry, secondEntry) => secondEntry.score - firstEntry.score);
        return scored;
    }

    /**
     * Rank candidate experts from an unbounded bigint AnalyzerMask by composite score descending.
     * Seamlessly scores both 0..31 built-in experts and >= 32 dynamic plugin slots.
     *
     * @param mask - Unbounded bigint AnalyzerMask.
     * @returns Array of scored expert slots with slot index, canonical id, and composite score.
     */
    public scoreAndRankCandidateMask(mask: AnalyzerMask): ScoredExpertSlot[] {
        if (mask <= EMPTY_ANALYZER_MASK) {
            return [];
        }
        const scored: ScoredExpertSlot[] = [];
        let remaining = mask;
        let slot = 0;
        while (remaining > EMPTY_ANALYZER_MASK) {
            if ((remaining & SINGLE_BIT) !== EMPTY_ANALYZER_MASK) {
                scored.push(this.scoreSlot(slot));
            }
            remaining >>= SINGLE_BIT;
            slot++;
        }
        scored.sort((firstEntry, secondEntry) => secondEntry.score - firstEntry.score);
        return scored;
    }

    private scoreSlot(slot: number): ScoredExpertSlot {
        let baseScore = DEFAULT_ROUTER_EXPERT_PRIORITY;
        if (slot < TOTAL_ROUTER_EXPERTS) {
            const bit = (1 << slot) >>> 0;
            baseScore = EXPERT_BASE_SCORES[bit] || DEFAULT_ROUTER_EXPERT_PRIORITY;
        }
        const bias = slot < this.dynamicBiases.length ? this.dynamicBiases[slot] : 0;
        const yieldReward = slot < this.yieldRewards.length ? this.yieldRewards[slot] : 0;
        const id = getAnalyzerIdBySlot(slot) ?? `unknown_expert_${slot}`;
        return { slot, id, score: baseScore + bias + yieldReward };
    }

    /**
     * Fast zero-heap evaluation returning the highest scoring bit from a candidate mask.
     *
     * @param mask - Candidate analyzer bitmask.
     * @returns Single winning 32-bit bitmask, or 0 if empty.
     */
    public selectSingleTopBit(mask: number): number {
        let bestBit = 0;
        let bestScore = -Infinity;

        for (let i = 0; i < TOTAL_ROUTER_EXPERTS; i++) {
            const bit = (1 << i) >>> 0;
            if ((mask & bit) !== 0) {
                const baseScore = EXPERT_BASE_SCORES[bit] || DEFAULT_ROUTER_EXPERT_PRIORITY;
                const dynamicScore = baseScore + this.dynamicBiases[i] + this.yieldRewards[i];
                if (dynamicScore > bestScore) {
                    bestScore = dynamicScore;
                    bestBit = bit;
                }
            }
        }
        return bestBit;
    }

    /**
     * Calibrate dynamic biases and yield rewards based on runtime telemetry feedback.
     *
     * Follows the DeepSeek-V3 auxiliary-loss-free gradient approximation:
     * - Overloaded queues receive a negative bias penalty proportional to excess depth;
     * - Underutilized queues receive a positive bias recovery;
     * - Yield bonuses reward analyzers that uncover actionable issues.
     *
     * @param telemetry - Array of per-analyzer runtime telemetry records.
     */
    public calibrateBiases(telemetry: readonly ExpertTelemetrySnapshot[]): void {
        for (let i = 0; i < telemetry.length; i++) {
            const snap = telemetry[i];
            const slotIndex = this.resolveTelemetrySlot(snap);
            if (slotIndex < 0) {
                continue;
            }
            this.ensureSlotCapacity(slotIndex);

            // 1. Dynamic load backpressure update: b_i = b_i - gamma * (Q_i - Q_target)
            const queueDelta = snap.currentQueueDepth - TARGET_QUEUE_DEPTH;
            const loadAdjustment = queueDelta * BIAS_LEARNING_RATE_GAMMA;
            const updatedBias = this.dynamicBiases[slotIndex] - loadAdjustment;
            this.dynamicBiases[slotIndex] = Math.max(
                MIN_DYNAMIC_BIAS,
                Math.min(MAX_DYNAMIC_BIAS, updatedBias),
            );

            // 2. Actionable yield reward update: rho_i = 0.9 * rho_i + 0.1 * yieldBonus
            const dispatches = Math.max(1, snap.totalDispatches);
            const yieldRate = snap.actionableFindingsYield / dispatches;
            const yieldBonus = yieldRate * YIELD_BONUS_MULTIPLIER;
            this.yieldRewards[slotIndex] =
                this.yieldRewards[slotIndex] * YIELD_REWARD_DECAY +
                yieldBonus * YIELD_REWARD_WEIGHT;
        }
    }

    private resolveTelemetrySlot(snap: ExpertTelemetrySnapshot): number {
        if (snap.slot !== undefined && Number.isInteger(snap.slot) && snap.slot >= 0) {
            return snap.slot;
        }
        return 31 - Math.clz32(snap.bit);
    }

    /**
     * Retrieve the current dynamic bias value for a specific expert bit.
     *
     * @param bit - 32-bit single-word bitmask.
     * @returns Current dynamic bias value.
     */
    public getBiasForBit(bit: number): number {
        const bitIndex = 31 - Math.clz32(bit);
        return this.getBiasForSlot(bitIndex);
    }

    /**
     * Retrieve the current dynamic bias value for a canonical slot index (>= 0).
     *
     * @param slot - Zero-based expert slot index.
     * @returns Current dynamic bias value, or 0 if out of range.
     */
    public getBiasForSlot(slot: number): number {
        if (Number.isInteger(slot) && slot >= 0 && slot < this.dynamicBiases.length) {
            return this.dynamicBiases[slot];
        }
        return 0;
    }

    /**
     * Retrieve the current yield reward value for a specific expert bit.
     *
     * @param bit - 32-bit single-word bitmask.
     * @returns Current yield reward value.
     */
    public getYieldRewardForBit(bit: number): number {
        const bitIndex = 31 - Math.clz32(bit);
        return this.getYieldRewardForSlot(bitIndex);
    }

    /**
     * Retrieve the current yield reward value for a canonical slot index (>= 0).
     *
     * @param slot - Zero-based expert slot index.
     * @returns Current yield reward value, or 0 if out of range.
     */
    public getYieldRewardForSlot(slot: number): number {
        if (Number.isInteger(slot) && slot >= 0 && slot < this.yieldRewards.length) {
            return this.yieldRewards[slot];
        }
        return 0;
    }

    /**
     * Export current internal bias vectors into an immutable state snapshot for persistence.
     *
     * @returns Serializable snapshot object.
     */
    public exportSnapshot(): BiasStateSnapshot {
        return {
            version: 1,
            timestamp: Date.now(),
            dynamicBiases: Array.from(this.dynamicBiases),
            yieldRewards: Array.from(this.yieldRewards),
        };
    }

    /**
     * Restore internal bias vectors from a previously exported snapshot.
     *
     * @param snapshot - Valid BiasStateSnapshot object.
     */
    public importSnapshot(snapshot: BiasStateSnapshot): void {
        if (!snapshot || !Array.isArray(snapshot.dynamicBiases)) {
            return;
        }
        const rewardLength = Array.isArray(snapshot.yieldRewards)
            ? snapshot.yieldRewards.length
            : 0;
        const targetLength = Math.max(snapshot.dynamicBiases.length, rewardLength);
        if (targetLength > 0) {
            this.ensureSlotCapacity(targetLength - 1);
        }

        for (let i = 0; i < snapshot.dynamicBiases.length; i++) {
            const rawBias = snapshot.dynamicBiases[i];
            if (typeof rawBias === 'number' && Number.isFinite(rawBias)) {
                this.dynamicBiases[i] = Math.max(
                    MIN_DYNAMIC_BIAS,
                    Math.min(MAX_DYNAMIC_BIAS, rawBias),
                );
            }
        }
        if (Array.isArray(snapshot.yieldRewards)) {
            for (let i = 0; i < snapshot.yieldRewards.length; i++) {
                const rawReward = snapshot.yieldRewards[i];
                if (typeof rawReward === 'number' && Number.isFinite(rawReward)) {
                    this.yieldRewards[i] = Math.max(0, rawReward);
                }
            }
        }
    }

    /**
     * Reset all dynamic biases and yield rewards back to zero baseline.
     */
    public reset(): void {
        this.dynamicBiases.fill(0);
        this.yieldRewards.fill(0);
    }
}

/** Default singleton instance of AdaptiveExpertBiasRouter. */
export const defaultAdaptiveExpertBiasRouter = new AdaptiveExpertBiasRouter();
