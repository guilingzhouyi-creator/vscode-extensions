/**
 * Module: Verification Helper — Native & TypeScript Operator Benchmark Suites
 * File Path: scripts/lib/bench-operators-suites.ts
 * Architecture Role: Executes the 7 native Rust N-API operator benchmarks and 7 TypeScript
 *   mathematical operator benchmarks using pre-synthesized in-memory fixtures.
 * Dependencies & Triggers: Consumed by `scripts/bench-operators.ts`; loads compiled `dist/`.
 * Responsibilities: Keep native and TypeScript suite definitions isolated from CLI plumbing.
 * Exit Semantics & Design Rationale: Pure in-memory execution with zero disk I/O in timed loops.
 */

import { createRequire } from 'node:module';
import * as path from 'node:path';
import type * as GraphModule from '../../dist/core/algorithms/graph';
import type * as DispatcherModule from '../../dist/core/experts/grouped-dispatcher';
import type * as NativeModule from '../../dist/core/native';
import type * as DSparkModule from '../../dist/core/praxis/mcts/dspark-confidence-scheduler';
import type * as MctsExplorerModule from '../../dist/core/praxis/mcts/mcts-explorer';
import type * as CorrelationModule from '../../dist/core/praxis/presentation/semantic-correlation';
import type * as VfsModule from '../../dist/core/praxis/vfs/workspace-manager';
import type * as AdaptiveRouterModule from '../../dist/core/router/adaptive-bias-router';
import type * as PrefixTriageModule from '../../dist/core/router/prefix-triage-index';
import {
    buildCloneFixtureBundle,
    buildDataflowCfg200,
    buildDependencyEdges500,
    buildHistogramDiffPair1k,
    buildPatternNeedles16,
    buildPreflightAscii64k,
    buildPreflightUnicode64k,
} from './bench-operators-fixtures';
import {
    measureAsyncOperator,
    measureSyncOperator,
    type OperatorBenchMetric,
} from './bench-operators-runner';
import {
    buildAdaptiveTelemetry32,
    buildDiagnosticCards300,
    buildDispatchItems500,
    buildDSparkRolloutFixture,
    buildMctsTournamentFixture,
    buildTriageLines2000,
    buildWarshallMatrix128,
} from './bench-operators-ts-fixtures';

const loadDistModule = createRequire(__filename);

/**
 * Benchmarks all 7 native Rust N-API operators.
 *
 * @param root - Package root directory containing `dist/`.
 * @returns Array of 7 measured native operator metrics.
 */
export function runNativeOperatorBenchmarks(root: string): OperatorBenchMetric[] {
    const { nativeCore } = loadDistModule(
        path.join(root, 'dist', 'core', 'native'),
    ) as typeof NativeModule;

    const ascii64k = buildPreflightAscii64k();
    const unicode64k = buildPreflightUnicode64k();
    const needles16 = buildPatternNeedles16();
    const diffPair = buildHistogramDiffPair1k();
    const depEdges = buildDependencyEdges500();
    const cfg = buildDataflowCfg200();
    const cloneFx = buildCloneFixtureBundle();
    const precomputedSigs = cloneFx.minhashFiles.map((file) => nativeCore.computeMinHash(file, 64));

    return [
        measureSyncOperator({
            name: 'native:preflight-avx2-ascii-64k',
            iterations: 250,
            op: () => {
                const res = nativeCore.scanBuiltinPreflight(ascii64k);
                return res.lines ^ res.triggerBits;
            },
        }),
        measureSyncOperator({
            name: 'native:preflight-unicode-64k',
            iterations: 40,
            op: () => {
                const res = nativeCore.scanBuiltinPreflight(unicode64k);
                return res.lines ^ res.triggerBits;
            },
        }),
        measureSyncOperator({
            name: 'native:pattern-teddy16-multi',
            iterations: 60,
            op: () => {
                const hits = nativeCore.fastPatternMatch(ascii64k, needles16);
                const has = nativeCore.hasAnyPattern(ascii64k, needles16) ? 1 : 0;
                return hits.length ^ has;
            },
        }),
        measureSyncOperator({
            name: 'native:histogram-diff-affix-1k',
            iterations: 120,
            op: () => nativeCore.computeHistogramDiff(diffPair.oldText, diffPair.newText).length,
        }),
        measureSyncOperator({
            name: 'native:graph-csr-tarjan-500',
            iterations: 40,
            op: () => {
                const analysis = nativeCore.analyzeDependencyGraph(depEdges);
                return analysis.cycles.length ^ analysis.topologicalOrder.length;
            },
        }),
        measureSyncOperator({
            name: 'native:dataflow-rpo-worklist',
            iterations: 40,
            op: () => nativeCore.solveDataflow(cfg).iterations,
        }),
        measureSyncOperator({
            name: 'native:clone-minhash-lsh-120',
            iterations: 25,
            op: () => {
                const blocks = nativeCore.detectCloneBlocks(cloneFx.rollingText, 6);
                const sig = nativeCore.computeMinHash(cloneFx.minhashFiles[0], 64);
                const pairs = nativeCore.findClonePairs(precomputedSigs, 0.5);
                const coupled = nativeCore.computeTemporalCoupling(cloneFx.changesets, 2, 0.2);
                return blocks.length ^ sig.length ^ pairs.length ^ coupled.length;
            },
        }),
    ];
}

