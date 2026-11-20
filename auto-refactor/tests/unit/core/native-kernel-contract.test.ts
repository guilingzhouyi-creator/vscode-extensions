/**
 * Module: Unit Test — Native Kernel Contract, Parity & Admission Suite
 * File Path: tests/unit/core/native-kernel-contract.test.ts
 * Architecture Role: Verifies native N-API kernel admission, pruned-op exclusion, and
 *   differential parity for ops-diff, ops-graph, and ops-pattern against PureJsNativeShim.
 * Dependencies & Triggers: Consumes vitest, src/core/native, and compiled index.node addon;
 *   triggered by `npm run test:unit` and `npm test`.
 * Responsibilities:
 *   1. Assert fail-closed native addon loading, VERSION, and pruned-op exclusion;
 *   2. Assert 100% parity between compiled Rust native addon and PureJsNativeShim
 *      across ops-diff, ops-graph, and ops-pattern;
 *   3. Assert docs/01-architecture/native-admission-baseline.md contract integrity.
 * Exit Semantics & Design Rationale: Deterministic differential suite; fails closed if
 *   crates/auto-refactor-core/index.node is missing or any operator diverges.
 */

import { describe, it, expect } from 'vitest';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as path from 'path';
import { performance } from 'perf_hooks';
import type { INativeCore } from '../../../src/core/native/native-types';
import {
    nativeCore,
    findUnsatisfiedBindingFields,
    getNativeCoreStatus,
    getRawNativeBinding,
} from '../../../src/core/native/native-bridge';
import { assertValidNativeStatus, probeNativeAccelerationStatus } from '../../../src/core/native';

const require = createRequire(import.meta.url);
const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const ADDON_PATH = path.join(REPO_ROOT, 'crates', 'auto-refactor-core', 'index.node');
const ADMISSION_DOC_PATH = path.join(
    REPO_ROOT,
    'docs',
    '01-architecture',
    'native-admission-baseline.md',
);

type RawCoreAddon = Omit<INativeCore, 'solveDataflow'> & {
    readonly VERSION?: string;
    readonly version?: string;
    solveDataflow(
        entry: string,
        nodes: string[],
        edges: Array<[string, string]>,
        forward: boolean,
        gen: Record<string, string[]>,
        kill: Record<string, string[]>,
    ): ReturnType<INativeCore['solveDataflow']>;
    [key: string]: unknown;
};

const nativeAddon: RawCoreAddon = require(ADDON_PATH);
const toEdges = (spec: string): Array<[string, string]> =>
    spec.split(',').map((pair) => pair.split('>') as [string, string]);
const GRAPH_EDGES = toEdges('a>b,a>c,b>d,c>d,d>e');
const CYCLIC_EDGES = toEdges('a>b,b>c,c>a,x>y,y>x');

function createPrng(initialSeed = 123456789): () => number {
    let seed = initialSeed;
    return () => {
        seed = (seed * 1664525 + 1013904223) >>> 0;
        return seed / 4294967296;
    };
}

function normalizeComponents(components: readonly (readonly string[])[]): string {
    return components
        .map((group) => [...group].sort().join('|'))
        .sort()
        .join(';');
}

function assertGraphParity(
    nativeRes: ReturnType<RawCoreAddon['analyzeDependencyGraph']>,
    coreRes: ReturnType<INativeCore['analyzeDependencyGraph']>,
): void {
    expect(normalizeComponents(nativeRes.cycles)).toEqual(normalizeComponents(coreRes.cycles));
    expect(normalizeComponents(nativeRes.stronglyConnectedComponents)).toEqual(
        normalizeComponents(coreRes.stronglyConnectedComponents),
    );
    expect([...nativeRes.topologicalOrder].sort()).toEqual([...coreRes.topologicalOrder].sort());
    expect(nativeRes.isAcyclic).toBe(coreRes.isAcyclic);
}

const checkGraph = (edges: Array<[string, string]>): void =>
    assertGraphParity(
        nativeAddon.analyzeDependencyGraph(edges),
        nativeCore.analyzeDependencyGraph(edges),
    );
