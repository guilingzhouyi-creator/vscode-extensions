/**
 * Module: Unit Tests — Semantic Region Context Slice
 * File Path: tests/unit/intelligence/validate-context-slice.test.ts
 * Architecture Role: Key-point verification for the Agent-facing semantic context slice: asserts
 *   intent resolution into definition/dependency/impact regions, explicit budget truncation,
 *   unresolved-token reporting, and end-to-end real scan slice wiring.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *   `SymbolIndex`, `CallGraph`, `buildContextSlice`, and built `dist/api` (`queryContextSlice`).
 * Responsibilities:
 *   1. Verify definition, dependency, and impact region selection with evidence and constraints;
 *   2. Verify `maxRegions` budget enforcement, `truncated` disclosure, and `unresolved` tokens;
 *   3. Verify real `queryContextSlice` scan produces regions pointing at existing fixture files.
 * Exit Semantics & Design Rationale: Uses an isolated `os.tmpdir()` workspace cleaned via
 *   `rmSyncWithRetry` in `finally` so no temporary directories leak on Windows or POSIX.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';
import { CallGraph } from '../../../src/core/intelligence/callGraph';
import { buildContextSlice } from '../../../src/core/intelligence/context-slice';
import { SymbolIndex, collectSymbols } from '../../../src/core/intelligence/symbol-index';
import { rmSyncWithRetry } from '../../../scripts/lib/resilient-fs-cleanup';

const requireFromHere = createRequire(import.meta.url);
const { queryContextSlice } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

const INTENT_ALPHA_TIMEOUT = '给 alpha 增加超时处理';

/** Fixture: entry -> alpha -> beta -> gamma, one cross-file hop each. */
const CHAIN_FIXTURE: Readonly<Record<string, string>> = {
    'src/main.ts': [
        "import { alpha } from './a';",
        'export function entry(): void {',
        '  alpha();',
        '}',
        '',
    ].join('\n'),
    'src/a.ts': [
        "import { beta } from './b';",
        'export function alpha(): void {',
        '  beta();',
        '}',
        '',
    ].join('\n'),
    'src/b.ts': [
        "import { gamma } from './c';",
        'export function beta(): void {',
        '  gamma();',
        '}',
        '',
    ].join('\n'),
    'src/c.ts': ['export function gamma(): void {', '  return;', '}', ''].join('\n'),
};

function buildChainTree(fnName: string, calleeName: string): NormalizedNode {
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

function buildChainSymbolIndex(): SymbolIndex {
    const index = new SymbolIndex();
    const trees: Readonly<Record<string, NormalizedNode>> = {
        'src/main.ts': buildChainTree('entry', 'alpha'),
        'src/a.ts': buildChainTree('alpha', 'beta'),
        'src/b.ts': buildChainTree('beta', 'gamma'),
    };
    for (const [file, tree] of Object.entries(trees)) {
        const collected = collectSymbols(tree, file);
        index.addDefinitions(collected.definitions);
        index.addReferences(collected.references);
    }
    return index;
}

describe('Semantic Region Context Slice Validation', () => {
    it('resolves definition, dependency, and impact regions with explicit evidence and constraints', () => {
        const index = buildChainSymbolIndex();
        const slice = buildContextSlice(INTENT_ALPHA_TIMEOUT, index, new CallGraph(index));

        expect(slice.symbols).toEqual(['alpha']);
        expect(
            slice.regions.some(
                (region) => region.role === 'definition' && region.file === 'src/a.ts',
            ),
        ).toBe(true);
        expect(slice.dependencies).toContain('beta');
        expect(slice.impacts).toContain('entry');
        expect(slice.regions.every((region) => region.reason.length > 0)).toBe(true);
        expect(
            slice.constraints.some(
                (line) => line.includes('Static inference') || line.includes('静态推断'),
            ),
        ).toBe(true);
        expect(slice.truncated).toBe(false);
    });

    it('enforces maxRegions truncation budgets and reports unresolved intent tokens', () => {
        const index = buildChainSymbolIndex();
        const capped = buildContextSlice(INTENT_ALPHA_TIMEOUT, index, new CallGraph(index), {
            maxRegions: 2,
        });
        expect(capped.regions).toHaveLength(2);
        expect(capped.truncated).toBe(true);

        const unmatched = buildContextSlice('alpha zetaUnknown', index, new CallGraph(index));
        expect(unmatched.unresolved).toEqual(['zetaUnknown']);
    });

    it('feeds a real scan into queryContextSlice with regions referencing existing files', async () => {
        const sandboxDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-slice-'));
        try {
            for (const [relPath, content] of Object.entries(CHAIN_FIXTURE)) {
                const absPath = path.join(sandboxDir, relPath);
                fs.mkdirSync(path.dirname(absPath), { recursive: true });
                fs.writeFileSync(absPath, content, 'utf8');
            }
            const configFile = path.join(sandboxDir, 'auto-refactor.config.json');
            fs.writeFileSync(
                configFile,
                JSON.stringify({ include: ['**/*.ts'], analyzers: {} }, null, 2),
                'utf8',
            );

            const realSlice = await queryContextSlice(INTENT_ALPHA_TIMEOUT, {
                root: sandboxDir,
                configFile,
                logLevel: 'silent',
                cache: false,
                workers: 1,
            });

            expect(realSlice.symbols).toEqual(['alpha']);
            expect(realSlice.dependencies).toContain('beta');
            expect(realSlice.impacts).toContain('entry');
            expect(realSlice.regions.length).toBeGreaterThan(0);
            for (const region of realSlice.regions) {
                expect(fs.existsSync(path.join(sandboxDir, region.file))).toBe(true);
            }
        } finally {
            rmSyncWithRetry(sandboxDir, { recursive: true, force: true });
        }
    });
});
