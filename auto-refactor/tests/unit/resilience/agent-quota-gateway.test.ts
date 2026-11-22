/**
 * Module: Unit Tests — Agent Quota Gateway & Lease Lifecycle
 * File Path: tests/unit/resilience/agent-quota-gateway.test.ts
 * Architecture Role: Verifies tier quota registration, lease acquisition and release,
 *     concurrency caps with CRITICAL priority burst concession, token-bucket rate limiting,
 *     and deterministic TTL expiration sweeps.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `AgentQuotaGateway`, `DEFAULT_TIER_QUOTAS`, and `TaskPriority`.
 * Responsibilities:
 *     1. Assert interactive/batch tier initialization and lease grant/release metrics;
 *     2. Assert concurrency ceiling rejection for NORMAL and burst concession for CRITICAL;
 *     3. Assert token-bucket rate-limit rejection and deterministic fake-clock TTL sweep.
 * Exit Semantics & Design Rationale: Uses `vi.useFakeTimers()` in TTL sweep tests for
 *     zero-sleep determinism and restores real timers in `afterEach`.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import {
    AgentQuotaGateway,
    DEFAULT_TIER_QUOTAS,
} from '../../../src/core/scheduler/agent-quota-gateway';
import { TaskPriority } from '../../../src/core/scheduler/execution-scheduler';

afterEach(() => {
    vi.useRealTimers();
});

describe('AgentQuotaGateway tier registration and concurrency bursts', () => {
    it('registers interactive/batch tiers and tracks lease acquire/release metrics', () => {
        expect(DEFAULT_TIER_QUOTAS.interactive).toBeDefined();
        const gateway = new AgentQuotaGateway();
        gateway.registerAgent('agent-interactive-1', 'interactive');
        gateway.registerAgent('agent-batch-1', 'batch');

        const firstLease = gateway.acquireLease('agent-interactive-1', TaskPriority.NORMAL);
        expect(firstLease.granted).toBe(true);
        expect(firstLease.lease?.agentId).toBe('agent-interactive-1');
        expect(firstLease.lease?.tier).toBe('interactive');
        expect(gateway.getMetrics('agent-interactive-1')?.activeLeases).toBe(1);
        expect(gateway.getMetrics('agent-interactive-1')?.totalGranted).toBe(1);

        const leaseId = firstLease.lease?.leaseId ?? '';
        expect(gateway.releaseLease(leaseId)).toBe(true);
        expect(gateway.getMetrics('agent-interactive-1')?.activeLeases).toBe(0);
    });

    it('enforces concurrency caps while allowing critical burst headroom', () => {
        const gateway = new AgentQuotaGateway();
        gateway.registerAgent('agent-bg', 'background', {
            maxConcurrentTasks: 2,
            burstCapacity: 10,
        });

        expect(gateway.acquireLease('agent-bg', TaskPriority.NORMAL).granted).toBe(true);
        expect(gateway.acquireLease('agent-bg', TaskPriority.NORMAL).granted).toBe(true);

        const thirdNormal = gateway.acquireLease('agent-bg', TaskPriority.NORMAL);
        expect(thirdNormal.granted).toBe(false);
        expect(thirdNormal.reason).toContain('Concurrency limit exceeded');

        expect(gateway.acquireLease('agent-bg', TaskPriority.CRITICAL).granted).toBe(true);
        expect(gateway.acquireLease('agent-bg', TaskPriority.CRITICAL).granted).toBe(false);
    });
});

describe('AgentQuotaGateway token-bucket throttling and TTL sweeps', () => {
    it('rejects requests when token-bucket capacity is exhausted', () => {
        const gateway = new AgentQuotaGateway();
        gateway.registerAgent('agent-throttled', 'batch', {
            burstCapacity: 3,
            tokensPerMinute: 60,
            maxConcurrentTasks: 10,
        });

        expect(gateway.acquireLease('agent-throttled').granted).toBe(true);
        expect(gateway.acquireLease('agent-throttled').granted).toBe(true);
        expect(gateway.acquireLease('agent-throttled').granted).toBe(true);

        const rejected = gateway.acquireLease('agent-throttled');
        expect(rejected.granted).toBe(false);
        expect(rejected.reason).toContain('Rate limit');

        const metrics = gateway.getMetrics('agent-throttled');
        expect(metrics?.totalGranted).toBe(3);
        expect(metrics?.totalRejected).toBe(1);
    });

    it('sweeps expired short-lived leases deterministically under fake clock', () => {
        vi.useFakeTimers();
        vi.setSystemTime(1_700_000_000_000);

        const gateway = new AgentQuotaGateway();
        gateway.registerAgent('agent-short-lived', 'interactive', {
            leaseTtlMs: 20,
            burstCapacity: 10,
        });

        const shortLease = gateway.acquireLease('agent-short-lived');
        expect(shortLease.granted).toBe(true);
        expect(gateway.getMetrics('agent-short-lived')?.activeLeases).toBe(1);

        vi.advanceTimersByTime(40);
        expect(gateway.sweepExpiredLeases()).toBe(1);

        const afterSweep = gateway.getMetrics('agent-short-lived');
        expect(afterSweep?.activeLeases).toBe(0);
        expect(afterSweep?.totalExpired).toBe(1);
    });
});
