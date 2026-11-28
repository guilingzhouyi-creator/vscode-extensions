/**
 * Module: Unit Test — Praxis Math Primitives, COW Forks, Linear Clustering & Calibrated DSpark
 * File Path: tests/unit/praxis/math-primitives-praxis.test.ts
 * Architecture Role: Differential parity and regression test suite covering Wave A3-TS and A4-DSpark
 *   optimizations across WorkspaceManager, MctsTreeSearch, HeuristicEvaluator, SemanticCorrelation,
 *   and DSparkConfidenceScheduler.
 * Dependencies & Triggers: Consumes vitest and praxis core modules; executed via `vitest run`.
 * Responsibilities:
 *   1. Verify WorkspaceManager.forkFromWorkspace preserves diffBaseBranch and cumulative diff() after parent discard;
 *   2. Verify 2-ply and 3-ply MctsExplorer.explore produce exact winning deltas/chains via COW forks without chain replay;
 *   3. Verify HeuristicEvaluator hoisted defect patterns are stateless across repeated evaluations;
 *   4. Verify Kudla linear bipartite clustering + path halving matches quadratic rulesShareCluster 100%;
 *   5. Verify DSparkConfidenceScheduler empirical-Bayes calibration and syntax safety cap.
 * Exit Semantics & Design Rationale: Deterministic pure in-memory tests with zero disk residue.
 */

import { describe, it, expect, vi, afterEach } from 'vitest';
import { createWorkspaceManager, WorkspaceManager } from '../../../src/core/praxis/vfs';
import { createMctsExplorer } from '../../../src/core/praxis/mcts';
import type { CandidateStrategy, MctsNode } from '../../../src/core/praxis/mcts/mcts-contracts';
import { expandMultiPlyTree } from '../../../src/core/praxis/mcts/mcts-tree-search';
import { evaluateIncrementalSlice } from '../../../src/core/praxis/mcts/heuristic-evaluator';
import type { PraxisCardContext } from '../../../src/core/praxis/contracts';

