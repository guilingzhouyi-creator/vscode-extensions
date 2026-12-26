/**
 * Module: Unit Tests — Cross-File Call Graph
 * File Path: tests/unit/intelligence/call-graph.test.ts
 * Architecture Role: Verifies CallGraph edge derivation over SymbolIndex, ambiguity tracking,
 *     cycle-safe deep traversal with TRACE_LIMIT cutoff, and materialized vs. lazy-projection
 *     scan parity.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); exercises
 *     `src/core/intelligence/callGraph`, `src/core/intelligence/symbol-index`, and `dist/api`.
 * Responsibilities:
 *     1. Assert caller attribution, cross-file resolution, 3-hop walk, and unresolved edges;
 *     2. Assert self/mutual cycle safety, ambiguous multi-definition counts, and chain cutoff;
 *     3. Assert real materialized and lazy-projection `scan()` paths publish matching counters.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` fixture roots cleaned in
 *     `afterAll`; invokes compiled `dist/api` via `createRequire` because parser adapters load
 *     native CJS addons dynamically.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';
import { CallGraph } from '../../../src/core/intelligence/callGraph';
import { SymbolIndex, collectSymbols } from '../../../src/core/intelligence/symbol-index';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

type CallGraphScanReport = Awaited<ReturnType<typeof scan>>;

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const NO_CONSOLE_PLUGIN = path.resolve(TEST_DIR, '../../../samples/dist/analyzers/no-console.js');
const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

const CALL_CHAIN_FIXTURE: Readonly<Record<string, string>> = {
    'src/a.ts': ["import { b } from './b';", 'export function a(): void {', '  b();', '}', ''].join(
        '\n',
    ),
    'src/b.ts': ["import { c } from './c';", 'export function b(): void {', '  c();', '}', ''].join(
        '\n',
    ),
    'src/c.ts': ["import { d } from './d';", 'export function c(): void {', '  d();', '}', ''].join(
        '\n',
    ),
    'src/d.ts': ['export function d(): void {', '  externalProbe();', '}', ''].join('\n'),
};

const MATERIALIZED_CONFIG = {
    include: ['**/*.ts'],
    analyzers: { 'no-console': { enabled: true } },
    customAnalyzers: [
        {
            name: 'no-console',
            module: NO_CONSOLE_PLUGIN,
            enabled: true,
            signals: ['LITERAL'],
            track: 'fast',
        },
    ],
};

const PROJECTION_CONFIG = { include: ['**/*.ts'], analyzers: {} };

/** Build one synthetic SourceFile node with a function declaration containing a single call. */
function makeChainTree(fnName: string, calleeName: string): NormalizedNode {
    return {
        kind: NodeKind.SourceFile,
        children: [
            {
                kind: NodeKind.Function,
                name: fnName,
                start: { line: 2, column: 1 },
                children: [
                    { kind: NodeKind.Call, name: calleeName, start: { line: 3, column: 3 } },
                ],
            },
        ],
    };
}

/** Populate a SymbolIndex from a map of `{ filePath: NormalizedNode }`. */
function buildIndexFromTrees(trees: Readonly<Record<string, NormalizedNode>>): SymbolIndex {
    const index = new SymbolIndex();
    for (const [file, tree] of Object.entries(trees)) {
        const collected = collectSymbols(tree, file);
        index.addDefinitions(collected.definitions);
        index.addReferences(collected.references);
    }
    return index;
}

/** Populate a synthetic linear chain `n0 -> n1 -> ... -> n<length>` in a SymbolIndex. */
function buildDeepChainIndex(length: number): SymbolIndex {
    const index = new SymbolIndex();
    const definitions = [];
    const references = [];
    for (let step = 0; step <= length; step += 1) {
        const fnName = `n${step}`;
        const file = `src/chain-${step}.ts`;
        definitions.push({ name: fnName, kind: 'function' as const, file, line: 1 });
        if (step < length) {
            references.push({
                name: `n${step + 1}`,
                file,
                line: 2,
                kind: 'call' as const,
                caller: fnName,
            });
        }
    }
    index.addDefinitions(definitions);
    index.addReferences(references);
    return index;
}

/** Create a tracked sandbox directory under the canonical OS temp root. */
function makeSandboxDir(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(SANDBOX_BASE, prefix));
    createdSandboxes.push(dir);
    return dir;
}

/** Materialize fixture files + config into `root` and run a quiet uncached `scan()`. */
async function runFixtureScan(
    root: string,
    config: Record<string, unknown>,
): Promise<CallGraphScanReport> {
    for (const [relPath, content] of Object.entries(CALL_CHAIN_FIXTURE)) {
        const target = path.join(root, relPath);
        fs.mkdirSync(path.dirname(target), { recursive: true });
        fs.writeFileSync(target, content, 'utf8');
    }
    const configFile = path.join(root, 'auto-refactor.config.json');
    fs.writeFileSync(configFile, JSON.stringify(config, null, 2), 'utf8');
    return scan({ root, configFile, logLevel: 'silent', cache: false, daemon: 'off', workers: 1 });
}

