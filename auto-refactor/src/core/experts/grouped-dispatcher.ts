/**
 * Module: Core Experts - Grouped Expert Dispatcher (DeepEP MoE Dispatch Primitive)
 * File Path: src/core/experts/grouped-dispatcher.ts
 * Architecture Role: High-throughput collective dispatch engine inspired by DeepEP (Deep Expert
 *   Parallelism) All-to-All Dispatch. Groups disparate AST slices and diff inputs into contiguous,
 *   single-expert execution batches, eliminating redundant AST traversals and analyzer churn.
 * Dependencies & Triggers: Consumes expert-catalog, analyzer-bitmask, and sliceTypes; consumed by
 *   SparseMoEGateRouter, slice-dispatcher, and multi-file audit pipelines.
 * Responsibilities:
 *   1. Scatter/cluster review items into contiguous per-expert execution batches;
 *   2. Compute aggregate expert activation masks and compression ratios;
 *   3. Execute batched analyzer kernels with cooperative event-loop yields;
 *   4. Provide zero-unnecessary-allocation typed dispatch plans.
 * Exit Semantics & Design Rationale: Deterministic, pure plan generation; handles empty item lists
 *   safely; guarantees bounded CC <= 15 and Depth <= 4.
 */

import {
    EMPTY_ANALYZER_MASK,
    getAnalyzerIdBySlot,
    getRegisteredAnalyzerCount,
} from '../constants/analyzer-mask';
import type { AnalyzerMask } from '../constants/analyzer-mask';
import { EXPERT_BY_BIT } from './expert-catalog';
import type { ASTSliceNode } from '../router/sliceTypes';

/** Number of batches processed before yielding the event loop to prevent starvation. */
const BATCH_YIELD_INTERVAL = 8;

/** Number of legacy 32-bit router expert slots (0..31). */
const TOTAL_ROUTER_EXPERTS = 32;
const UINT32_LOWER_MASK = 0xffff_ffffn;
const BIG_WORD_SHIFT = 32n;
const CLZ32_HIGH_BIT = 31;

/**
 * Universal interface for review items that can be routed and grouped for expert execution.
 */
export interface DispatchableReviewItem {
    /** Unique identifier for this item (e.g. sliceId or file relative path). */
    readonly id: string;
    /** Relative repository file path. */
    readonly filePath: string;
    /** 32-bit active analyzer bitmask computed by MoE CED router. */
    readonly activeMask: number;
    /** Optional unbounded bigint active analyzer mask supporting >= 32 experts. */
    readonly activeMaskBigInt?: AnalyzerMask;
    /** Optional source file content. */
    readonly content?: string;
    /** Optional underlying AST slice node reference. */
    readonly slice?: ASTSliceNode;
}

/**
 * Contiguous execution batch containing all items assigned to a single expert analyzer.
 */
export interface ExpertExecutionBatch<
    TItem extends DispatchableReviewItem = DispatchableReviewItem,
> {
    /** 32-bit bitmask corresponding to this expert (1 << index), or 0 for slot >= 32. */
    readonly expertBit: number;
    /** Zero-based canonical slot index in the analyzer registry (0..31 or >= 32). */
    readonly expertSlot?: number;
    /** Canonical string identifier of this expert (e.g. 'complexity', 'constants'). */
    readonly expertId: string;
    /** Contiguous list of review items routed to this expert. */
    readonly items: readonly TItem[];
}

/**
 * Consolidated execution plan produced by the GroupedExpertDispatcher.
 */
export interface GroupedDispatchPlan<
    TItem extends DispatchableReviewItem = DispatchableReviewItem,
> {
    /** Total number of unique input items evaluated. */
    readonly totalItems: number;
    /** Dispatched per-expert execution batches. */
    readonly batches: readonly ExpertExecutionBatch<TItem>[];
    /** Bitwise OR union of all active expert bits across all items (lower 32 bits). */
    readonly activeExpertMask: number;
    /** Unbounded bigint union of all active expert bits across all items. */
    readonly activeExpertMaskBigInt?: AnalyzerMask;
    /** Array of active expert string identifiers. */
    readonly activeExpertIds: readonly string[];
    /** Average activation ratio across all items (0.0 to 1.0). */
    readonly averageActivationRatio: number;
}

/**
 * Function contract for executing a single analyzer kernel over a contiguous batch of items.
 */
export type BatchedKernelExecutor<TItem extends DispatchableReviewItem, TResult> = (
    expertId: string,
    batchItems: readonly TItem[],
) => Promise<readonly TResult[]> | readonly TResult[];

function scatterWordToBuckets<TItem extends DispatchableReviewItem>(
    item: TItem,
    word: number,
    baseSlot: number,
    buckets: Array<TItem[] | undefined>,
    totalSlots: number,
): number {
    let activeInItem = 0;
    let remaining = word >>> 0;
    while (remaining !== 0) {
        const lsb = (remaining & -remaining) >>> 0;
        const slot = baseSlot + (CLZ32_HIGH_BIT - Math.clz32(lsb));
        remaining = (remaining ^ lsb) >>> 0;
        if (slot >= totalSlots) {
            break;
        }
        let bucket = buckets[slot];
        if (bucket === undefined) {
            bucket = [];
            buckets[slot] = bucket;
        }
        bucket.push(item);
        activeInItem++;
    }
    return activeInItem;
}

