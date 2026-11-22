/**
 * Module: Unit Test — Resource & Object Pooling Lifecycle Auditor
 * File Path: tests/unit/intelligence/resource-pooling-auditor.test.ts
 * Architecture Role: Verification test suite asserting lifecycle and economic ROI pooling checks:
 *   PRF-POL-001 (unpooled hotspot allocation), PRF-POL-002 (unsound pool implementation),
 *   and PRF-POL-003 (negative-ROI excessive pooling of tiny objects).
 * Dependencies & Triggers: Consumes vitest and resource-pooling-auditor; executed via
 *   `vitest run` or `test-parallel` filter `validate-resource-pooling-auditor`.
 * Responsibilities: Assert unpooled allocations in hot loops, lifecycle contracts
 *   (reset_state + capacity), micro-object negative-ROI penalties, and clean sound pool pass.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    evaluateResourcePooling,
    type AllocationSiteContext,
    type PoolComponentContext,
} from '../../../src/core/intelligence/resource-pooling-auditor';

describe('Resource Pooling Lifecycle Auditor', () => {
    it('flags unpooled hotspot allocations in loops while ignoring tiny and cold sites (PRF-POL-001)', () => {
        const sites: AllocationSiteContext[] = [
            {
                id: 'alloc-1',
                filePath: 'src/physics/collision.ts',
                functionName: 'solveCollisions',
                line: 45,
                isInLoopOrHotPath: true,
                allocatedType: 'ContactManifold',
                fieldCount: 16,
                isPrimitiveOrTiny: false,
                hasExpensiveConstructor: true,
                estimatedAllocFrequency: 'loop_hot',
            },
            {
                id: 'alloc-2',
                filePath: 'src/physics/math.ts',
                functionName: 'dotProduct',
                line: 12,
                isInLoopOrHotPath: true,
                allocatedType: 'Vector2',
                fieldCount: 2,
                isPrimitiveOrTiny: true,
                hasExpensiveConstructor: false,
                estimatedAllocFrequency: 'loop_hot',
            },
            {
                id: 'alloc-3',
                filePath: 'src/config/loader.ts',
                functionName: 'loadAppConfig',
                line: 80,
                isInLoopOrHotPath: false,
                allocatedType: 'FullSystemTopology',
                fieldCount: 30,
                isPrimitiveOrTiny: false,
                hasExpensiveConstructor: true,
                estimatedAllocFrequency: 'init_cold',
            },
        ];

        const result = evaluateResourcePooling(sites, []);
        expect(result.unpooledHotspots).toHaveLength(1);
        expect(result.issues).toHaveLength(1);
        expect(result.issues[0].rule).toBe('PRF-POL-001');
        expect(result.issues[0].detail?.allocatedType).toBe('ContactManifold');
    });

    it('flags unsound pool implementations lacking reset contract or capacity cap (PRF-POL-002)', () => {
        const pools: PoolComponentContext[] = [
            {
                id: 'pool-unsound',
                filePath: 'src/network/buffer_manager.ts',
                poolName: 'NetworkPacketPool',
                line: 25,
                poolKind: 'buffer_pool',
                scope: 'global_shared',
                targetType: 'PacketBuffer',
                targetIsTinyOrPrimitive: false,
                hasResetContract: false,
                hasCapacityCap: false,
                isThreadSafeOrSynchronized: true,
                consumerDomainCount: 2,
            },
        ];

        const result = evaluateResourcePooling([], pools);
        expect(result.issues).toHaveLength(1);
        expect(result.issues[0].rule).toBe('PRF-POL-002');
        expect(result.issues[0].severity).toBe('error');
        expect(result.issues[0].detail?.hasResetContract).toBe(false);
        expect(result.issues[0].detail?.hasCapacityCap).toBe(false);
    });

    it('flags negative-ROI excessive pooling of tiny value objects (PRF-POL-003)', () => {
        const pools: PoolComponentContext[] = [
            {
                id: 'pool-micro',
                filePath: 'src/math/vector_pool.ts',
                poolName: 'Vector2Pool',
                line: 15,
                poolKind: 'object_pool',
                scope: 'global_shared',
                targetType: 'Vector2',
                targetIsTinyOrPrimitive: true,
                hasResetContract: true,
                hasCapacityCap: true,
                isThreadSafeOrSynchronized: true,
                consumerDomainCount: 2,
            },
        ];

        const result = evaluateResourcePooling([], pools);
        expect(result.issues).toHaveLength(1);
        expect(result.issues[0].rule).toBe('PRF-POL-003');
        expect(result.issues[0].severity).toBe('warning');
        expect(result.issues[0].detail?.targetType).toBe('Vector2');
    });

    it('passes sound pools with reset hooks and capacity caps with zero issues', () => {
        const soundPools: PoolComponentContext[] = [
            {
                id: 'pool-sound',
                filePath: 'src/db/connection_pool.ts',
                poolName: 'DatabaseConnectionPool',
                line: 30,
                poolKind: 'connection_pool',
                scope: 'global_shared',
                targetType: 'DbConnection',
                targetIsTinyOrPrimitive: false,
                hasResetContract: true,
                hasCapacityCap: true,
                isThreadSafeOrSynchronized: true,
                consumerDomainCount: 2,
            },
            {
                id: 'pool-sound-obj',
                filePath: 'src/gameplay/actor_pool.ts',
                poolName: 'ActorInstancePool',
                line: 40,
                poolKind: 'object_pool',
                scope: 'local_private',
                targetType: 'ActorEntity',
                targetIsTinyOrPrimitive: false,
                hasResetContract: true,
                hasCapacityCap: true,
                isThreadSafeOrSynchronized: true,
                consumerDomainCount: 1,
            },
        ];

        const result = evaluateResourcePooling([], soundPools);
        expect(result.issues).toHaveLength(0);
    });
});
