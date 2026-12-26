/**
 * Module: Unit Tests — Seven-Stage Sparse Review Scheduler
 * File Path: tests/unit/core/sparse-scheduler.test.ts
 * Architecture Role: Verifies dynamic semantic partitioning, workload balancing, context caching,
 *   reviewer cascade event bus, and seven-stage sparse review orchestration via `dist/api`.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` exports (`defaultDynamicPartitioner`,
 *   `ReviewContextCache`, `ReviewEventBus`, `SparseOrchestrator`).
 * Responsibilities:
 *   1. Assert `defaultDynamicPartitioner` groups files by module affinity without rigid slicing;
 *   2. Assert `ReviewContextCache` stores and retrieves entries by content hash with hit/miss metrics;
 *   3. Assert `ReviewEventBus` dispatches cascade events and respects unsubscribe;
 *   4. Assert `SparseOrchestrator` completes the 7-stage review cycle with cascade recheck findings.
 * Exit Semantics & Design Rationale: Pure in-memory assertions with deterministic cache timestamp.
 */

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { ReviewCascadeEvent, ReviewContextEntry } from '../../../src/core/scheduler';

const requireFromHere = createRequire(import.meta.url);
const { defaultDynamicPartitioner, ReviewContextCache, ReviewEventBus, SparseOrchestrator } =
    requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const FIXED_CACHED_AT_MS = 1_700_000_000_000;

