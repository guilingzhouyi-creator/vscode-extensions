/**
 * Module: Unit Tests — Cross-File Literal Index
 * File Path: tests/unit/intelligence/literal-index.test.ts
 * Architecture Role: Verifies the shared cross-file literal store across unit aggregation,
 *     role classification, materialized vs. projected AST traversal parity, L2 caching,
 *     and opt-in duplicate-literal diagnostics.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); exercises
 *     `src/core/intelligence/literal-index` and `dist/api` (`scan`).
 * Responsibilities:
 *     1. Assert idempotent site de-duplication, cross-file clustering, and meaning splits;
 *     2. Assert structural role inference and `unknown` fallback for unattributable sites;
 *     3. Assert materialized and lazy-projection scan paths produce identical literal stats;
 *     4. Assert cold cache and warm L2 cache hits preserve literal summaries and roles;
 *     5. Assert `literal-clusters:*` findings remain opt-in and carry multi-meaning splits.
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
import { NodeKind } from '../../../src/core/ast/multilang';
import {
    LITERAL_ROLE,
    LiteralIndex,
    classifyLiteralRole,
    type LiteralNodeView,
} from '../../../src/core/intelligence/literal-index';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

type LiteralScanReport = Awaited<ReturnType<typeof scan>>;

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const NO_CONSOLE_PLUGIN = path.resolve(TEST_DIR, '../../../samples/dist/analyzers/no-console.js');
const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

const SHARED_FIXTURE: Readonly<Record<string, string>> = {
    'src/ports.ts': 'export const PORT_ALPHA = 4242;\n',
    'src/hash.ts': 'export function hashStride(v: number): number {\n  return v * 4242;\n}\n',
    'src/totals.ts': 'export const TOTAL_OMEGA = 4242;\n',
};

const MATERIALIZED_CONFIG = {
    include: ['**/*.ts'],
    analyzers: {
        'no-console': { enabled: true },
        constants: { enabled: true, options: { crossFileLiteralClusters: true } },
    },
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

/** Build a synthetic literal view accepted by `LiteralIndex.addTree`. */
function makeLiteralNode(kind: NodeKind, text: string, line: number): LiteralNodeView {
    return { kind, text, start: { line, column: 1 }, children: [] };
}

/** Build a synthetic enclosing declaration node for unit literal-index tests. */
function makeDeclNode(
    kind: NodeKind,
    name: string,
    children: readonly LiteralNodeView[],
): LiteralNodeView {
    return { kind, name, start: { line: 1, column: 1 }, children };
}

