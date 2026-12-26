/**
 * Module: Core Constants - Unbounded BigInt Analyzer Mask & Dynamic Slot Registry
 * File Path: src/core/constants/analyzer-mask.ts
 * Architecture Role: Breaks the 32-bit integer ceiling of AnalyzerBit with an unbounded
 *   bigint bitset (AnalyzerMask) and a deterministic slot registry for dynamic plugin experts.
 * Dependencies & Triggers: Seeded from BUILTIN_ANALYZERS in rule-codes.ts; consumed by
 *   analyzer-bitmask.ts, grouped-dispatcher.ts, and adaptive-bias-router.ts.
 * Responsibilities:
 *   1. Seed canonical slots 0..31 matching 1n << BigInt(idx) for all built-in analyzers;
 *   2. Allocate and release dynamic analyzer slots >= 32 with hole reuse and tail trimming;
 *   3. Provide pure bigint bitwise operations and signed/unsigned 32-bit bridge helpers.
 * Exit Semantics & Design Rationale: Guards against negative bigints and empty identifiers
 *   fail-closed; maskFromLegacy32 uses >>> 0 so Bit 31 maps to 1n << 31n without sign extension.
 */

import { BUILTIN_ANALYZERS } from './rule-codes';

/** Unbounded bitset representation of active analyzers (slot N corresponds to 1n << BigInt(N)). */
export type AnalyzerMask = bigint;

/** Empty analyzer bitmask constant (zero active slots). */
export const EMPTY_ANALYZER_MASK: AnalyzerMask = 0n;

const BUILTIN_SLOT_COUNT = BUILTIN_ANALYZERS.length;
const UINT32_LOWER_MASK = 0xffffffffn;
const SINGLE_BIT = 1n;

const slotToId: Array<string | undefined> = [...BUILTIN_ANALYZERS];
const idToSlot = new Map<string, number>(
    BUILTIN_ANALYZERS.map((analyzerId, slotIndex) => [analyzerId, slotIndex]),
);

/**
 * Allocates or retrieves the canonical slot index for an analyzer identifier.
 *
 * Built-in analyzers retain immutable slots 0..31; plugin analyzers receive slots >= 32,
 * reusing any previously released dynamic slot before expanding the high-water mark.
 *
 * @param analyzerId - Non-empty canonical analyzer identifier.
 * @returns Zero-based slot index assigned to the analyzer.
 */
export function allocateAnalyzerSlot(analyzerId: string): number {
    if (typeof analyzerId !== 'string' || analyzerId.trim().length === 0) {
        throw new Error('allocateAnalyzerSlot expected non-empty analyzerId string');
    }
    const existingSlot = idToSlot.get(analyzerId);
    if (existingSlot !== undefined) {
        return existingSlot;
    }

    for (let slot = BUILTIN_SLOT_COUNT; slot < slotToId.length; slot++) {
        if (slotToId[slot] === undefined) {
            slotToId[slot] = analyzerId;
            idToSlot.set(analyzerId, slot);
            return slot;
        }
    }

    const allocatedSlot = slotToId.length;
    slotToId.push(analyzerId);
    idToSlot.set(analyzerId, allocatedSlot);
    return allocatedSlot;
}

/**
 * Releases a dynamically allocated analyzer slot (>= 32). Built-in slots 0..31 cannot be freed.
 *
 * @param analyzerId - Canonical analyzer identifier to unregister.
 * @returns True if a dynamic slot was released, false if built-in or unknown.
 */
export function releaseAnalyzerSlot(analyzerId: string): boolean {
    const slot = idToSlot.get(analyzerId);
    if (slot === undefined || slot < BUILTIN_SLOT_COUNT) {
        return false;
    }
    idToSlot.delete(analyzerId);
    slotToId[slot] = undefined;
    while (slotToId.length > BUILTIN_SLOT_COUNT && slotToId[slotToId.length - 1] === undefined) {
        slotToId.pop();
    }
    return true;
}

/**
 * Looks up the assigned slot index for an analyzer identifier.
 *
 * @param analyzerId - Canonical analyzer identifier.
 * @returns Slot index if registered, or undefined.
 */
export function getAnalyzerSlot(analyzerId: string): number | undefined {
    return idToSlot.get(analyzerId);
}

/**
 * Resolves the canonical analyzer identifier assigned to a slot index.
 *
 * @param slot - Zero-based slot index.
 * @returns Analyzer identifier if active at that slot, or undefined.
 */
export function getAnalyzerIdBySlot(slot: number): string | undefined {
    if (!Number.isInteger(slot) || slot < 0 || slot >= slotToId.length) {
        return undefined;
    }
    return slotToId[slot];
}

/**
 * Returns the upper bound of slot indices (high-water mark across built-in and dynamic slots).
 *
 * @returns Total slot table length covering all active analyzer slots.
 */