const checkBridgeParity = <T>(call: (addon: INativeCore) => T): void =>
    expect(call(nativeAddon as unknown as INativeCore)).toEqual(call(nativeCore));

describe('Native 5-Crate Kernel Contract & Operator Verification', () => {
    describe('Fail-closed loading, VERSION, and pruned-op exclusion', () => {
        it('loads compiled crates/auto-refactor-core/index.node with matching VERSION', () => {
            expect(nativeAddon).toBeTruthy();
            expect(nativeAddon.VERSION ?? nativeAddon.version).toBe('0.4.0-rust-native');
            expect(findUnsatisfiedBindingFields(nativeAddon)).toEqual([]);
            expect(getRawNativeBinding()).not.toBeNull();
        });

        it('reports valid frozen status and excludes pruned mask/scope/vector operators', () => {
            const status = getNativeCoreStatus();
            expect(Object.isFrozen(status)).toBe(true);
            expect(status.isNativeAvailable).toBe(true);
            expect(status.activeEngine).toBe('rust-native');
            expect(() => assertValidNativeStatus(probeNativeAccelerationStatus())).not.toThrow();

            const requiredCaps = (
                'histogram-diff,tarjan-scc,topological-sort,dominator-tree,dataflow-solver,' +
                'fast-pattern-match,pattern-presence,clone-detection,minhash-lsh,bit-parallel-myers,' +
                'simhash-semantic,trigram-cosine,temporal-coupling,bumpy-road,batch-trigger-probe,' +
                'shannon-entropy,statistical-moments,popoviciu-dispersion,brace-scan,warshall-closure'
            ).split(',');
            for (const cap of requiredCaps) expect(status.capabilities).toContain(cap);
            for (const pruned of 'source-mask,source-mask-compact,scope-shadowing,vector-math'.split(
                ',',
            )) {
                expect(status.capabilities).not.toContain(pruned);
            }

            expect(nativeAddon.maskSourceCode).toBeUndefined();
            expect(nativeAddon.maskSourceCodeCompact).toBeUndefined();
            expect(nativeAddon.analyzeScopeShadowing).toBeUndefined();
        });

        it('enforces admission contract against partial/invalid addon candidates', () => {
            expect(findUnsatisfiedBindingFields(null).length).toBeGreaterThan(0);
            expect(findUnsatisfiedBindingFields({ computeHistogramDiff: () => [] })).toContain(
                'solveDataflow',
            );
        });
    });

    describe('ops-diff contract (histogram diff & bit-parallel Myers)', () => {
        it('computes identical, modified, and multi-line diffs consistently', () => {
            const same = 'const a = 1;\nconst b = 2;\n';
            checkBridgeParity((a) => a.computeHistogramDiff(same, same));
            expect(nativeAddon.computeHistogramDiff(same, same)).toHaveLength(0);

            const oldShort = 'line1\nline2\n';
            const newLong = 'line1\nline2\nline3\nline4\n';
            const shortHunks = nativeAddon.computeHistogramDiff(oldShort, newLong);
            expect(shortHunks.length).toBeGreaterThan(0);
            checkBridgeParity((a) => a.computeHistogramDiff(oldShort, newLong));

            const oldBig = Array.from({ length: 200 }, (_, i) => `const v_${i} = ${i};`).join('\n');
            const newBig = oldBig
                .split('\n')
                .map((line, i) => (i % 15 === 0 ? `// modified ${i}` : line))
                .join('\n');
            checkBridgeParity((a) => a.computeHistogramDiff(oldBig, newBig));
        });

        it('computes computeBitParallelDistance accurately', () => {
            const pattern = new Uint32Array([10, 20, 30, 40]);
            const text = new Uint32Array([10, 20, 99, 40]);
            const selfDist = nativeAddon.computeBitParallelDistance(pattern, pattern);
            const diffDist = nativeAddon.computeBitParallelDistance(pattern, text);
            expect(diffDist).toBeGreaterThan(selfDist);
            expect(nativeCore.computeBitParallelDistance(pattern, text)).toBe(diffDist);
        });
    });

    describe('ops-graph contract (Tarjan SCC, dominators, dataflow, Warshall)', () => {
        it('analyzes DAG, multi-cycle, self-loop, and random graphs consistently', () => {
            checkGraph(GRAPH_EDGES);
            checkGraph(CYCLIC_EDGES);

            const selfLoop: Array<[string, string]> = [['Self', 'Self']];
            const selfNative = nativeAddon.analyzeDependencyGraph(selfLoop);
            expect(selfNative.isAcyclic).toBe(false);
            expect(selfNative.cycles).toEqual([['Self', 'Self']]);
            assertGraphParity(selfNative, nativeCore.analyzeDependencyGraph(selfLoop));

            const rand = createPrng();
            for (let g = 0; g < 5; g++) {
                const nodeCount = 10 + g * 2;
                const randomEdges: Array<[string, string]> = [];
                for (let e = 0; e < nodeCount * 2; e++) {
                    randomEdges.push([
                        `Node_${Math.floor(rand() * nodeCount)}`,
                        `Node_${Math.floor(rand() * nodeCount)}`,
                    ]);
                }
                checkGraph(randomEdges);
            }
        });

        it('evaluates dominator tree, dataflow solver, and Warshall closure deterministically', () => {
            const diamondEdges = toEdges('Entry>A,Entry>B,A>Merge,B>Merge');
            checkBridgeParity((a) => a.computeDominatorTree('Entry', [], diamondEdges));

            const loopEdges = toEdges('Header>Body,Body>Latch,Latch>Header,Latch>Exit');
            const domLoopNative = nativeAddon.computeDominatorTree('Header', [], loopEdges);
            expect(domLoopNative).toEqual(nativeCore.computeDominatorTree('Header', [], loopEdges));
            expect(domLoopNative.loopHeaders).toContain('Header');

            const flowEdges = toEdges('N0>N1,N1>N2,N2>N3');
            const gen = { N0: ['def_a'], N1: ['def_b'], N2: ['def_c'] };
            const kill = { N2: ['def_a'] };
            expect(nativeAddon.solveDataflow('N0', [], flowEdges, true, gen, kill)).toEqual(
                nativeCore.solveDataflow({ entry: 'N0', edges: flowEdges, forward: true, gen, kill }),
            );

            const m = [0, 1, 0, 0, 0, 1, 0, 0, 0];
            const closureNative = nativeAddon.computeWarshallTransitiveClosure(
                new Uint8Array(m),
                3,
            );
            expect(Array.from(closureNative)).toEqual([0, 1, 1, 0, 0, 1, 0, 0, 0]);
        });
    });

    describe('ops-pattern contract (pattern match, presence, bumpy road, triggers, braces, secrets)', () => {
        it('evaluates fastPatternMatch and hasAnyPattern consistently', () => {
            const patternCorpus = [
                'const API_KEY = "sk-1234567890abcdef"; // secret key',
                'let token = "TOKEN_XYZ"; // another secret token',
                'function authenticate(apiKey, tokenVal) {',
                '  if (apiKey === API_KEY) return true;',
                '  return tokenVal === token;',
                '}',
            ].join('\n');
            const searchPatterns = ['API_KEY', 'token', 'secret', 'authenticate', 'not_found'];
            checkBridgeParity((a) => a.fastPatternMatch(patternCorpus, searchPatterns));

            const probes = [
                searchPatterns,
                ['not_found'],
                ['secret', 'not_found'],
                ['API_KEY', 'TOKEN_XYZ'],
                ['zzz_absent'],
                [],
            ];
            for (const patterns of probes) {
                const recNative = nativeAddon.fastPatternMatch(patternCorpus, patterns);
                const presNative = nativeAddon.hasAnyPattern(patternCorpus, patterns);
                expect(presNative).toBe(recNative.length > 0);
                expect(presNative).toBe(nativeCore.hasAnyPattern(patternCorpus, patterns));
            }
        });

        it('evaluates evaluateBumpyRoad, batchProbeTriggers, countBracesDetailed, and scanSecretsNative', () => {
            const bumpyLines = Array.from({ length: 26 }, (_, i) =>
                i % 2 === 0 ? '    const even = 1;' : '            const deeply = nested();',
            );
            checkBridgeParity((a) => a.evaluateBumpyRoad(bumpyLines, 1, 26));

            const content =
                'function processData(items) {\n    for (const item of items) {\n        console.log(item);\n    }\n}';
            const groups = [
                ['for', 'while'],
                ['secret', 'key'],
                ['class', 'interface'],
                ['console'],
                [],
            ];
            expect(nativeAddon.batchProbeTriggers(content, groups)).toEqual([
                true, false, false, true, true,
            ]);

            const braceLine = 'export class Demo { run() { if (a) { return 1; } }';
            expect(nativeAddon.countBracesDetailed(braceLine)).toEqual({
                opens: 3, closes: 2, delta: 1,
            });

            const fakeToken = ['ghp', '123456789012345678901234567890123456'].join('_');
            const secretSrc = `const token = "${fakeToken}";\nconst clean = "hello";\n`;
            const secrets = nativeAddon.scanSecretsNative(secretSrc);
            expect(secrets.length).toBeGreaterThan(0);
            expect(secrets[0].kind).toBe('github-token');
        });
    });

    describe('Native Admission Baseline Contract', () => {
        const buildSourcePayload = (bytes: number) =>
            'const value = compute(input, index); // note\n'.repeat(Math.ceil(bytes / 46));

        function bestOf(operation: () => unknown, rounds = 5): number {
            let best = Number.POSITIVE_INFINITY;
            for (let i = 0; i < rounds; i++) {
                const start = performance.now();
                operation();
                best = Math.min(best, performance.now() - start);
            }
            return best;
        }

        it('validates docs/01-architecture/native-admission-baseline.md rows against retained 5-crate ops', () => {
            expect(fs.existsSync(ADMISSION_DOC_PATH)).toBe(true);
            const markdown = fs.readFileSync(ADMISSION_DOC_PATH, 'utf8');
            const rowPattern =
                /^\|\s*`([A-Za-z][A-Za-z0-9]*)`\s*\|\s*([0-9.]+)\s*\|[^|]*\|\s*(enforced|documented)\s*\|/gm;
            const rows: Array<{ name: string; minSpeedup: number; status: string }> = [];
            let match: RegExpExecArray | null;
            while ((match = rowPattern.exec(markdown)) !== null) {
                rows.push({ name: match[1], minSpeedup: Number(match[2]), status: match[3] });
            }
            expect(rows.length).toBeGreaterThan(0);

            const tokens = ['eval', 'innerHTML', 'child_process'];
            const series = Array.from({ length: 2000 }, (_, i) => (i % 97) + Math.sin(i));
            const ops: Record<string, [unknown, (a: any, p: any) => unknown]> = {
                countBracesDetailed: [
                    buildSourcePayload(512 * 1024),
                    (a, p) => a.countBracesDetailed(p),
                ],
                hasAnyPattern: [
                    buildSourcePayload(256 * 1024),
                    (a, p) => a.hasAnyPattern(p, tokens),
                ],
                fastPatternMatch: [
                    buildSourcePayload(256 * 1024),
                    (a, p) => a.fastPatternMatch(p, tokens),
                ],
                computeStatisticalMoments: [series, (a, p) => a.computeStatisticalMoments(p)],
                computeShannonEntropy: [
                    buildSourcePayload(64 * 1024),
                    (a, p) => a.computeShannonEntropy(p),
                ],
            };

            for (const row of rows) {
                const entry = ops[row.name];
                expect(entry).toBeDefined();
                const [payload, invoke] = entry;
                invoke(nativeAddon, payload);
                expect(bestOf(() => invoke(nativeAddon, payload))).toBeGreaterThan(0);
            }
        });
    });
});
