/**
 * Module: Unit Test — Ring Buffer Bus Suite
 * File Path: tests/unit/core/ring-buffer-bus.test.ts
 * Architecture Role: Validation suite for the high-throughput RingBufferBus circular
 *   transport queue covering capacity normalization, wrap-around cursor invariance,
 *   overflow policies, bulk drainage, and rapid push/pop cycles.
 * Dependencies & Triggers: Consumes vitest and RingBufferBus; executed via `vitest run`
 *   or `npm run validate-ring-buffer-bus`.
 * Responsibilities: Assert FIFO ordering, overflow policies, bulk drainage, and telemetry.
 * Exit Semantics & Design Rationale: Pure in-memory data structure unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { RingBufferBus } from '../../../src/core/scheduler/ring-buffer-bus';

describe('RingBufferBus Circular Transport Queue', () => {
    it('normalizes capacity to power of two and preserves FIFO ordering', () => {
        const bus = new RingBufferBus<number>(20, 'reject');
        expect(bus.capacity()).toBe(32);
        expect(bus.size()).toBe(0);
        expect(bus.isEmpty()).toBe(true);
        expect(bus.isFull()).toBe(false);

        for (let i = 0; i < 10; i++) {
            expect(bus.push(i)).toBe(true);
        }

        expect(bus.size()).toBe(10);
        expect(bus.peek()).toBe(0);
        expect(bus.size()).toBe(10);

        for (let i = 0; i < 10; i++) {
            expect(bus.pop()).toBe(i);
        }

        expect(bus.isEmpty()).toBe(true);
        expect(bus.pop()).toBeUndefined();
    });

    it('maintains cursor invariance across continuous circular wrap-around cycles', () => {
        const bus = new RingBufferBus<number>(16, 'reject');

        for (let cycle = 0; cycle < 100; cycle++) {
            for (let i = 0; i < 10; i++) {
                expect(bus.push(cycle * 10 + i)).toBe(true);
            }
            for (let i = 0; i < 10; i++) {
                expect(bus.pop()).toBe(cycle * 10 + i);
            }
        }

        expect(bus.isEmpty()).toBe(true);
    });

    it('enforces reject and drop_oldest overflow policies accurately', () => {
        const rejectBus = new RingBufferBus<number>(16, 'reject');
        for (let i = 0; i < 16; i++) {
            expect(rejectBus.push(i)).toBe(true);
        }
        expect(rejectBus.isFull()).toBe(true);
        expect(rejectBus.push(999)).toBe(false);

        const rejectMetrics = rejectBus.getMetrics();
        expect(rejectMetrics.totalRejected).toBe(1);
        expect(rejectMetrics.currentSize).toBe(16);

        const dropBus = new RingBufferBus<number>(16, 'drop_oldest');
        for (let i = 0; i < 16; i++) {
            expect(dropBus.push(i)).toBe(true);
        }
        expect(dropBus.isFull()).toBe(true);

        dropBus.push(16);
        dropBus.push(17);

        const dropMetrics = dropBus.getMetrics();
        expect(dropMetrics.totalDropped).toBe(2);
        expect(dropMetrics.currentSize).toBe(16);
        expect(dropBus.pop()).toBe(2);
    });

    it('supports bulk drainInto and drainAll transfers without leaking slots', () => {
        const bus = new RingBufferBus<number>(64, 'reject');
        for (let i = 0; i < 30; i++) {
            bus.push(i);
        }

        const sink: number[] = [];
        const drained = bus.drainInto(sink, 10);
        expect(drained).toBe(10);
        expect(sink).toHaveLength(10);
        expect(sink[0]).toBe(0);
        expect(sink[9]).toBe(9);
        expect(bus.size()).toBe(20);

        const remaining = bus.drainAll();
        expect(remaining).toHaveLength(20);
        expect(remaining[0]).toBe(10);
        expect(remaining[19]).toBe(29);
        expect(bus.isEmpty()).toBe(true);
    });

    it('handles high-throughput push/pop cycles with accurate telemetry bounds', () => {
        const bus = new RingBufferBus<number>(512, 'drop_oldest');
        const iterations = 50_000;

        for (let i = 0; i < iterations; i++) {
            bus.push(i);
            if ((i & 1) === 0) {
                bus.pop();
            }
        }

        const metrics = bus.getMetrics();
        expect(metrics.totalPushed).toBe(iterations);
        expect(metrics.highWaterMark).toBeLessThanOrEqual(512);
    });
});