/**
 * Benchmarks all 7 TypeScript mathematical operators (6 sync with alloc telemetry + 1 async MCTS).
 *
 * @param root - Package root directory containing `dist/`.
 * @returns Promise resolving to 7 measured TypeScript operator metrics.
 */
export async function runTsOperatorBenchmarks(root: string): Promise<OperatorBenchMetric[]> {
    const graphMod = loadDistModule(
        path.join(root, 'dist', 'core', 'algorithms', 'graph'),
    ) as typeof GraphModule;
    const dispatcherMod = loadDistModule(
        path.join(root, 'dist', 'core', 'experts', 'grouped-dispatcher'),
    ) as typeof DispatcherModule;
    const triageMod = loadDistModule(
        path.join(root, 'dist', 'core', 'router', 'prefix-triage-index'),
    ) as typeof PrefixTriageModule;
    const adaptiveMod = loadDistModule(
        path.join(root, 'dist', 'core', 'router', 'adaptive-bias-router'),
    ) as typeof AdaptiveRouterModule;
    const mctsMod = loadDistModule(
        path.join(root, 'dist', 'core', 'praxis', 'mcts', 'mcts-explorer'),
    ) as typeof MctsExplorerModule;
    const vfsMod = loadDistModule(
        path.join(root, 'dist', 'core', 'praxis', 'vfs', 'workspace-manager'),
    ) as typeof VfsModule;
    const corrMod = loadDistModule(
        path.join(root, 'dist', 'core', 'praxis', 'presentation', 'semantic-correlation'),
    ) as typeof CorrelationModule;
    const dsparkMod = loadDistModule(
        path.join(root, 'dist', 'core', 'praxis', 'mcts', 'dspark-confidence-scheduler'),
    ) as typeof DSparkModule;

    const { size: warshallSize, baseMatrix } = buildWarshallMatrix128();
    const warshallWork = new Uint8Array(baseMatrix.length);
    const dispatchItems = buildDispatchItems500();
    const dispatcher = new dispatcherMod.GroupedExpertDispatcher();
    const triageLines = buildTriageLines2000();
    const adaptiveTelemetry = buildAdaptiveTelemetry32();
    const adaptiveRouter = new adaptiveMod.AdaptiveExpertBiasRouter();
    const diagCards = buildDiagnosticCards300();
    const dsparkFx = buildDSparkRolloutFixture();
    const dspark = new dsparkMod.DSparkConfidenceScheduler({ calibrationStats: dsparkFx.stats });
    const mctsFx = buildMctsTournamentFixture();

    const syncMetrics: OperatorBenchMetric[] = [
        measureSyncOperator({
            name: 'ts:warshall-bitmatrix-128',
            iterations: 120,
            trackAlloc: true,
            op: () => {
                warshallWork.set(baseMatrix);
                graphMod.computeWarshallTransitiveClosure(warshallWork, warshallSize);
                return warshallWork[0] + warshallWork[warshallWork.length - 1];
            },
        }),
        measureSyncOperator({
            name: 'ts:grouped-dispatcher-clz32',
            iterations: 600,
            trackAlloc: true,
            op: () => {
                const plan = dispatcher.buildDispatchPlan(dispatchItems);
                return plan.batches.length ^ plan.activeExpertMask;
            },
        }),
        measureSyncOperator({
            name: 'ts:prefix-triage-zero-trim',
            iterations: 15000,
            trackAlloc: true,
            op: () => {
                const vec = triageMod.fastInspectSliceDelta(triageLines, false);
                return (vec.hasControlFlowMutation ? 1 : 0) + (vec.hasTypeMutation ? 2 : 0);
            },
        }),
        measureSyncOperator({
            name: 'ts:adaptive-bias-jeffreys',
            iterations: 12000,
            trackAlloc: true,
            op: () => {
                adaptiveRouter.calibrateBiases(adaptiveTelemetry);
                const ranked = adaptiveRouter.scoreAndRankCandidateBits(0x8055_0f0f);
                return ranked.length ^ (ranked[0]?.bit ?? 0);
            },
        }),
        measureSyncOperator({
            name: 'ts:semantic-correlation-linear',
            iterations: 160,
            trackAlloc: true,
            op: () => corrMod.aggregateSemanticOverlappingCards(diagCards).length,
        }),
        measureSyncOperator({
            name: 'ts:dspark-jeffreys-rollout',
            iterations: 300,
            trackAlloc: true,
            op: () => {
                const rollout = dspark.evaluateSafePrefixRollout(dsparkFx.steps);
                return rollout.acceptedCount ^ rollout.prunedCount;
            },
        }),
    ];

    const mctsMetric = await measureAsyncOperator('ts:mcts-3ply-cow-fork', 10, async () => {
        const manager = new vfsMod.WorkspaceManager();
        const explorer = new mctsMod.MctsExplorer({
            workspaceManager: manager,
            maxDepth: 3,
            branchingFactor: 2,
        });
        const verdict = await explorer.explore(mctsFx.card, mctsFx.candidates);
        return verdict.candidatesEvaluated ^ verdict.winningDeltas.length;
    });

    return [...syncMetrics, mctsMetric];
}
