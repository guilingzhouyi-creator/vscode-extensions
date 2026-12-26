/**
 * Module: Core Engine — Native Acceleration Substantive Entrypoint
 * File Path: src/core/native/index.ts
 * Architecture Role: Substantive facade for native acceleration kernel status probing,
 *   invariant validation, and re-export of native types and bridge dispatchers.
 * Dependencies & Triggers: Consumed across analyzers, diff pipeline, and performance benchmarks.
 * Responsibilities:
 *   1. Re-export native types and bridge singletons/helpers;
 *   2. Provide runtime environment probe for active native vs pure-JS engine status;
 *   3. Enforce defensive capability and structure validation on NativeCoreStatus objects.
 * Exit Semantics & Design Rationale: Throws TypeError on invalid candidate inspection;
 *   excludes internal *Shim functions so callers bind only to the dual-track bridge contract.
 */

import { getNativeCoreStatus } from './native-bridge';
import type { NativeCoreStatus } from './native-types';

// Only the native-* contract and its types form the public surface. The *Shim
// symbols stay reachable inside native-bridge, which is their sole consumer, so
// they are deliberately not re-exported here.
export * from './native-types';
export * from './native-bridge';

/**
 * Probes current execution environment to report active native acceleration status.
 *
 * @returns Status summary detailing whether compiled Rust bindings or pure JS shims are active.
 */
export function probeNativeAccelerationStatus(): NativeCoreStatus {
    return getNativeCoreStatus();
}

/**
 * Asserts that the active native core status satisfies operational invariants.
 *
 * @param status - Candidate status object to inspect.
 * @throws TypeError if status is null or fails structure invariants.
 */
export function assertValidNativeStatus(status: unknown): asserts status is NativeCoreStatus {
    if (!status || typeof status !== 'object') {
        throw new TypeError('NativeCoreStatus must be a non-null object');
    }
    const candidate = status as Record<string, unknown>;
    if (typeof candidate.isNativeAvailable !== 'boolean') {
        throw new TypeError('NativeCoreStatus.isNativeAvailable must be a boolean');
    }
    if (candidate.activeEngine !== 'rust-native' && candidate.activeEngine !== 'pure-js-shim') {
        throw new TypeError(
            "NativeCoreStatus.activeEngine must be 'rust-native' or 'pure-js-shim'",
        );
    }
    if (!Array.isArray(candidate.capabilities)) {
        throw new TypeError('NativeCoreStatus.capabilities must be an array');
    }
    if (
        candidate.version !== undefined &&
        (typeof candidate.version !== 'string' || candidate.version.length === 0)
    ) {
        throw new TypeError('NativeCoreStatus.version must be a non-empty string when present');
    }
}