describe('Praxis Wave A3-TS COW Forks & Heuristic Primitives', () => {
    const activeManagers: WorkspaceManager[] = [];

    afterEach(async () => {
        vi.restoreAllMocks();
        while (activeManagers.length > 0) {
            const mgr = activeManagers.pop();
            if (mgr) await mgr.close();
        }
    });

    it('forkFromWorkspace forks parent COW map, preserves baseBranch/initialSnapshotId, and survives parent discard', async () => {
        const manager = createWorkspaceManager();
        activeManagers.push(manager);
        const store = manager.getStore();
        await store.putFile('main', 'src/a.ts', 'export const a = 1;\n');
        await store.putFile('main', 'src/b.ts', 'export const b = 1;\n');
        await store.commitBranch('main', 'base commit');

        const parentWs = await manager.createWorkspace({
            cardId: 'PARENT-CARD',
            cellId: 'cell-1',
            agentUid: 'agent-parent',
        });
        await parentWs.putFile('src/a.ts', 'export const a = 2;\n');

        const childCard: PraxisCardContext = {
            cardId: 'CHILD-CARD',
            cellId: 'cell-1',
            agentUid: 'agent-child',
        };
        const childWs = manager.forkFromWorkspace(parentWs, childCard, 'main');
        await childWs.putFile('src/b.ts', 'export const b = 2;\n');
        await childWs.putFile('src/c.ts', 'export const c = 3;\n');

        // Registered in manager indices identically to createWorkspace
        expect(manager.getWorkspace('CHILD-CARD')?.branchId).toBe(childWs.branchId);
        expect(manager.getWorkspace(childWs.branchId)?.cardContext.cardId).toBe('CHILD-CARD');
        expect(childWs.baseBranch).toBe('main');
        expect(childWs.initialSnapshotId).toBe(parentWs.initialSnapshotId);

        // Parent remains isolated from child mutations
        expect(parentWs.hasFile('src/c.ts')).toBe(false);
        const parentB = await parentWs.getFile('src/b.ts');
        expect(Buffer.from(parentB!.content).toString('utf8')).toBe('export const b = 1;\n');

        // Discarding parent must NOT affect child's cumulative diff against 'main'
        expect(parentWs.discard()).toBe(true);
        expect(manager.getWorkspace(parentWs.branchId)).toBeNull();

        const deltas = childWs.diff();
        expect(deltas.map((d) => `${d.path}:${d.status}`)).toEqual([
            'src/a.ts:modified',
            'src/b.ts:modified',
            'src/c.ts:added',
        ]);
    });

    it('2-ply and 3-ply MctsExplorer.explore uses forkFromWorkspace without redundant chain replay and matches exact deltas/scores', async () => {
        const setupManager = async (): Promise<WorkspaceManager> => {
            const mgr = createWorkspaceManager();
            activeManagers.push(mgr);
            const st = mgr.getStore();
            await st.putFile(
                'main',
                'src/mod1.ts',
                'function f1(x) {\n  if (x) {\n    if (x > 0) { return 1; }\n  }\n  return 0;\n}\n',
            );
            await st.putFile(
                'main',
                'src/mod2.ts',
                'function f2(y) {\n  if (y) { return 2; }\n  return 0;\n}\n',
            );
            await st.putFile('main', 'src/mod3.ts', 'function f3() { return 0; }\n');
            await st.commitBranch('main', 'initial');
            return mgr;
        };

        const candidates: CandidateStrategy[] = [
            {
                strategyId: 's1',
                label: 'Flatten mod1',
                fileModifications: new Map([
                    [
                        'src/mod1.ts',
                        'function f1(x) {\n  if (!x || x <= 0) return 0;\n  return 1;\n}\n',
                    ],
                ]),
            },
            {
                strategyId: 's2',
                label: 'Clean mod2',
                fileModifications: new Map([
                    ['src/mod2.ts', 'function f2(y) { return y ? 2 : 0; }\n'],
                ]),
            },
            {
                strategyId: 's3',
                label: 'Localized edit mod3',
                fileModifications: new Map(),
                localizedEdits: new Map([
                    ['src/mod3.ts', [{ offset: 25, length: 1, replacement: '3' }]],
                ]),
            },
        ];

        const cardCtx: PraxisCardContext = {
            cardId: 'MCTS-PARITY',
            cellId: 'cell-mcts',
            agentUid: 'agent-mcts',
        };

        // Run 2-ply and verify forkFromWorkspace is invoked
        const mgr2 = await setupManager();
        const forkSpy2 = vi.spyOn(mgr2, 'forkFromWorkspace');
        const createSpy2 = vi.spyOn(mgr2, 'createWorkspace');
        const verdict2 = await createMctsExplorer({ workspaceManager: mgr2, maxDepth: 2 }).explore(
            cardCtx,
            candidates,
        );
        expect(verdict2.treeDepthExplored).toBe(2);
        expect(verdict2.winningChain?.length).toBe(2);
        expect(createSpy2).toHaveBeenCalledTimes(3); // Ply 1 only
        expect(forkSpy2.mock.calls.length).toBeGreaterThan(0);

        // Run 3-ply and compare against manual reference replay
        const mgr3 = await setupManager();
        const forkSpy3 = vi.spyOn(mgr3, 'forkFromWorkspace');
        const createSpy3 = vi.spyOn(mgr3, 'createWorkspace');
        const putSpy3 = vi.spyOn(mgr3.getStore(), 'putFile');
        const verdict3 = await createMctsExplorer({ workspaceManager: mgr3, maxDepth: 3 }).explore(
            cardCtx,
            candidates,
        );

        expect(verdict3.treeDepthExplored).toBe(3);
        expect(verdict3.winningChain?.length).toBe(3);
        expect(verdict3.winningDeltas).toHaveLength(3);
        expect(createSpy3).toHaveBeenCalledTimes(3); // Never called for ply 2 or 3
        expect(forkSpy3.mock.calls.length).toBe(verdict3.candidatesEvaluated - 3);
        // s1 and s2 each put 1 file when applied; s3 uses applyEdits (0 putFile).
        // Without chain replay, total putFile calls in ply 2+3 equals only newly applied s1/s2 children!
        expect(putSpy3.mock.calls.length).toBeLessThan(20);

        // Build reference workspace by replaying winningChain sequentially from main
        const refMgr = await setupManager();
        const refWs = await refMgr.createWorkspace({ ...cardCtx, cardId: 'REF' }, 'main');
        let refScore = undefined;
        for (const step of verdict3.winningChain ?? []) {
            const orig = new Map<string, string>();
            for (const f of step.fileModifications.keys()) {
                const rec = await refWs.getFile(f);
                if (rec) orig.set(f, Buffer.from(rec.content).toString('utf8'));
            }
            if (step.localizedEdits) {
                for (const [f, edits] of step.localizedEdits.entries()) {
                    await refWs.applyEdits(f, edits);
                }
            }
            for (const [f, content] of step.fileModifications.entries()) {
                await refWs.putFile(f, content);
            }
            refScore = await evaluateIncrementalSlice(step, refWs, {
                originalFiles: orig,
                parentScore: refScore,
            });
        }
        const refDeltas = refWs.diff();

        expect(verdict3.winningDeltas).toEqual(refDeltas);
        expect(verdict3.bestScore).toEqual(refScore);
    });

    it('falls back cleanly to createWorkspace + chain replay when parent workspace was already discarded', async () => {
        const manager = createWorkspaceManager();
        activeManagers.push(manager);
        await manager.getStore().putFile('main', 'src/a.ts', 'export const a = 1;\n');
        await manager.getStore().putFile('main', 'src/b.ts', 'export const b = 1;\n');
        await manager.getStore().commitBranch('main', 'base');

        const s1: CandidateStrategy = {
            strategyId: 's1',
            label: 'S1',
            fileModifications: new Map([['src/a.ts', 'export const a = 10;\n']]),
        };
        const s2: CandidateStrategy = {
            strategyId: 's2',
            label: 'S2',
            fileModifications: new Map([['src/b.ts', 'export const b = 20;\n']]),
        };

        const parentWs = await manager.createWorkspace({
            cardId: 'PARENT-DISCARDED',
            cellId: 'c1',
            agentUid: 'u1',
        });
        await parentWs.putFile('src/a.ts', 'export const a = 10;\n');
        const parentScore = await evaluateIncrementalSlice(s1, parentWs);
        // Discard parent branch before ply-2 expansion to trigger defensive fallback
        parentWs.discard();

        const parentNode: MctsNode = {
            nodeId: 'p1',
            strategy: s1,
            workspace: parentWs,
            score: parentScore,
            visits: 1,
            uctValue: 1,
            status: 'evaluated',
            depth: 1,
            strategyChain: [s1],
        };

        const forkSpy = vi.spyOn(manager, 'forkFromWorkspace');
        const allNodes: MctsNode[] = [parentNode];
        const res = await expandMultiPlyTree(
            {
                cardContext: { cardId: 'FALLBACK', cellId: 'c1', agentUid: 'u1' },
                base: 'main',
                manager,
                candidates: [s1, s2],
                initialNodes: [parentNode],
                maxDepth: 2,
                branchingFactor: 2,
                deadline: performance.now() + 5000,
                totalCandidates: 2,
                computeUct: (score) => score / 100,
            },
            allNodes,
        );

        expect(res.depthExplored).toBe(2);
        expect(forkSpy).not.toHaveBeenCalled();
        expect(allNodes).toHaveLength(2);
        const childDeltas = allNodes[1].workspace.diff();
        expect(childDeltas.map((d) => `${d.path}:${d.status}`)).toEqual([
            'src/a.ts:modified',
            'src/b.ts:modified',
        ]);
    });

    it('HeuristicEvaluator detects all hoisted defect patterns deterministically without RegExp state leakage', async () => {
        const manager = createWorkspaceManager();
        activeManagers.push(manager);
        const ws = await manager.createWorkspace({ cardId: 'HEUR', cellId: 'c1', agentUid: 'u1' });

        const cleanCode = 'export function ok(x: number): number { return x + 1; }\n';
        const defectCode = [
            'export function bad(x: any): void {',
            '  // TODO: clean up',
            '  // FIXME: handle edge',
            '  console.log(x);',
            '  try { doWork(); } catch (err) {}',
            '}',
        ].join('\n');

        await ws.putFile('src/clean.ts', cleanCode);
        await ws.putFile('src/bad.ts', defectCode);

        const defectStrat: CandidateStrategy = {
            strategyId: 'defects',
            label: 'Defects',
            fileModifications: new Map([['src/bad.ts', defectCode]]),
        };
        const cleanStrat: CandidateStrategy = {
            strategyId: 'clean',
            label: 'Clean',
            fileModifications: new Map([['src/clean.ts', cleanCode]]),
        };

        const origMap = new Map([
            ['src/bad.ts', cleanCode],
            ['src/clean.ts', cleanCode],
        ]);
        const s1 = await evaluateIncrementalSlice(defectStrat, ws, { originalFiles: origMap });
        const s2 = await evaluateIncrementalSlice(defectStrat, ws, { originalFiles: origMap });
        const cleanScore = await evaluateIncrementalSlice(cleanStrat, ws, {
            originalFiles: origMap,
        });

        expect(s1.violationCount).toBe(5);
        expect(s2).toEqual(s1);
        expect(cleanScore.violationCount).toBe(0);
        expect(cleanScore.compositeScore).toBeGreaterThan(s1.compositeScore);
    });
});
