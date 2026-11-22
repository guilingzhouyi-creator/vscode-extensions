/**
 * Module: Unit Tests — Memory Governor & Tiered Cache Eviction
 * File Path: tests/unit/core/memory-governor.test.ts
 * Architecture Role: Verifies memory pressure telemetry calculations, tiered cache sweeps,
 *   unregister lifecycle, fail-soft error isolation, and global `sharedMemoryGovernor`
 *   integration in `MemoryGovernor`.
 * Dependencies & Triggers: Vitest unit suite; consumes `MemoryGovernor`, `CacheEvictionTier`,
 *   and `sharedMemoryGovernor` from `src/core/memory/memory-governor`.
 * Responsibilities:
 *   1. Assert `ProcessMemoryStats` shape and positive MB telemetry values;
 *   2. Assert multi-tier registration (Ephemeral, Intermediate, Durable) and selective sweeps;
 *   3. Assert unregister callback removes the cache cleanly before subsequent sweeps;
 *   4. Assert fail-soft error isolation when a cache `clear()` throws;
 *   5. Assert global `sharedMemoryGovernor` singleton integration.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    CacheEvictionTier,
    MemoryGovernor,
    sharedMemoryGovernor,
} from '../../../src/core/memory/memory-governor';

describe('Memory Governor & Tiered Cache Eviction', () => {
    it('reports valid ProcessMemoryStats telemetry and nominal pressure under configured limits', () => {
        const gov = new MemoryGovernor({
            softHeapLimitMb: 1024,
            hardHeapLimitMb: 2048,
            softRssLimitMb: 2048,
            hardRssLimitMb: 4096,
        });

        const stats = gov.getMemoryStats();
        expect(stats.rssMb).toBeGreaterThan(0);
        expect(stats.heapUsedMb).toBeGreaterThan(0);
        expect(stats.heapTotalMb).toBeGreaterThanOrEqual(stats.heapUsedMb);
        expect(stats.pressure).toBe('nominal');
    });

    it('registers multi-tier caches and sweeps selected tiers selectively', () => {
        const gov = new MemoryGovernor({
            softHeapLimitMb: 1024,
            hardHeapLimitMb: 2048,
        });
        let ephemeralCleared = 0;
        let intermediateCleared = 0;
        let durableCleared = 0;

        gov.register({
            name: 'test-ephemeral',
            tier: CacheEvictionTier.Ephemeral,
            clear: () => {
                ephemeralCleared++;
            },
            getSize: () => 10,
        });
        gov.register({
            name: 'test-intermediate',
            tier: CacheEvictionTier.Intermediate,
            clear: () => {
                intermediateCleared++;
            },
            getSize: () => 20,
        });
        gov.register({
            name: 'test-durable',
            tier: CacheEvictionTier.Durable,
            clear: () => {
                durableCleared++;
            },
            getSize: () => 30,
        });

        expect(gov.registeredCount).toBe(3);

        const sweep1 = gov.sweep(CacheEvictionTier.Ephemeral);
        expect(sweep1.cachesCleared).toBe(1);
        expect(ephemeralCleared).toBe(1);
        expect(intermediateCleared).toBe(0);
        expect(durableCleared).toBe(0);

        const sweep2 = gov.sweep([CacheEvictionTier.Intermediate, CacheEvictionTier.Durable]);
        expect(sweep2.cachesCleared).toBe(2);
        expect(ephemeralCleared).toBe(1);
        expect(intermediateCleared).toBe(1);
        expect(durableCleared).toBe(1);
    });

    it('removes caches cleanly upon unregister and skips them in sweeps', () => {
        const gov = new MemoryGovernor();
        gov.register({
            name: 'kept-ephemeral',
            tier: CacheEvictionTier.Ephemeral,
            clear: () => {},
        });
        gov.register({
            name: 'kept-intermediate',
            tier: CacheEvictionTier.Intermediate,
            clear: () => {},
        });
        gov.register({
            name: 'kept-durable',
            tier: CacheEvictionTier.Durable,
            clear: () => {},
        });

        const unreg = gov.register({
            name: 'transient-cache',
            tier: CacheEvictionTier.Ephemeral,
            clear: () => {
                throw new Error('Should not be called after unregister');
            },
        });
        expect(gov.registeredCount).toBe(4);

        unreg();
        expect(gov.registeredCount).toBe(3);

        const sweep = gov.sweep([
            CacheEvictionTier.Ephemeral,
            CacheEvictionTier.Intermediate,
            CacheEvictionTier.Durable,
        ]);
        expect(sweep.cachesCleared).toBe(3);
    });

    it('isolates throwing cache clear callbacks so healthy caches still sweep', () => {
        const gov = new MemoryGovernor();
        gov.register({
            name: 'faulty-cache',
            tier: CacheEvictionTier.Ephemeral,
            clear: () => {
                throw new Error('Exploding cache evictor');
            },
        });

        let okCleared = 0;
        gov.register({
            name: 'healthy-cache',
            tier: CacheEvictionTier.Ephemeral,
            clear: () => {
                okCleared++;
            },
        });

        expect(() => {
            gov.sweep(CacheEvictionTier.Ephemeral);
        }).not.toThrow();
        expect(okCleared).toBeGreaterThanOrEqual(1);
    });

    it('exposes an operational global sharedMemoryGovernor singleton', () => {
        expect(sharedMemoryGovernor).toBeInstanceOf(MemoryGovernor);
        const sharedStats = sharedMemoryGovernor.getMemoryStats();
        expect(sharedStats.heapUsedMb).toBeGreaterThan(0);
    });
});