export function getRegisteredAnalyzerCount(): number {
    return slotToId.length;
}

/**
 * Resolves the single-bit bigint mask for a registered analyzer identifier.
 *
 * @param name - Canonical analyzer identifier.
 * @returns Single-bit AnalyzerMask (1n << BigInt(slot)), or 0n if unregistered.
 */
export function analyzerNameToMaskBit(name: string): AnalyzerMask {
    const slot = idToSlot.get(name);
    return slot === undefined ? EMPTY_ANALYZER_MASK : SINGLE_BIT << BigInt(slot);
}

/**
 * Encodes an iterable collection of analyzer identifiers into an unbounded bigint mask.
 *
 * @param names - Iterable collection of analyzer identifiers.
 * @returns Combined bigint AnalyzerMask covering all recognized names.
 */
export function analyzerNamesToBigMask(names: Iterable<string>): AnalyzerMask {
    let mask = EMPTY_ANALYZER_MASK;
    for (const name of names) {
        const slot = idToSlot.get(name);
        if (slot !== undefined) {
            mask |= SINGLE_BIT << BigInt(slot);
        }
    }
    return mask;
}

/**
 * Decodes an unbounded bigint AnalyzerMask into an ordered array of active analyzer IDs.
 *
 * @param mask - Unbounded bigint bitmask to decode.
 * @returns Array of active analyzer identifiers in ascending slot order.
 */
export function analyzerBigMaskToNames(mask: AnalyzerMask): string[] {
    if (mask <= EMPTY_ANALYZER_MASK) {
        return [];
    }
    const names: string[] = [];
    let remaining = mask;
    let slot = 0;
    while (remaining > EMPTY_ANALYZER_MASK && slot < slotToId.length) {
        if ((remaining & SINGLE_BIT) !== EMPTY_ANALYZER_MASK) {
            const analyzerId = slotToId[slot];
            if (analyzerId !== undefined) {
                names.push(analyzerId);
            }
        }
        remaining >>= SINGLE_BIT;
        slot++;
    }
    return names;
}

/**
 * Tests whether all bits in a target mask bit are enabled in a candidate AnalyzerMask.
 *
 * @param mask - Candidate bigint AnalyzerMask.
 * @param bit - Target single-bit or composite bigint bitmask.
 * @returns True if the bit intersection is non-zero.
 */
export function hasAnalyzerMaskBit(mask: AnalyzerMask, bit: AnalyzerMask): boolean {
    if (mask <= EMPTY_ANALYZER_MASK || bit <= EMPTY_ANALYZER_MASK) {
        return false;
    }
    return (mask & bit) !== EMPTY_ANALYZER_MASK;
}

/**
 * Counts the number of set bits in a non-negative bigint AnalyzerMask using Kernighan's loop.
 *
 * @param mask - Unbounded bigint AnalyzerMask.
 * @returns Number of active bits (0 for empty or non-positive masks).
 */
export function popcountBigMask(mask: AnalyzerMask): number {
    if (mask <= EMPTY_ANALYZER_MASK) {
        return 0;
    }
    let remaining = mask;
    let count = 0;
    while (remaining > EMPTY_ANALYZER_MASK) {
        remaining &= remaining - SINGLE_BIT;
        count++;
    }
    return count;
}

/**
 * Builds the composite AnalyzerMask containing all currently registered active analyzer slots.
 *
 * @returns Bigint mask with a bit set for every active slot in the registry.
 */
export function getAllRegisteredAnalyzersMask(): AnalyzerMask {
    let mask = EMPTY_ANALYZER_MASK;
    for (let slot = 0; slot < slotToId.length; slot++) {
        if (slotToId[slot] !== undefined) {
            mask |= SINGLE_BIT << BigInt(slot);
        }
    }
    return mask;
}

/**
 * Converts a legacy 32-bit signed or unsigned integer mask into a non-negative bigint mask.
 * Normalizes via >>> 0 so Bit 31 (1 << 31 = -2147483648) maps cleanly to 1n << 31n.
 *
 * @param mask32 - Legacy 32-bit integer mask.
 * @returns Unsigned 32-bit equivalent as bigint AnalyzerMask.
 */
export function maskFromLegacy32(mask32: number): AnalyzerMask {
    return BigInt(mask32 >>> 0);
}

/**
 * Extracts the lower 32 bits of an unbounded AnalyzerMask as an unsigned 32-bit integer.
 *
 * @param mask - Unbounded bigint AnalyzerMask.
 * @returns Unsigned 32-bit integer (0..0xffffffff).
 */
export function maskToLegacy32(mask: AnalyzerMask): number {
    if (mask <= EMPTY_ANALYZER_MASK) {
        return 0;
    }
    return Number(mask & UINT32_LOWER_MASK) >>> 0;
}