describe('Seven-Stage Sparse Review Scheduler', () => {
    it('clusters files by directory module affinity in DynamicPartitioner', () => {
        const mockFiles = [
            'src/core/cache/memory-store.ts',
            'src/core/cache/disk-store.ts',
            'src/core/cache/lru-policy.ts',
            'src/core/ast/parser.ts',
            'src/core/ast/predicates.ts',
            'src/core/ast/projector.ts',
            'src/utils/format.ts',
            'src/utils/logger.ts',
            'src/api.ts',
        ];

        const contents = new Map<string, string>();
        for (const file of mockFiles) {
            contents.set(file, `// File: ${file}\nexport function doWork() { return 1; }`);
        }

        const partitions = defaultDynamicPartitioner.createPartitions(mockFiles, contents);
        expect(partitions.length).toBeGreaterThanOrEqual(3);

        const cachePart = partitions.find((part) => part.id.includes('core-cache'));
        expect(cachePart).toBeDefined();
        expect(cachePart?.primaryFiles).toHaveLength(3);
        expect(cachePart?.estimatedWorkload).toBeGreaterThan(0);
        expect(cachePart?.activeDomains.length).toBeGreaterThanOrEqual(4);

        const astPart = partitions.find((part) => part.id.includes('core-ast'));
        expect(astPart).toBeDefined();
        expect(astPart?.primaryFiles).toHaveLength(3);
        expect(astPart?.dominantRole).toBe('algorithm_computation');
    });

    it('tracks fingerprint hits, misses, and hitRatio in ReviewContextCache', () => {
        const cache = new ReviewContextCache();
        const filePath = 'src/service.ts';
        const hash = 'h123_45';

        const entry: ReviewContextEntry = {
            filePath,
            contentHash: hash,
            role: 'business_module',
            density: {
                physicalLines: 10,
                effectiveCodeLines: 8,
                effectiveDensity: 0.8,
                commentRatio: 0.1,
                blankRatio: 0.1,
                dataConfigRatio: 0,
                classificationCounts: {
                    EFFECTIVE_CODE: 8,
                    COMMENT_LINE: 1,
                    BLANK_LINE: 1,
                    FORMATTED_WRAP: 0,
                    AUTO_GENERATED: 0,
                    DATA_DECLARATION: 0,
                    CONFIG_DECLARATION: 0,
                    TEMPLATE_DSL: 0,
                    FRAMEWORK_SCAFFOLD: 0,
                },
                isLowDensityDocumented: false,
            },
            localFindings: [],
            durationMs: 2,
            cachedAt: FIXED_CACHED_AT_MS,
        };

        cache.set(entry);

        const hit = cache.get(filePath, hash);
        expect(hit).toBeDefined();
        expect(hit?.filePath).toBe(filePath);

        const miss = cache.get(filePath, 'h999_altered');
        expect(miss).toBeUndefined();

        const metrics = cache.getMetrics();
        expect(metrics.hits).toBe(1);
        expect(metrics.misses).toBe(1);
        expect(metrics.hitRatio).toBe(0.5);
    });

    it('dispatches cascade events and stops delivery after unsubscribe in ReviewEventBus', () => {
        const bus = new ReviewEventBus();
        const capturedEvents: ReviewCascadeEvent[] = [];

        const unsubscribe = bus.subscribe('LOGIC_AND_COMPLEXITY', (evt) => {
            capturedEvents.push(evt);
        });

        bus.dispatch({
            eventId: 'evt-1',
            kind: 'DOC_CODE_CONTRACT_MISMATCH',
            sourceDomain: 'DOCUMENTATION',
            targetDomain: 'LOGIC_AND_COMPLEXITY',
            affectedFiles: ['src/core/cache.ts'],
            reason: 'Comment claims pure utility but function has side effects',
        });

        expect(capturedEvents).toHaveLength(1);
        expect(capturedEvents[0].eventId).toBe('evt-1');
        expect(capturedEvents[0].kind).toBe('DOC_CODE_CONTRACT_MISMATCH');

        unsubscribe();
        bus.dispatch({
            eventId: 'evt-2',
            kind: 'DOC_CODE_CONTRACT_MISMATCH',
            sourceDomain: 'DOCUMENTATION',
            targetDomain: 'LOGIC_AND_COMPLEXITY',
            affectedFiles: ['src/core/other.ts'],
            reason: 'Another event',
        });

        expect(capturedEvents).toHaveLength(1);
        bus.drain();
    });

    it('completes seven-stage SparseOrchestrator pipeline with secondary cascade finding', async () => {
        const orchestrator = new SparseOrchestrator();
        const fileContents = new Map<string, string>();

        const files = [
            'src/core/cache.ts',
            'src/core/store.ts',
            'src/utils/string-helper.ts',
            'src/config/limits.ts',
        ];

        fileContents.set(
            'src/core/cache.ts',
            '/** Module: Pure Utility */\nexport function setVal() { global.flag = true; }',
        );
        fileContents.set('src/core/store.ts', 'export function query() { return 42; }');
        fileContents.set(
            'src/utils/string-helper.ts',
            'export function trim(s: string) { return s.trim(); }',
        );
        fileContents.set('src/config/limits.ts', 'export const MAX_RETRY = 5;');

        const result = await orchestrator.orchestrate(files, fileContents, {
            enableSecondaryCheck: true,
        });

        expect(result.totalFiles).toBe(files.length);
        expect(result.partitionCount).toBeGreaterThanOrEqual(2);
        expect(result.stageTimingsMs.structureAnalysis).toBeGreaterThanOrEqual(0);
        expect(result.stageTimingsMs.partitioning).toBeGreaterThanOrEqual(0);
        expect(result.stageTimingsMs.localAnalysis).toBeGreaterThanOrEqual(0);
        expect(result.stageTimingsMs.secondaryCheck).toBeGreaterThanOrEqual(0);
        expect(result.stageTimingsMs.globalInvariant).toBeGreaterThanOrEqual(0);
        expect(result.stageTimingsMs.scoring).toBeGreaterThanOrEqual(0);
        expect(result.sparseActivationSavingsRatio).toBeGreaterThan(0);
        expect(result.cascadeEventCount).toBeGreaterThanOrEqual(1);

        const cascadeFinding = result.findings.find(
            (finding) => finding.analyzer === 'cascade-recheck',
        );
        expect(cascadeFinding).toBeDefined();
        expect(cascadeFinding?.location.file).toBe('src/core/cache.ts');
    });
});
