/**
 * Module: Test Fixtures — Shared In-Memory Fakes and Time Isolation Utilities
 * File Path: test/fixtures/fakes.ts
 * Architecture Role: Test infrastructure layer providing high-fidelity reusable in-memory doubles
 *   and deterministic time freezing utilities across workspace-timing test suites.
 * Dependencies & Triggers: Consumes out/domain/models; required by test suites across application, cache, and domain layers.
 * Responsibilities:
 *   1. Provide withFixedNow deterministic system clock freezing for sync and async execution;
 *   2. Provide FakeStorageCoordinator, FakeJournalWriter, FakeRecoveryService, FakeJournalStore, FakeGlobalStore;
 *   3. Provide factory functions for clean test datasets (createEmptyTimingData, createEmptyGlobalData);
 *   4. Provide loadCompiled() CJS bridge to compiled out/ modules without violating test rootDir or coverage layout.
 * Exit Semantics & Design Rationale: Pure test fixture library exporting deterministic test doubles; zero external production dependencies.
 */

import path from 'node:path';
import { createRequire } from 'node:module';

const outRequire = createRequire(path.join(__dirname, '../../out/_anchor.js'));

/**
 * Loads a compiled artifact relative to `workspace-timing/out/`.
 */
export function loadCompiled(relPath: string) {
    return outRequire('./' + relPath.replace(/^\.?\//, ''));
}

export const { createEmptyTimingData } = loadCompiled('domain/models.js');

export function createEmptyGlobalData() {
    return { version: 1, totalMs: 0, workspaces: {}, lastUpdatedAt: 0 };
}

type FixedDateArgs =
    | []
    | [number | string | Date]
    | [number, number, number?, number?, number?, number?, number?];

/**
 * 在固定时刻内运行回调：冻结 Date（覆盖 Date.now() 与 new Date()），
 * 防止用例在午夜前后的前 10~30 分钟执行时跨越自然日边界导致今日累计切分偏差。
 * 支持同步与异步回调函数。
 */
export function withFixedNow<T>(iso: string, fn: () => T): T {
    const RealDate = Date;
    const fixedMs = new RealDate(iso).getTime();
    class FixedDate extends RealDate {
        constructor(...args: FixedDateArgs) {
            if (args.length === 0) {
                super(fixedMs);
            } else if (args.length === 1) {
                super(args[0]);
            } else {
                super(
                    args[0],
                    args[1],
                    args[2] ?? 0,
                    args[3] ?? 0,
                    args[4] ?? 0,
                    args[5] ?? 0,
                    args[6] ?? 0,
                );
            }
        }
        static now(): number {
            return fixedMs;
        }
    }
    global.Date = FixedDate as unknown as DateConstructor;
    try {
        const res = fn();
        if (res && typeof (res as { then?: unknown }).then === 'function') {
            return (res as unknown as Promise<unknown>).finally(() => {
                global.Date = RealDate;
            }) as unknown as T;
        }
        global.Date = RealDate;
        return res;
    } catch (err) {
        global.Date = RealDate;
        throw err;
    }
}

export class FakeStorageCoordinator {
    data;
    saved = [];

    constructor(initialData = null) {
        this.data = initialData;
    }

    async load() {
        return { data: this.data, source: 'fake' };
    }

    async save(data, _forceFileBackup = false) {
        this.saved.push({ ...data });
        this.data = { ...data };
    }
}

export class FakeJournalWriter {
    flushed = [];

    async flushAll() { return 0; }
    async truncate() { return true; }
    async tryFlush() { return false; }
    push(): void { /* no-op */ }
    updateFlushInterval(): void { /* no-op */ }
}

export class FakeRecoveryService {
    recoveredData;

    constructor(recoveredData = null) {
        this.recoveredData = recoveredData;
    }

    async recover(_retentionDays?: number) {
        if (this.recoveredData) {
            return this.recoveredData;
        }
        return {
            version: 2,
            totalMs: 0,
            currentSessionStartMs: 0,
            lastSavedAtMs: 0,
            isEnabled: true,
            sessions: [],
            dailyTotals: {},
        };
    }
}

export class FakeJournalStore {
    slices;
    appendCalls = [];
    truncateCalls = 0;
    inFlight = 0;
    maxConcurrentAppend = 0;
    failAppend = false;

    constructor(slices = []) {
        this.slices = [...slices];
    }

    async exists() { return true; }
    async readJournal() { return [...this.slices]; }

    async truncate() {
        this.slices = [];
        this.truncateCalls++;
    }

    async delete() { this.slices = []; }

    async appendBatch(batch) {
        this.inFlight++;
        this.maxConcurrentAppend = Math.max(this.maxConcurrentAppend, this.inFlight);
        if (this.failAppend) {
            this.inFlight--;
            throw new Error('disk full');
        }
        this.slices.push(...batch);
        this.appendCalls.push([...batch]);
        this.inFlight--;
    }
}

export class FakeGlobalStore {
    data;
    available = true;
    saveCalls = 0;
    failSave = false;

    constructor(initial = null) {
        this.data = initial ?? createEmptyGlobalData();
    }

    isAvailable() { return this.available; }
    async load() { return JSON.parse(JSON.stringify(this.data)); }

    async save(d) {
        this.saveCalls++;
        if (this.failSave) throw new Error('quota exceeded');
        this.data = JSON.parse(JSON.stringify(d));
    }

    async delete() { this.data = createEmptyGlobalData(); }
}
