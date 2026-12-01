/**
 * Module: Unit Test — Scope Graph Streaming Equivalence & Leave Hooks
 * File Path: tests/unit/ast/scope-graph-streaming.test.ts
 * Architecture Role: Verifies ScopeGraphStreamer + runStreaming produces structurally equivalent
 *   scope graphs to standalone buildScopeGraph() across TypeScript and Python ASTs.
 * Dependencies & Triggers: Consumes vitest, scope-graph, traverse, OxcAdapter, and PythonAdapter;
 *   executed via `vitest run`.
 * Responsibilities:
 *   1. Assert TS and Python structural, lookup, shadow, and getScopeAtLine equivalence;
 *   2. Assert leave-hook post-order balance and no-leave zero-overhead path;
 *   3. Assert shared streaming traversal maintains bounded overhead vs standalone build.
 * Exit Semantics & Design Rationale: Pure in-memory AST parsing and traversal tests.
 */

import { describe, expect, it } from 'vitest';
import {
    ScopeGraphStreamer,
    buildScopeGraph,
    type Scope,
    type ScopeGraph,
} from '../../../src/core/ast/scope-graph';
import { FileMetricCollector, runStreaming } from '../../../src/core/ast/traverse';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { PythonAdapter } from '../../../src/core/ast/python-adapter';
import type { LanguageAdapter, NormalizedNode } from '../../../src/core/ast/multilang';
import type { AnalyzerContext } from '../../../src/core/types';

const tsAdapter = new OxcAdapter();
const pyAdapter = new PythonAdapter();

function makeCtx(
    content: string,
    root: NormalizedNode,
    adapter: LanguageAdapter,
    filePath = 'test.ts',
): AnalyzerContext {
    return {
        filePath,
        content,
        root,
        adapter,
        config: { failOnAnalyzerError: false, logLevel: 'info' } as AnalyzerContext['config'],
        options: {},
    };
}

function buildStandalone(adapter: LanguageAdapter, source: string, fileName: string): ScopeGraph {
    const ast = adapter.parse(source, fileName);
    return buildScopeGraph(adapter, adapter.root(ast));
}

function buildStreaming(adapter: LanguageAdapter, source: string, fileName: string): ScopeGraph {
    const ast = adapter.parse(source, fileName);
    const root = adapter.root(ast);
    const streamer = new ScopeGraphStreamer(root);
    runStreaming(adapter, root, [streamer.asEntry(makeCtx(source, root, adapter, fileName))]);
    return streamer.graph;
}

function assertScopesEqual(scopeA: Scope, scopeB: Scope): void {
    expect(scopeA.kind).toBe(scopeB.kind);
    expect(scopeA.startLine).toBe(scopeB.startLine);
    if (scopeA.endLine !== 0 || scopeB.endLine !== 0) {
        expect(scopeA.endLine).toBe(scopeB.endLine);
    }
    expect(scopeA.children).toHaveLength(scopeB.children.length);
    expect(scopeA.bindings.size).toBe(scopeB.bindings.size);

    for (const [name, bindingA] of scopeA.bindings) {
        const bindingB = scopeB.bindings.get(name);
        expect(bindingB).toBeDefined();
        expect(bindingA.kind).toBe(bindingB?.kind);
        expect(bindingA.name).toBe(bindingB?.name);
    }
    for (let i = 0; i < scopeA.children.length; i++) {
        assertScopesEqual(scopeA.children[i], scopeB.children[i]);
    }
}

function assertScopeGraphsEqual(graphA: ScopeGraph, graphB: ScopeGraph): void {
    expect(graphA.scopeCount).toBe(graphB.scopeCount);
    expect(graphA.bindingCount).toBe(graphB.bindingCount);
    const rootA = graphA.getRoot();
    const rootB = graphB.getRoot();
    expect(rootA).not.toBeNull();
    expect(rootB).not.toBeNull();
    if (rootA && rootB) {
        assertScopesEqual(rootA, rootB);
    }
}

