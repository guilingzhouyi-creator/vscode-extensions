/**
 * Module: Unit Tests — DeepSeekMoE Adaptive Bias & DeepEP Grouped Dispatch
 * File Path: tests/unit/core/grouped-moe-dispatch.test.ts
 * Architecture Role: Validates adaptive expert bias routing, snapshot roundtrip persistence,
 *   Top-K bitmask gating, grouped DeepEP dispatch batching, finding combiner reduction, and
 *   `SparseMoEGateRouter` integration via `dist/api`.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` exports
 *   (`AdaptiveExpertBiasRouter`, `selectTopKBitmask`, `GroupedExpertDispatcher`,
 *   `ExpertFindingCombiner`, `defaultSparseMoEGateRouter`, `analyzerNameToBit`).
 * Responsibilities:
 *   1. Assert `AdaptiveExpertBiasRouter` load balancing and yield feedback scoring;
 *   2. Assert `BiasStateSnapshot` export/import roundtrip fidelity;
 *   3. Assert `selectTopKBitmask` dynamic bias integration under overload;
 *   4. Assert `GroupedExpertDispatcher` contiguous batching and execution;
 *   5. Assert `ExpertFindingCombiner` deduplication and `SparseMoEGateRouter` integration.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory assertions against built runtime.
 */

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { RawExpertFinding } from '../../../src/core/experts/expert-combiner';
import type { DispatchableReviewItem } from '../../../src/core/experts/grouped-dispatcher';
import type { ASTSliceNode } from '../../../src/core/router/sliceTypes';