afterAll(() => {
    while (createdSandboxes.length > 0) {
        const dir = createdSandboxes.pop();
        if (!dir) continue;
        const resolved = path.resolve(dir);
        if (!resolved.startsWith(SANDBOX_BASE + path.sep)) continue;
        fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 3, retryDelay: 50 });
    }
});

describe('CallGraph derivation, resolution, and cycle/cutoff bounds', () => {
    it('resolves cross-file edges, 3-hop chains, and unresolved calls honestly', () => {
        const index = buildIndexFromTrees({
            'src/a.ts': makeChainTree('a', 'b'),
            'src/b.ts': makeChainTree('b', 'c'),
            'src/c.ts': makeChainTree('c', 'd'),
            'src/d.ts': makeChainTree('d', 'externalProbe'),
        });
        const graph = new CallGraph(index);

        const firstHop = graph.calleesOf('a');
        expect(firstHop).toHaveLength(1);
        expect(firstHop[0]).toMatchObject({
            callee: 'b',
            callerFile: 'src/a.ts',
            calleeFile: 'src/b.ts',
            crossFile: true,
            resolved: true,
            definitionCount: 1,
        });
        expect(graph.reachableFrom('a')).toEqual(['b', 'c', 'd', 'externalProbe']);

        const unresolved = graph.edges().filter((edge) => !edge.resolved);
        expect(unresolved).toHaveLength(1);
        expect(unresolved[0].callee).toBe('externalProbe');
        expect(unresolved[0].calleeFile).toBeNull();

        const summary = graph.stats();
        expect(summary.attributedEdges).toBe(summary.edges);
        expect(summary.crossFileEdges).toBe(3);
        expect(summary.unresolvedEdges).toBe(1);
    });

    it('tracks ambiguous multi-definitions, unattributed calls, cycles, and TRACE_LIMIT cutoff', () => {
        const index = buildIndexFromTrees({
            'src/cycle-a.ts': makeChainTree('cycleA', 'cycleB'),
            'src/cycle-b.ts': makeChainTree('cycleB', 'cycleA'),
            'src/one.ts': makeChainTree('sharedTarget', 'selfPing'),
            'src/two.ts': {
                kind: NodeKind.SourceFile,
                children: [
                    {
                        kind: NodeKind.Function,
                        name: 'sharedTarget',
                        start: { line: 1, column: 1 },
                    },
                    { kind: NodeKind.Call, name: 'sharedTarget', start: { line: 4, column: 1 } },
                ],
            },
        });
        const graph = new CallGraph(index);
        expect(graph.reachableFrom('cycleA')).toEqual(['cycleB']);

        const callersOfShared = graph.callersOf('sharedTarget');
        expect(callersOfShared).toHaveLength(1);
        expect(callersOfShared[0].caller).toBeNull();
        expect(callersOfShared[0].definitionCount).toBe(2);
        expect(graph.stats().attributedEdges).toBe(graph.stats().edges - 1);

        const deepGraph = new CallGraph(buildDeepChainIndex(10005));
        const reached = deepGraph.reachableFrom('n0');
        expect(reached).toHaveLength(10000);
        expect(reached[0]).toBe('n1');
        expect(reached[reached.length - 1]).toBe('n10000');
    });
});

describe('CallGraph real scan traversal parity', () => {
    it('publishes identical edge and cross-file counts across materialized and projection paths', async () => {
        const materializedRoot = makeSandboxDir('ar-callgraph-mat-');
        const projectedRoot = makeSandboxDir('ar-callgraph-proj-');

        const matReport = await runFixtureScan(materializedRoot, MATERIALIZED_CONFIG);
        const materializedStats = matReport.summary.callGraph;
        expect(materializedStats).toBeDefined();
        expect(materializedStats?.builtFrom).toBe('materialized');
        expect(materializedStats?.attributedEdges).toBe(materializedStats?.edges);
        expect(materializedStats?.crossFileEdges).toBeGreaterThanOrEqual(3);
        expect(materializedStats?.unresolvedEdges).toBeGreaterThanOrEqual(1);

        const projReport = await runFixtureScan(projectedRoot, PROJECTION_CONFIG);
        const projectedStats = projReport.summary.callGraph;
        expect(projectedStats).toBeDefined();
        expect(projectedStats?.builtFrom).toBe('projection');
        expect(projectedStats?.unresolvedEdges).toBeGreaterThanOrEqual(1);
        expect(projectedStats?.crossFileEdges).toBeGreaterThanOrEqual(3);
        expect(projectedStats?.edges).toBe(materializedStats?.edges);
        expect(projectedStats?.crossFileEdges).toBe(materializedStats?.crossFileEdges);
    });
});