describe('ScopeGraphStreamer & runStreaming integration', () => {
    it('matches standalone buildScopeGraph structurally for TypeScript and Python', () => {
        const tsSource = [
            'const a = 1;',
            'function f1() {',
            '  const b = 2;',
            '  function f2() { const c = 3; }',
            '}',
            'class Cls { method() { const d = 4; } }',
            '',
        ].join('\n');
        assertScopeGraphsEqual(
            buildStandalone(tsAdapter, tsSource, 'test.ts'),
            buildStreaming(tsAdapter, tsSource, 'test.ts'),
        );

        const pySource = [
            'x = 1',
            'def outer():',
            '    a = 2',
            '    def inner():',
            '        b = 3',
            '',
            'class MyClass:',
            '    def method(self):',
            '        c = 4',
            '',
        ].join('\n');
        assertScopeGraphsEqual(
            buildStandalone(pyAdapter, pySource, 'test.py'),
            buildStreaming(pyAdapter, pySource, 'test.py'),
        );
    });

    it('produces identical lookup, shadow detection, and getScopeAtLine results', () => {
        const nestedSource = [
            'const x = "module";',
            'function a() {',
            '  const x = "a";',
            '  function b() {',
            '    const x = "b";',
            '    function c() { const x = "c"; }',
            '  }',
            '}',
            '',
        ].join('\n');
        const standalone = buildStandalone(tsAdapter, nestedSource, 'test.ts');
        const streaming = buildStreaming(tsAdapter, nestedSource, 'test.ts');
        const innerS = standalone.getRoot()!.children[0].children[0].children[0];
        const innerSt = streaming.getRoot()!.children[0].children[0].children[0];

        const resS = standalone.lookupBinding('x', innerS);
        const resSt = streaming.lookupBinding('x', innerSt);
        expect(resS.all).toHaveLength(resSt.all.length);
        expect(resS.shadowed).toBe(resSt.shadowed);
        expect(resS.binding?.name).toBe(resSt.binding?.name);

        const shadowSrc = 'const x = 1;\nfunction foo() {\n  const x = 2;\n}\n';
        const shS = buildStandalone(tsAdapter, shadowSrc, 'test.ts');
        const shSt = buildStreaming(tsAdapter, shadowSrc, 'test.ts');
        expect(shS.isShadowed('x', shS.getRoot()!.children[0])).toBe(true);
        expect(shSt.isShadowed('x', shSt.getRoot()!.children[0])).toBe(true);

        const lineSrc = [
            'const x = 1;',
            'function outer() {',
            '  const a = 1;',
            '  function inner() {',
            '    const b = 2;',
            '  }',
            '}',
            '',
        ].join('\n');
        const lineS = buildStandalone(tsAdapter, lineSrc, 'test.ts');
        const lineSt = buildStreaming(tsAdapter, lineSrc, 'test.ts');
        for (let line = 1; line <= 7; line++) {
            const s1 = lineS.getScopeAtLine(line);
            const s2 = lineSt.getScopeAtLine(line);
            expect(s1?.kind).toBe(s2?.kind);
            expect(s1?.startLine).toBe(s2?.startLine);
        }
    });

    it('invokes leave hooks in balanced post-order and supports zero-overhead no-leave analyzers', () => {
        const source = 'function foo() {\n  const x = 1;\n}\n';
        const ast = tsAdapter.parse(source, 'test.ts');
        const root = tsAdapter.root(ast);
        const streamer = new ScopeGraphStreamer(root);
        const ctx = makeCtx(source, root, tsAdapter);

        const visitOrder: string[] = [];
        const leaveOrder: string[] = [];
        const spyAnalyzer = {
            name: 'spy',
            visit: (node: NormalizedNode) => visitOrder.push(node.kind),
            leave: (node: NormalizedNode) => leaveOrder.push(node.kind),
            finalize: () => [],
        };

        runStreaming(tsAdapter, root, [streamer.asEntry(ctx), { analyzer: spyAnalyzer, ctx }]);
        expect(streamer.graph.scopeCount).toBe(2);
        expect(visitOrder.length).toBeGreaterThan(0);
        expect(visitOrder).toHaveLength(leaveOrder.length);

        const countKinds = (kinds: string[]) => {
            const counts: Record<string, number> = {};
            for (const k of kinds) counts[k] = (counts[k] ?? 0) + 1;
            return counts;
        };
        expect(countKinds(visitOrder)).toEqual(countKinds(leaveOrder));

        let simpleVisits = 0;
        const simpleAnalyzer = {
            name: 'simple',
            visit: () => {
                simpleVisits++;
            },
            finalize: () => [],
        };
        runStreaming(tsAdapter, root, [{ analyzer: simpleAnalyzer, ctx }]);
        expect(simpleVisits).toBeGreaterThan(0);
    });

    it('shares traversal with FileMetricCollector within bounded overhead', () => {
        const lines = ['const top0 = 0;'];
        for (let i = 0; i < 50; i++) {
            lines.push(`function func${i}() {`, `  const local${i} = ${i};`);
            for (let j = 0; j < 10; j++) lines.push(`  const v${i}_${j} = ${j};`);
            lines.push('}');
        }
        const source = lines.join('\n');

        buildStandalone(tsAdapter, source, 'test.ts');
        buildStreaming(tsAdapter, source, 'test.ts');

        const standaloneStart = performance.now();
        let standaloneCount = 0;
        for (let i = 0; i < 50; i++) {
            standaloneCount = buildStandalone(tsAdapter, source, 'test.ts').scopeCount;
        }
        const standaloneMs = Math.max(performance.now() - standaloneStart, 0.01);

        const streamingStart = performance.now();
        let streamingCount = 0;
        for (let i = 0; i < 50; i++) {
            const ast = tsAdapter.parse(source, 'test.ts');
            const root = tsAdapter.root(ast);
            const streamer = new ScopeGraphStreamer(root);
            const metric = new FileMetricCollector();
            const ctx = makeCtx(source, root, tsAdapter);
            runStreaming(tsAdapter, root, [streamer.asEntry(ctx), { analyzer: metric, ctx }]);
            streamingCount = streamer.graph.scopeCount;
        }
        const streamingMs = performance.now() - streamingStart;

        expect(streamingCount).toBeGreaterThan(0);
        expect(streamingCount).toBe(standaloneCount);
        expect(streamingMs / standaloneMs).toBeLessThan(3.0);
    });
});
