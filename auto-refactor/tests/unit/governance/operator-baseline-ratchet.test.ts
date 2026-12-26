/**
 * Module: Unit Test — Performance Operator & Hot-Path Baseline Ratchet Governance
 * File Path: tests/unit/governance/operator-baseline-ratchet.test.ts
 * Architecture Role: Enforces structural completeness and monotonic non-zero floor invariants on
 *   `bench/hot-paths-baseline.json` and `bench/operators-baseline.json`.
 * Dependencies & Triggers: Consumes vitest, node:fs, and node:path; executed under `vitest run`.
 * Responsibilities: Verify every required hot-path and native/TS mathematical operator metric is
 *   present in the frozen baselines with positive finite timing floors and valid metadata.
 * Exit Semantics & Design Rationale: Read-only schema & coverage check preventing silent omission
 *   of newly optimized operators from CI regression ratchets.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(TEST_DIR, '../../..');

const REQUIRED_HOT_PATHS = ['mask-source', 'cmp-rules', 'governance-scan'] as const;

const REQUIRED_OPERATORS = [
    'native:preflight-avx2-ascii-64k',
    'native:preflight-unicode-64k',
    'native:pattern-teddy16-multi',
    'native:histogram-diff-affix-1k',
    'native:graph-csr-tarjan-500',
    'native:dataflow-rpo-worklist',
    'native:clone-minhash-lsh-120',
    'ts:warshall-bitmatrix-128',
    'ts:grouped-dispatcher-clz32',
    'ts:prefix-triage-zero-trim',
    'ts:adaptive-bias-jeffreys',
    'ts:semantic-correlation-linear',
    'ts:dspark-jeffreys-rollout',
    'ts:mcts-3ply-cow-fork',
] as const;

const ALLOC_TRACKED_TS_OPERATORS = [
    'ts:warshall-bitmatrix-128',
    'ts:grouped-dispatcher-clz32',
    'ts:prefix-triage-zero-trim',
    'ts:adaptive-bias-jeffreys',
    'ts:semantic-correlation-linear',
    'ts:dspark-jeffreys-rollout',
] as const;

describe('Performance Hot-Path & Operator Baseline Ratchets', () => {
    it('enforces complete positive baselines in bench/hot-paths-baseline.json', () => {
        const baselinePath = path.join(REPO_ROOT, 'bench', 'hot-paths-baseline.json');
        expect(fs.existsSync(baselinePath)).toBe(true);
        const parsed = JSON.parse(fs.readFileSync(baselinePath, 'utf8')) as {
            generatedAt: string;
            corpusBytes: number;
            paths: Record<string, number>;
        };
        expect(typeof parsed.generatedAt).toBe('string');
        expect(parsed.corpusBytes).toBeGreaterThan(7_000_000);
        for (const key of REQUIRED_HOT_PATHS) {
            expect(parsed.paths[key]).toBeGreaterThan(0);
            expect(Number.isFinite(parsed.paths[key])).toBe(true);
        }
    });

    it('enforces 14-operator coverage, tight spread, and alloc telemetry in operators-baseline.json', () => {
        const baselinePath = path.join(REPO_ROOT, 'bench', 'operators-baseline.json');
        expect(fs.existsSync(baselinePath)).toBe(true);
        const parsed = JSON.parse(fs.readFileSync(baselinePath, 'utf8')) as {
            schemaVersion: number;
            tolerancePct: number;
            warmupRounds: number;
            rounds: number;
            metrics: Record<
                string,
                {
                    name: string;
                    iterations: number;
                    bestMs: number;
                    worstMs: number;
                    usPerOp: number;
                    rounds: number;
                    allocBytesPerOp?: number;
                }
            >;
        };
        expect(parsed.schemaVersion).toBe(1);
        expect(parsed.tolerancePct).toBeGreaterThan(0);
        expect(parsed.tolerancePct).toBeLessThanOrEqual(20);
        expect(parsed.warmupRounds).toBeGreaterThanOrEqual(3);
        expect(parsed.rounds).toBeGreaterThanOrEqual(5);

        for (const name of REQUIRED_OPERATORS) {
            const metric = parsed.metrics[name];
            expect(metric, `missing operator baseline for ${name}`).toBeDefined();
            expect(metric.name).toBe(name);
            expect(metric.iterations).toBeGreaterThan(0);
            expect(metric.bestMs).toBeGreaterThanOrEqual(3);
            expect(metric.worstMs).toBeGreaterThanOrEqual(metric.bestMs);
            expect(
                metric.worstMs / metric.bestMs,
                `excessive spread for ${name}: ${metric.bestMs}..${metric.worstMs} ms`,
            ).toBeLessThanOrEqual(2.5);
            expect(metric.usPerOp).toBeGreaterThan(0);
        }

        for (const name of ALLOC_TRACKED_TS_OPERATORS) {
            const metric = parsed.metrics[name];
            expect(typeof metric.allocBytesPerOp, `missing allocBytesPerOp for ${name}`).toBe(
                'number',
            );
            expect(metric.allocBytesPerOp).toBeGreaterThanOrEqual(0);
        }
    });
});