function scatterHighMaskToBuckets<TItem extends DispatchableReviewItem>(
    item: TItem,
    upperMask: AnalyzerMask,
    buckets: Array<TItem[] | undefined>,
    totalSlots: number,
): number {
    let activeInItem = 0;
    let remHigh = upperMask;
    let chunkBase = TOTAL_ROUTER_EXPERTS;
    while (remHigh > EMPTY_ANALYZER_MASK && chunkBase < totalSlots) {
        const chunkWord = Number(remHigh & UINT32_LOWER_MASK) >>> 0;
        if (chunkWord !== 0) {
            activeInItem += scatterWordToBuckets(item, chunkWord, chunkBase, buckets, totalSlots);
        }
        remHigh >>= BIG_WORD_SHIFT;
        chunkBase += TOTAL_ROUTER_EXPERTS;
    }
    return activeInItem;
}

function resolveExpertIdentity(slot: number): { expertBit: number; expertId: string } {
    if (slot < TOTAL_ROUTER_EXPERTS) {
        const expertBit = (1 << slot) >>> 0;
        const profile = EXPERT_BY_BIT.get(expertBit);
        const expertId = profile?.id ?? getAnalyzerIdBySlot(slot) ?? `unknown_expert_${slot}`;
        return { expertBit, expertId };
    }
    const expertId = getAnalyzerIdBySlot(slot) ?? `unknown_expert_${slot}`;
    return { expertBit: 0, expertId };
}

/**
 * GroupedExpertDispatcher implements DeepEP-style All-to-All Dispatch for AST slices and files.
 */
export class GroupedExpertDispatcher {
    /**
     * Builds a grouped dispatch plan from an array of review items.
     *
     * Clusters items by active expert slot (supporting both legacy 32-bit activeMask and
     * unbounded activeMaskBigInt), coalescing disparate slices into contiguous batches.
     *
     * @param items - Array of dispatchable review items with activeMask/activeMaskBigInt.
     * @returns Consolidated GroupedDispatchPlan.
     */
    public buildDispatchPlan<TItem extends DispatchableReviewItem>(
        items: readonly TItem[],
    ): GroupedDispatchPlan<TItem> {
        if (items.length === 0) {
            return {
                totalItems: 0,
                batches: [],
                activeExpertMask: 0,
                activeExpertMaskBigInt: EMPTY_ANALYZER_MASK,
                activeExpertIds: [],
                averageActivationRatio: 0,
            };
        }

        const totalSlots = Math.max(TOTAL_ROUTER_EXPERTS, getRegisteredAnalyzerCount());
        const buckets: Array<TItem[] | undefined> = new Array(totalSlots);
        let unionLow32 = 0;
        let unionHighBig = EMPTY_ANALYZER_MASK;
        let cumulativeRatio = 0;

        for (let i = 0; i < items.length; i++) {
            const item = items[i];
            const bigMask = item.activeMaskBigInt;
            const hasPositiveBig = bigMask !== undefined && bigMask > EMPTY_ANALYZER_MASK;
            let lowWord = item.activeMask >>> 0;
            if (hasPositiveBig) {
                lowWord = (lowWord | Number(bigMask & UINT32_LOWER_MASK)) >>> 0;
            }
            unionLow32 = (unionLow32 | lowWord) >>> 0;
            let activeInItem = scatterWordToBuckets(item, lowWord, 0, buckets, totalSlots);

            if (hasPositiveBig) {
                const upperMask = bigMask >> BIG_WORD_SHIFT;
                if (upperMask !== EMPTY_ANALYZER_MASK) {
                    unionHighBig |= upperMask << BIG_WORD_SHIFT;
                    activeInItem += scatterHighMaskToBuckets(item, upperMask, buckets, totalSlots);
                }
            }
            cumulativeRatio += activeInItem / totalSlots;
        }

        const batches: ExpertExecutionBatch<TItem>[] = [];
        const activeExpertIds: string[] = [];
        for (let slot = 0; slot < totalSlots; slot++) {
            const bucketItems = buckets[slot];
            if (bucketItems !== undefined && bucketItems.length > 0) {
                const { expertBit, expertId } = resolveExpertIdentity(slot);
                batches.push({
                    expertBit,
                    expertSlot: slot,
                    expertId,
                    items: bucketItems,
                });
                const knownId = getAnalyzerIdBySlot(slot);
                if (knownId !== undefined) {
                    activeExpertIds.push(knownId);
                }
            }
        }

        const activeExpertMask = unionLow32 >>> 0;
        const activeExpertMaskBigInt = unionHighBig | BigInt(activeExpertMask);
        const averageActivationRatio = Number((cumulativeRatio / items.length).toFixed(3));

        return {
            totalItems: items.length,
            batches,
            activeExpertMask,
            activeExpertMaskBigInt,
            activeExpertIds,
            averageActivationRatio,
        };
    }

    /**
     * Executes the grouped dispatch plan using the provided batch kernel executor.
     *
     * Cooperatively yields the event loop periodically to prevent starving UI / daemon loops.
     *
     * @param plan - Grouped dispatch plan.
     * @param executor - Async or sync kernel executor function.
     * @returns Map of expertId to array of raw execution results.
     */
    public async executeBatches<TItem extends DispatchableReviewItem, TResult>(
        plan: GroupedDispatchPlan<TItem>,
        executor: BatchedKernelExecutor<TItem, TResult>,
    ): Promise<Map<string, readonly TResult[]>> {
        const resultsByExpert = new Map<string, readonly TResult[]>();

        for (let i = 0; i < plan.batches.length; i++) {
            const batch = plan.batches[i];
            const batchResults = await executor(batch.expertId, batch.items);
            resultsByExpert.set(batch.expertId, batchResults);

            if ((i + 1) % BATCH_YIELD_INTERVAL === 0) {
                await new Promise((resolve) => setImmediate(resolve));
            }
        }

        return resultsByExpert;
    }
}

/** Default singleton instance of GroupedExpertDispatcher. */
export const defaultGroupedExpertDispatcher = new GroupedExpertDispatcher();