const requireFromHere = createRequire(import.meta.url);
const {
    AdaptiveExpertBiasRouter,
    selectTopKBitmask,
    GroupedExpertDispatcher,
    ExpertFindingCombiner,
    defaultSparseMoEGateRouter,
    analyzerNameToBit,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

describe('DeepSeekMoE Adaptive Bias & DeepEP Grouped Dispatch', () => {
    it('calibrates dynamic bias and restores BiasStateSnapshot across router instances', () => {
        const router = new AdaptiveExpertBiasRouter();
        router.reset();

        const [bitComplexity, bitComments, bitNaming] = (
            ['complexity', 'comments', 'naming'] as const
        ).map((name) => analyzerNameToBit(name));

        expect(bitComplexity).toBeGreaterThan(0);
        expect(bitComments).toBeGreaterThan(0);
        expect(bitNaming).toBeGreaterThan(0);

        const initialRanked = router.scoreAndRankCandidateBits(
            bitComplexity | bitComments | bitNaming,
        );
        expect(initialRanked).toHaveLength(3);

        router.calibrateBiases([
            {
                bit: bitComplexity,
                currentQueueDepth: 10,
                rollingAvgLatencyUs: 1500,
                totalDispatches: 20,
                actionableFindingsYield: 0,
            },
            {
                bit: bitComments,
                currentQueueDepth: 1,
                rollingAvgLatencyUs: 200,
                totalDispatches: 20,
                actionableFindingsYield: 15,
            },
        ]);

        const complexityBias = router.getBiasForBit(bitComplexity);
        const commentsBias = router.getBiasForBit(bitComments);
        const commentsYieldReward = router.getYieldRewardForBit(bitComments);

        expect(complexityBias).toBeLessThan(0);
        expect(commentsBias).toBeGreaterThan(0);
        expect(commentsYieldReward).toBeGreaterThan(0);

        const snapshot = router.exportSnapshot();
        expect(snapshot.version).toBe(1);
        expect(snapshot.dynamicBiases).toHaveLength(32);

        const freshRouter = new AdaptiveExpertBiasRouter();
        freshRouter.importSnapshot(snapshot);
        expect(freshRouter.getBiasForBit(bitComplexity)).toBe(complexityBias);
        expect(freshRouter.getYieldRewardForBit(bitComments)).toBe(commentsYieldReward);

        router.calibrateBiases([
            {
                bit: bitNaming,
                currentQueueDepth: 100,
                rollingAvgLatencyUs: 5000,
                totalDispatches: 50,
                actionableFindingsYield: 0,
            },
        ]);

        const candidateMask = bitComplexity | bitComments | bitNaming;
        const { activeMask, overflowMask } = selectTopKBitmask(candidateMask, 2, router);
        expect((activeMask & bitComments) !== 0).toBe(true);
        expect((activeMask & bitNaming) === 0).toBe(true);
        expect(overflowMask & bitNaming).toBe(bitNaming);
    });

    it('batches dispatches, deduplicates gathered findings, and integrates SparseMoEGateRouter', async () => {
        const [bitComplexity, bitComments, bitNaming] = (
            ['complexity', 'comments', 'naming'] as const
        ).map((name) => analyzerNameToBit(name));

        const dispatcher = new GroupedExpertDispatcher();
        const sampleItems: DispatchableReviewItem[] = [
            {
                id: 'slice-1',
                filePath: 'src/core/parser.ts',
                activeMask: bitComplexity | bitComments,
            },
            {
                id: 'slice-2',
                filePath: 'src/core/tokenizer.ts',
                activeMask: bitComments | bitNaming,
            },
            {
                id: 'slice-3',
                filePath: 'src/utils/math.ts',
                activeMask: bitComplexity,
            },
        ];

        const plan = dispatcher.buildDispatchPlan(sampleItems);
        expect(plan.totalItems).toBe(3);
        expect(plan.batches).toHaveLength(3);

        const complexityBatch = plan.batches.find((batch) => batch.expertBit === bitComplexity);
        expect(complexityBatch?.items).toHaveLength(2);
        const commentsBatch = plan.batches.find((batch) => batch.expertBit === bitComments);
        expect(commentsBatch?.items).toHaveLength(2);
        const namingBatch = plan.batches.find((batch) => batch.expertBit === bitNaming);
        expect(namingBatch?.items).toHaveLength(1);

        const executedResults = await dispatcher.executeBatches(plan, (expertId, items) =>
            items.map((item) => ({
                itemId: item.id,
                filePath: item.filePath,
                analyzer: expertId,
                rule: `test-${expertId}-rule`,
                severity: 'warning',
                message: `Mock issue from ${expertId}`,
                line: 10,
                column: 1,
            })),
        );
        expect(executedResults.size).toBe(3);

        const combiner = new ExpertFindingCombiner();
        const rawFindings: RawExpertFinding[] = [
            {
                itemId: 'slice-1',
                filePath: 'src/core/parser.ts',
                analyzer: 'complexity',
                rule: 'high-complexity',
                severity: 'warning',
                message: 'High cyclomatic complexity',
                line: 42,
                column: 5,
            },
            {
                itemId: 'slice-1',
                filePath: 'src/core/parser.ts',
                analyzer: 'complexity',
                rule: 'high-complexity',
                severity: 'warning',
                message: 'Duplicate emission of high complexity',
                line: 42,
                column: 5,
            },
            {
                itemId: 'slice-1',
                filePath: 'src/core/parser.ts',
                analyzer: 'comments',
                rule: 'missing-jsdoc',
                severity: 'info',
                message: 'Missing function JSDoc',
                line: 10,
                column: 1,
            },
            {
                itemId: 'slice-2',
                filePath: 'src/core/tokenizer.ts',
                analyzer: 'naming',
                rule: 'NAM-DEC-001',
                severity: 'warning',
                message: 'Non-standard identifier casing',
                line: 15,
                column: 8,
            },
        ];

        const reports = combiner.combineFindings(rawFindings, plan, sampleItems);
        expect(reports.size).toBe(3);

        const report1 = reports.get('slice-1');
        expect(report1).toBeDefined();
        expect(report1?.issues).toHaveLength(2);
        expect(report1?.issues[0].rule).toBe('missing-jsdoc');
        expect(report1?.issues[1].rule).toBe('high-complexity');

        const report3 = reports.get('slice-3');
        expect(report3).toBeDefined();
        expect(report3?.issues).toHaveLength(0);

        const mockSliceNodes: ASTSliceNode[] = [
            {
                sliceId: 'sl-1',
                filePath: 'test.ts',
                startLine: 1,
                endLine: 20,
                nodeKind: 'FunctionDeclaration',
                symbolName: 'parse',
                isExported: true,
                featureVector: {
                    hasSignatureMutation: false,
                    hasControlFlowMutation: true,
                    hasLiteralMutation: false,
                    hasAsyncMutation: false,
                    hasIoMutation: false,
                    hasTypeMutation: false,
                    isDocOnly: false,
                },
                primaryKind: 'control-flow',
            },
        ];
        const gateGroupedPlan = defaultSparseMoEGateRouter.buildGroupedDispatchPlan(mockSliceNodes);
        expect(gateGroupedPlan.totalItems).toBe(1);
        expect(gateGroupedPlan.batches.length).toBeGreaterThan(0);
    });
});
