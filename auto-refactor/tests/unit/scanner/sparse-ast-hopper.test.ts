/**
 * Module: Unit Tests — Sparse AST Hopper & Bounded Window Pruning
 * File Path: tests/unit/scanner/sparse-ast-hopper.test.ts
 * Architecture Role: Verifies sparse AST window classification, prune-eligibility and dispatch
 *     predicates, bounded vs. unbounded traversal equivalence, `FileMetricCollector` pruning
 *     exemption, and `SwaBoundedReplayManager` finalize rule survival.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `sparse-ast-hopper`, `traverse`, `swa-bounded-replay`, and `multilang`.
 * Responsibilities:
 *     1. Assert node placement classification, prune eligibility, dispatch, and ratio telemetry;
 *     2. Assert bounded `runStreaming` reproduces in-window dispatches and prunes out-of-window;
 *     3. Assert `FileMetricCollector` parity under pruning and file-level finalize rule survival.
 * Exit Semantics & Design Rationale: Pure synthetic NormalizedNode traversal tests; zero I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    NodeKind,
    type LanguageAdapter,
    type NormalizedNode,
} from '../../../src/core/ast/multilang';
import {
    classifyNodeForWindow,
    createSparseHopperStats,
    hopperPruneRatio,
    isSubtreePrunable,
    shouldDispatchNode,
    totalHopperNodes,
} from '../../../src/core/ast/sparse-ast-hopper';
import {
    REASON_BOUNDED_LOCAL,
    SwaBoundedReplayManager,
} from '../../../src/core/ast/swa-bounded-replay';
import {
    FileMetricCollector,
    runStreaming,
    type StreamingEntry,
} from '../../../src/core/ast/traverse';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

/** Build one normalized node with explicit 1-based line bounds. */
function makeSpanNode(
    startLine: number,
    endLine: number,
    kind = NodeKind.Function,
): NormalizedNode {
    return {
        kind,
        start: { line: startLine, column: 1 },
        end: { line: endLine, column: 1 },
    };
}

/** Build a synthetic four-function NormalizedNode tree across disjoint line bands. */
function buildFixtureTree(): NormalizedNode {
    const makeFn = (name: string, startLine: number, endLine: number): NormalizedNode => ({
        kind: NodeKind.Function,
        name,
        start: { line: startLine, column: 1 },
        end: { line: endLine, column: 1 },
        children: [
            {
                kind: NodeKind.Constant,
                name: `${name}Value`,
                start: { line: startLine + 1, column: 5 },
                end: { line: startLine + 1, column: 25 },
                children: [],
            },
        ],
    });
    return {
        kind: NodeKind.SourceFile,
        start: { line: 1, column: 1 },
        end: { line: 20, column: 1 },
        children: [
            makeFn('firstStep', 1, 4),
            makeFn('secondStep', 6, 9),
            makeFn('thirdStep', 11, 14),
            makeFn('fourthStep', 16, 19),
        ],
    };
}

const FIXTURE_ADAPTER: LanguageAdapter = {
    id: 'fixture',
    extensions: ['.fixture'],
    parse: () => ({ root: buildFixtureTree() }),
    root: (ast) => ast.root as NormalizedNode,
    children: (nodeView) => nodeView.children ?? [],
};

/** Build a minimal AnalyzerContext for in-memory `runStreaming` tests. */
function makeContext(content = ''): AnalyzerContext {
    return {
        config: {} as AnalyzerContext['config'],
        adapter: FIXTURE_ADAPTER,
        options: {},
        filePath: 'fixture.ts',
        content,
        root: buildFixtureTree(),
    };
}

/** Build a streaming entry recording start lines of every dispatched node. */
function makeRecordingEntry(lines: number[]): StreamingEntry {
    return {
        analyzer: {
            name: 'recorder',
            visit: (nodeView) => {
                if (nodeView.start) lines.push(nodeView.start.line);
            },
        },
        ctx: makeContext(),
    };
}

/** Build a typed Issue for SWA finalize pruning tests. */
function makeRuleIssue(rule: string, startLine: number): Issue {
    return {
        id: `test:${rule}:fixture.ts:${startLine}`,
        analyzer: 'simplify',
        rule,
        severity: 'warning',
        message: `test finding for ${rule}`,
        detail: {},
        location: {
            file: 'fixture.ts',
            start: { line: startLine, column: 1 },
            end: { line: startLine, column: 1 },
        },
    };
}

