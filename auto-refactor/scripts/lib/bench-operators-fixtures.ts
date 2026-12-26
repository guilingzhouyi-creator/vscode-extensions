/**
 * Module: Verification Helper — Native Operator Benchmark Fixtures
 * File Path: scripts/lib/bench-operators-fixtures.ts
 * Architecture Role: Generates deterministic, zero-I/O in-memory workloads for the 7 native
 *   Rust N-API operators benchmarked by `bench-operators.ts` (`ops-pattern`, `ops-diff`,
 *   `ops-graph`, `ops-clone`).
 * Dependencies & Triggers: Consumed by `scripts/lib/bench-operators-suites.ts`.
 * Responsibilities: Synthesize repeatable inputs for pure-ASCII and Unicode AVX2 preflight,
 *   Teddy16 pattern scan, affix-stripped histogram diff, CSR/RPO graph+dataflow, and clones.
 * Exit Semantics & Design Rationale: Pure LCG PRNG generators ensuring stable floors across runs.
 */

function nextRand(state: { value: number }): number {
    state.value = (Math.imul(state.value, 1664525) + 1013904223) >>> 0;
    return state.value;
}

/**
 * Generates a pure-ASCII 64 KiB TypeScript file exercising the AVX2 fast path in `ops-pattern`.
 *
 * @returns Synthetic 64 KiB ASCII source text.
 */
export function buildPreflightAscii64k(): string {
    const unit =
        'export function computeMetric(alpha: number, beta: number): number {\n' +
        '    const delta = (alpha * 31 + beta) >>> 0;\n' +
        '    return delta > 128 ? delta - 16 : delta + 7;\n' +
        '}\n';
    const chunks: string[] = [];
    let total = 0;
    while (total < 65536) {
        chunks.push(unit);
        total += unit.length;
    }
    return chunks.join('').slice(0, 65536);
}

/**
 * Generates a 64 KiB TypeScript file with periodic Unicode whitespace (`\u00A0`, `\u3000`)
 * exercising the ECMAScript Unicode whitespace fallback path in `ops-pattern`.
 *
 * @returns Synthetic 64 KiB mixed ASCII/Unicode source text.
 */
export function buildPreflightUnicode64k(): string {
    const unit =
        'export function computeMetric(alpha: number, beta: number): number {\n' +
        '    const delta = (alpha * 31 + beta) >>> 0;\n' +
        '    return delta > 128 ? delta - 16 : delta + 7;\n' +
        '}\n' +
        '\u00A0\u3000  \n';
    const chunks: string[] = [];
    let total = 0;
    while (total < 65536) {
        chunks.push(unit);
        total += unit.length;
    }
    return chunks.join('').slice(0, 65536);
}

/**
 * Generates 16 multi-byte pattern needles exercising `PreflightTeddy16`.
 *
 * @returns Array of 16 pattern strings.
 */
export function buildPatternNeedles16(): string[] {
    return [
        'ev' + 'al(',
        'Func' + 'tion(',
        'exec' + 'Sync(',
        'spawn' + 'Sync(',
        'dangerouslySetInnerHTML',
        'innerHTML',
        'document.write',
        'child_process',
        'PRIVATE KEY',
        'AKIAIOSFODNN7',
        'ghp_token',
        'xoxb-secret',
        'sk_live_',
        'TODO: fix',
        'FIXME: remove',
        'computeMetric(',
    ];
}

/**
 * Generates a 1,000-line file pair with a localized mid-file edit for `ops-diff`.
 *
 * @returns Original and modified 1,000-line texts.
 */
export function buildHistogramDiffPair1k(): { oldText: string; newText: string } {
    const oldLines: string[] = [];
    for (let i = 0; i < 1000; i++) {
        oldLines.push(`export const metricRow_${i} = computeWeight(${i}, ${(i * 7) % 97});`);
    }
    const newLines = oldLines.slice();
    newLines[498] = 'export const metricRow_498 = computeWeightOptimized(498, 99);';
    newLines[499] = 'export const metricRow_499 = computeWeightOptimized(499, 100);';
    newLines.splice(505, 0, 'export const injectedInvariant = 42;');
    return { oldText: oldLines.join('\n'), newText: newLines.join('\n') };
}

/**
 * Generates a 500-node dependency graph with dense edges and embedded SCC cycles.
 *
 * @returns Directed `[from, to]` edge list.
 */
export function buildDependencyEdges500(): [string, string][] {
    const edges: [string, string][] = [];
    for (let i = 0; i < 500; i++) {
        const from = `mod_${i}`;
        edges.push([from, `mod_${(i + 1) % 500}`]);
        if (i + 7 < 500) edges.push([from, `mod_${i + 7}`]);
        if (i % 15 === 0 && i >= 15) edges.push([from, `mod_${i - 5}`]);
    }
    return edges;
}

/**
 * Generates a 200-node CFG with loops and gen/kill facts for RPO dataflow convergence.
 *
 * @returns Structured dataflow solver inputs.
 */
export function buildDataflowCfg200(): {
    entry: string;
    nodes: string[];
    edges: [string, string][];
    genMap: Record<string, string[]>;
    killMap: Record<string, string[]>;
} {
    const nodes: string[] = [];
    const edges: [string, string][] = [];
    const genMap: Record<string, string[]> = {};
    const killMap: Record<string, string[]> = {};
    for (let i = 0; i < 200; i++) {
        const id = `bb_${i}`;
        nodes.push(id);
        if (i + 1 < 200) edges.push([id, `bb_${i + 1}`]);
        if (i % 10 === 0 && i + 3 < 200) edges.push([id, `bb_${i + 3}`]);
        if (i > 0 && i % 25 === 0) edges.push([id, `bb_${i - 10}`]);
        genMap[id] = [`def_${i % 32}`, `live_${(i * 3) % 48}`];
        if (i % 4 === 0) {
            killMap[id] = [`def_${(i + 1) % 32}`];
        }
    }
    return { entry: 'bb_0', nodes, edges, genMap, killMap };
}

/**
 * Generates synthetic source corpora and changesets for MinHash, LSH, rolling clone, and coupling.
 *
 * @returns Clone benchmark fixture bundle.
 */
export function buildCloneFixtureBundle(): {
    rollingText: string;
    minhashFiles: string[];
    changesets: number[][];
} {
    const lines: string[] = [];
    for (let i = 0; i < 120; i++) {
        lines.push(`const value_${i} = transformInput(state, ${i}, ${(i * 13) % 53});`);
    }
    // Duplicate 8-line block near tail
    for (let i = 10; i < 18; i++) {
        lines.push(`const value_${i} = transformInput(state, ${i}, ${(i * 13) % 53});`);
    }
    const rollingText = lines.join('\n');

    const minhashFiles: string[] = [];
    for (let f = 0; f < 48; f++) {
        const family = f % 6;
        const body: string[] = [];
        for (let l = 0; l < 40; l++) {
            body.push(`const item_${l} = family_${family}(arg_${l}, ${(f % 3) + l});`);
        }
        minhashFiles.push(body.join('\n'));
    }

    const rng = { value: 0x5eed1234 };
    const changesets: number[][] = [];
    for (let c = 0; c < 120; c++) {
        const setLen = 3 + (nextRand(rng) % 7);
        const cs: number[] = [];
        for (let k = 0; k < setLen; k++) {
            cs.push(nextRand(rng) % 60);
        }
        changesets.push(cs);
    }

    return { rollingText, minhashFiles, changesets };
}
