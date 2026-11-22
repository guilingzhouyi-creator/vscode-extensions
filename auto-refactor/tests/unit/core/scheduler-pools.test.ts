/**
 * Module: Unit Test — Execution Scheduler & Worker Pools Suite
 * File Path: tests/unit/core/scheduler-pools.test.ts
 * Architecture Role: Integration test suite validating the multi-tier execution scheduler,
 *   preemptive priority dispatch, timeout cancellation, analyzer instance pooling, and
 *   graceful shutdown semantics.
 * Dependencies & Triggers: Consumes vitest, WorkerPoolManager, TaskPriority, and
 *   defaultWorkerPoolManager; executed via `vitest run` or `npm run validate-scheduler-pools`.
 * Responsibilities: Assert task resolution, priority ordering, timeouts, pooling, and shutdown.
 * Exit Semantics & Design Rationale: Pure in-memory async scheduler tests; shuts down pools cleanly.
 */

import { describe, expect, it } from 'vitest';
import { TaskPriority } from '../../../src/core/scheduler/execution-scheduler';
import {
    WorkerPoolManager,
    defaultWorkerPoolManager,
} from '../../../src/core/scheduler/worker-pool-manager';

describe('WorkerPoolManager & Execution Scheduler', () => {
    it('executes single and batch tasks and resolves outputs in submission order', async () => {
        expect(defaultWorkerPoolManager).toBeDefined();
        const pool = new WorkerPoolManager({ maxConcurrency: 4 });

        const result = await pool.submit({
            id: 'task-basic-1',
            domain: 'test',
            priority: TaskPriority.NORMAL,
            targetKind: 'in_process',
            input: { value: 42 },
            createdAt: Date.now(),
            execute: async (input) => input.value * 2,
        });
        expect(result).toBe(84);

        const batchResults = await pool.submitBatch([
            {
                id: 'batch-1',
                domain: 'test',
                priority: TaskPriority.NORMAL,
                targetKind: 'in_process',
                input: 10,
                createdAt: Date.now(),
                execute: (n) => n + 1,
            },
            {
                id: 'batch-2',
                domain: 'test',
                priority: TaskPriority.NORMAL,
                targetKind: 'in_process',
                input: 20,
                createdAt: Date.now(),
                execute: (n) => n + 2,
            },
        ]);
        expect(batchResults).toEqual([11, 22]);

        await pool.shutdown();
    });

    it('dispatches queued tasks in preemptive priority order (CRITICAL > HIGH > LOW > IDLE)', async () => {
        const pool = new WorkerPoolManager({ maxConcurrency: 1, starvationAgeMs: 100_000 });
        const executionOrder: string[] = [];

        const blocker = pool.submit({
            id: 'blocker',
            domain: 'test',
            priority: TaskPriority.NORMAL,
            targetKind: 'in_process',
            input: null,
            createdAt: Date.now(),
            execute: async () => {
                await new Promise((resolve) => setTimeout(resolve, 60));
                executionOrder.push('blocker');
            },
        });

        const lowTask = pool.submit({
            id: 'low-task',
            domain: 'test',
            priority: TaskPriority.LOW,
            targetKind: 'in_process',
            input: null,
            createdAt: Date.now(),
            execute: async () => {
                executionOrder.push('low');
            },
        });

        const idleTask = pool.submit({
            id: 'idle-task',
            domain: 'test',
            priority: TaskPriority.IDLE,
            targetKind: 'in_process',
            input: null,
            createdAt: Date.now(),
            execute: async () => {
                executionOrder.push('idle');
            },
        });

        const highTask = pool.submit({
            id: 'high-task',
            domain: 'test',
            priority: TaskPriority.HIGH,
            targetKind: 'in_process',
            input: null,
            createdAt: Date.now(),
            execute: async () => {
                executionOrder.push('high');
            },
        });

        const criticalTask = pool.submit({
            id: 'critical-task',
            domain: 'test',
            priority: TaskPriority.CRITICAL,
            targetKind: 'in_process',
            input: null,
            createdAt: Date.now(),
            execute: async () => {
                executionOrder.push('critical');
            },
        });

        await Promise.all([blocker, lowTask, idleTask, highTask, criticalTask]);
        expect(executionOrder).toEqual(['blocker', 'critical', 'high', 'low', 'idle']);

        await pool.shutdown();
    });

    it('rejects tasks exceeding timeoutMs and increments failedTasks metric', async () => {
        const pool = new WorkerPoolManager({ maxConcurrency: 2 });

        await expect(
            pool.submit({
                id: 'stuck-task',
                domain: 'test',
                priority: TaskPriority.NORMAL,
                targetKind: 'in_process',
                input: null,
                timeoutMs: 30,
                createdAt: Date.now(),
                execute: async () => {
                    await new Promise((resolve) => setTimeout(resolve, 200));
                },
            }),
        ).rejects.toThrow('timed out after 30ms');

        expect(pool.getMetrics().failedTasks).toBe(1);
        await pool.shutdown();
    });

    it('pools and reuses analyzer instances without extra factory invocations', async () => {
        const pool = new WorkerPoolManager({ maxConcurrency: 4 });
        let instanceCreations = 0;

        const factory = (): { instanceId: string } => {
            instanceCreations++;
            return { instanceId: `analyzer-${instanceCreations}` };
        };

        const inst1 = pool.acquireAnalyzer('comments', factory);
        const inst2 = pool.acquireAnalyzer('comments', factory);
        expect(instanceCreations).toBe(2);

        pool.releaseAnalyzer('comments', inst1);
        pool.releaseAnalyzer('comments', inst2);

        const instReused1 = pool.acquireAnalyzer('comments', factory);
        const instReused2 = pool.acquireAnalyzer('comments', factory);
        expect(instanceCreations).toBe(2);
        expect([inst1, inst2]).toContain(instReused1);
        expect([inst1, inst2]).toContain(instReused2);

        await pool.shutdown();
    });

    it('collects telemetry metrics and rejects submissions after graceful shutdown', async () => {
        const pool = new WorkerPoolManager({ maxConcurrency: 2 });

        for (let i = 0; i < 10; i++) {
            await pool.submit({
                id: `task-metric-${i}`,
                domain: 'test',
                priority: TaskPriority.NORMAL,
                targetKind: 'in_process',
                input: i,
                createdAt: Date.now(),
                execute: async (n) => {
                    await new Promise((resolve) => setTimeout(resolve, 5));
                    return n;
                },
            });
        }

        const metrics = pool.getMetrics();
        expect(metrics.completedTasks).toBe(10);
        expect(metrics.queueDepth).toBe(0);
        expect(metrics.averageLatencyMs).toBeGreaterThanOrEqual(0);
        expect(metrics.workerCapacity).toBeGreaterThanOrEqual(2);

        await pool.shutdown();

        await expect(
            pool.submit({
                id: 'late-task',
                domain: 'test',
                priority: TaskPriority.HIGH,
                targetKind: 'in_process',
                input: null,
                createdAt: Date.now(),
                execute: () => 1,
            }),
        ).rejects.toThrow('shutting down');
    });
});