/** Build five multi-role synthetic AST sites covering protocol, algorithm, fixture, generated. */
function buildSyntheticSites(): Array<[string, LiteralNodeView]> {
    return [
        [
            'src/net/protocol.ts',
            makeDeclNode(NodeKind.Constant, 'PORT_HTTP', [
                makeLiteralNode(NodeKind.NumericLiteral, '8080', 1),
            ]),
        ],
        [
            'src/alg/hash.ts',
            makeDeclNode(NodeKind.Function, 'hashStride', [
                makeLiteralNode(NodeKind.NumericLiteral, '8080', 1),
            ]),
        ],
        [
            'tests/fixtures/seed.ts',
            makeDeclNode(NodeKind.Variable, 'seed', [
                makeLiteralNode(NodeKind.NumericLiteral, '8080', 1),
            ]),
        ],
        [
            'src/generated/schema.ts',
            makeDeclNode(NodeKind.Constant, 'SCHEMA_VER', [
                makeLiteralNode(NodeKind.NumericLiteral, '512', 1),
            ]),
        ],
        [
            'src/util/format.ts',
            makeDeclNode(NodeKind.Function, 'formatDigest', [
                makeLiteralNode(NodeKind.StringLiteral, 'a3f1c9d4e7b20586', 3),
            ]),
        ],
    ];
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
): Promise<LiteralScanReport> {
    for (const [relPath, content] of Object.entries(SHARED_FIXTURE)) {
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

describe('LiteralIndex unit aggregation and role classification', () => {
    it('de-duplicates overlapping trees and preserves cross-file 3-way meaning splits', () => {
        const index = new LiteralIndex();
        const sites = buildSyntheticSites();
        for (const [file, tree] of sites) {
            index.addTree(file, tree);
            index.addTree(file, tree);
        }
        index.markBuiltFrom('unit');

        const summary = index.stats();
        expect(summary.occurrences).toBe(sites.length);
        expect(summary.files).toBe(sites.length);

        const shared = index.entries().find((entry) => entry.value === '8080');
        expect(shared).toBeDefined();
        expect(shared?.files).toHaveLength(3);
        expect(shared?.crossFile).toBe(true);
        expect(shared?.multiMeaning).toBe(true);
        expect(shared?.meanings).toHaveLength(3);
    });

    it('reports cross-file values in clusters() and infers roles without guessing', () => {
        const index = new LiteralIndex();
        for (const [file, tree] of buildSyntheticSites()) {
            index.addTree(file, tree);
        }
        index.markBuiltFrom('unit');

        const single = index.entries().find((entry) => entry.value === '512');
        expect(single?.crossFile).toBe(false);

        const clusterValues = index.clusters().map((entry) => entry.value);
        expect(clusterValues).toContain('8080');
        expect(clusterValues).not.toContain('512');

        const roles = index.stats().byRole;
        for (const role of ['fixture', 'generated', 'protocol', 'algorithm']) {
            expect(roles[role]).toBeGreaterThanOrEqual(1);
        }
        expect(classifyLiteralRole('src/a.ts', 'X', 'x', NodeKind.Literal)).toBe(
            LITERAL_ROLE.UNKNOWN,
        );
    });
});

describe('LiteralIndex scan traversal, L2 caching, and opt-in cluster findings', () => {
    it('feeds matching literal summaries across materialized, projection, and cached scans', async () => {
        const materializedRoot = makeSandboxDir('ar-literals-mat-');
        const projectedRoot = makeSandboxDir('ar-literals-proj-');

        const matReport = await runFixtureScan(materializedRoot, MATERIALIZED_CONFIG);
        const materialized = matReport.summary.literalIndex;
        expect(materialized).toBeDefined();
        expect(materialized?.builtFrom).toBe('materialized');
        expect(materialized?.occurrences).toBeGreaterThan(0);
        expect(materialized?.crossFileValues).toBeGreaterThanOrEqual(1);
        expect(materialized?.multiMeaningValues).toBeGreaterThanOrEqual(1);

        const projReport = await runFixtureScan(projectedRoot, PROJECTION_CONFIG);
        const projected = projReport.summary.literalIndex;
        expect(projected).toBeDefined();
        expect(projected?.builtFrom).toBe('projection');
        expect({ ...projected, builtFrom: materialized?.builtFrom }).toEqual(materialized);

        const cacheOptions = {
            root: projectedRoot,
            configFile: path.join(projectedRoot, 'auto-refactor.config.json'),
            cacheDir: path.join(projectedRoot, 'cache'),
            cache: true,
            daemon: 'off' as const,
            workers: 1,
            logLevel: 'silent' as const,
        };
        const coldScan = await scan(cacheOptions);
        const warmScan = await scan(cacheOptions);
        expect(coldScan.summary.literalIndex).toEqual(projected);
        expect(warmScan.summary.literalIndex).toEqual(projected);
    });

    it('keeps cluster diagnostics opt-in and publishes multi-meaning details when enabled', async () => {
        const materializedRoot = makeSandboxDir('ar-literals-diag-mat-');
        const projectedRoot = makeSandboxDir('ar-literals-diag-proj-');

        const matReport = await runFixtureScan(materializedRoot, MATERIALIZED_CONFIG);
        const projReport = await runFixtureScan(projectedRoot, PROJECTION_CONFIG);

        const findings = matReport.issues.filter((issue) =>
            issue.id.startsWith('literal-clusters:'),
        );
        expect(findings).toHaveLength(1);
        const detail = findings[0].detail as {
            value?: string;
            crossFile?: boolean;
            meanings?: unknown[];
        };
        expect(detail.value).toBe('4242');
        expect(detail.crossFile).toBe(true);
        expect(detail.meanings?.length).toBeGreaterThanOrEqual(2);
        expect(findings[0].rule).toBe('duplicate-literal');

        const projectedFindings = projReport.issues.filter((issue) =>
            issue.id.startsWith('literal-clusters:'),
        );
        expect(projectedFindings).toHaveLength(0);
    });
});