describe('Sparse AST hopper predicates and telemetry counters', () => {
    const activeWindow = { startLine: 10, endLine: 20 };

    it('classifies node placement, prune eligibility, and dispatch rules accurately', () => {
        expect(classifyNodeForWindow(makeSpanNode(12, 15), activeWindow)).toBe('inside');
        expect(classifyNodeForWindow(makeSpanNode(5, 15), activeWindow)).toBe('wraps');
        expect(classifyNodeForWindow(makeSpanNode(1, 9), activeWindow)).toBe('before');
        expect(classifyNodeForWindow(makeSpanNode(21, 30), activeWindow)).toBe('after');
        expect(classifyNodeForWindow(makeSpanNode(10, 20), activeWindow)).toBe('inside');
        expect(classifyNodeForWindow({ kind: NodeKind.Call }, activeWindow)).toBe('unknown');
        expect(classifyNodeForWindow(makeSpanNode(21, 30), undefined)).toBe('inside');

        expect(isSubtreePrunable(makeSpanNode(1, 9), activeWindow)).toBe(true);
        expect(isSubtreePrunable(makeSpanNode(21, 30), activeWindow)).toBe(true);
        expect(isSubtreePrunable(makeSpanNode(12, 15), activeWindow)).toBe(false);
        expect(isSubtreePrunable(makeSpanNode(9, 11), activeWindow)).toBe(false);
        expect(isSubtreePrunable({ kind: NodeKind.Call }, activeWindow)).toBe(false);
        expect(isSubtreePrunable(makeSpanNode(21, 30), undefined)).toBe(false);

        expect(shouldDispatchNode(makeSpanNode(12, 15), activeWindow)).toBe(true);
        expect(shouldDispatchNode(makeSpanNode(5, 15), activeWindow)).toBe(true);
        expect(shouldDispatchNode(makeSpanNode(1, 9), activeWindow)).toBe(false);
        expect(shouldDispatchNode({ kind: NodeKind.Call }, activeWindow)).toBe(true);
    });

    it('computes real visit/prune totals and prune ratio', () => {
        const stats = createSparseHopperStats();
        expect(totalHopperNodes(stats)).toBe(0);
        expect(hopperPruneRatio(stats)).toBe(0);
        stats.visited = 30;
        stats.pruned = 70;
        expect(totalHopperNodes(stats)).toBe(100);
        expect(hopperPruneRatio(stats)).toBe(0.7);
    });
});

describe('Sparse AST hopper runStreaming equivalence', () => {
    it('dispatches only in-window nodes for bounded spans and prunes empty spans', () => {
        const fullLines: number[] = [];
        runStreaming(FIXTURE_ADAPTER, buildFixtureTree(), [makeRecordingEntry(fullLines)]);
        expect(fullLines).toEqual([1, 2, 6, 7, 11, 12, 16, 17]);

        const boundedLines: number[] = [];
        const stats = createSparseHopperStats();
        runStreaming(FIXTURE_ADAPTER, buildFixtureTree(), [makeRecordingEntry(boundedLines)], {
            lineBounds: [6, 9],
            hopperStats: stats,
        });
        expect(boundedLines).toEqual([6, 7]);
        expect(stats.pruned).toBe(3);
        expect(hopperPruneRatio(stats)).toBeGreaterThan(0.5);

        const emptyLines: number[] = [];
        const emptyStats = createSparseHopperStats();
        runStreaming(FIXTURE_ADAPTER, buildFixtureTree(), [makeRecordingEntry(emptyLines)], {
            lineBounds: [40, 50],
            hopperStats: emptyStats,
        });
        expect(emptyLines).toEqual([]);
        expect(emptyStats.visited).toBe(0);
        expect(emptyStats.pruned).toBeGreaterThanOrEqual(4);
        expect(hopperPruneRatio(emptyStats)).toBe(1);
    });
});

describe('Sparse AST hopper profiling exemption and finalize survival', () => {
    it('exempts FileMetricCollector from pruning and preserves file-level finalize rules', () => {
        const sampleContent = 'let x = 1;\n'.repeat(20);
        const fullCollector = new FileMetricCollector();
        runStreaming(FIXTURE_ADAPTER, buildFixtureTree(), [
            { analyzer: fullCollector, ctx: makeContext(sampleContent) },
        ]);
        fullCollector.finalize(makeContext(sampleContent));

        const boundedCollector = new FileMetricCollector();
        const stats = createSparseHopperStats();
        runStreaming(
            FIXTURE_ADAPTER,
            buildFixtureTree(),
            [{ analyzer: boundedCollector, ctx: makeContext(sampleContent) }],
            { lineBounds: [6, 9], hopperStats: stats },
        );
        boundedCollector.finalize(makeContext(sampleContent));

        expect(boundedCollector.functions).toBe(fullCollector.functions);
        expect(boundedCollector.topLevelDeclarations).toBe(fullCollector.topLevelDeclarations);
        expect(boundedCollector.maxNesting).toBe(fullCollector.maxNesting);
        expect(boundedCollector.exportedSymbols).toBe(fullCollector.exportedSymbols);
        expect(stats.pruned).toBe(6);

        const swaManager = new SwaBoundedReplayManager();
        const surviving = swaManager.pruneIssuesOutsideWindow(
            [
                makeRuleIssue('NAM-FIL-001', 1),
                makeRuleIssue('VOL-FIL-001', 1),
                makeRuleIssue('SIM-EXP-001', 10),
                makeRuleIssue('CMP-IF-001', 420),
            ],
            {
                startLine: 400,
                endLine: 470,
                isBounded: true,
                requiresFullReplay: false,
                effectiveSpanLines: 71,
                reason: REASON_BOUNDED_LOCAL,
            },
        );
        expect(surviving).toHaveLength(3);
        expect(surviving.map((issue) => issue.rule)).toEqual([
            'NAM-FIL-001',
            'VOL-FIL-001',
            'CMP-IF-001',
        ]);
    });
});
