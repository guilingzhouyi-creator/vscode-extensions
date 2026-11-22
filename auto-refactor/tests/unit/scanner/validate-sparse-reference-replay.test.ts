/**
 * Verifies the sparse reference replay planner core contracts: local bounded pass-through,
 * compound-anchor merging vs. span cap degradation, signature bridging with call-graph resolvers,
 * import mutation full replay, and deterministic cross-file caller ranking + issue pruning.
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { SparseReferenceResolver } from '../../../src/core/ast/sparse-reference-replay';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const {
    SparseReferenceReplayManager,
    SwaBoundedReplayManager,
    createCallGraphReferenceResolver,
    referenceFiles,
    REASON_COMPOUND_ANCHOR_WINDOW,
    REASON_SPARSE_BRIDGED_SIGNATURE,
    REASON_GLOBAL_MUTATION,
    REASON_MULTI_ANCHOR_SPAN,
    REASON_SIGNATURE_MUTATION,
    DEFAULT_MAX_COMPOUND_WINDOW_LINES,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { SymbolIndex } = requireFromHere(
    '../../../dist/core/intelligence/symbol-index',
) as typeof import('../../../src/core/intelligence/symbol-index');
const { CallGraph } = requireFromHere(
    '../../../dist/core/intelligence/callGraph',
) as typeof import('../../../src/core/intelligence/callGraph');

const SOURCE = [
    'import { util } from "./util";',
    '',
    'export function calculateTax(amount: number): number {',
    '    const rate = 0.2;',
    '    return amount * rate;',
    '}',
    '',
    'export function applyDiscount(amount: number): number {',
    '    return amount * 0.9;',
    '}',
    '',
    'export class Ledger {',
    '    public balance: number = 0;',
    '}',
    '',
].join('\n');

function buildCallGraph(callers: number): InstanceType<typeof CallGraph> {
    const index = new SymbolIndex();
    index.addDefinitions([{ name: 'calculateTax', kind: 'function', file: 'src/tax.ts', line: 3 }]);
    const references = Array.from({ length: callers }, (_, i) => ({
        name: 'calculateTax',
        file: `src/consumer-${String(i).padStart(2, '0')}.ts`,
        line: 10 + i,
        kind: 'call' as const,
        caller: `consumer${i}`,
    }));
    index.addReferences(references);
    return new CallGraph(index);
}

function computeTaxSignatureWindow(
    planner: InstanceType<typeof SparseReferenceReplayManager>,
    resolver?: SparseReferenceResolver,
) {
    const edited = SOURCE.replaceAll(
        'export function calculateTax(amount: number): number {',
        'export function calculateTax(amount: number, discount: number = 0): number {',
    );
    return planner.computeSparseReplayWindow({
        filePath: 'src/tax.ts',
        oldContent: SOURCE,
        newContent: edited,
        changedLines: [3, 3],
        resolveReferences: resolver,
    });
}

describe('sparse reference replay planner core routing', () => {
    it('keeps a localized edit as a plain bounded window without sparse references', () => {
        const planner = new SparseReferenceReplayManager();
        const edited = SOURCE.replaceAll('const rate = 0.2;', 'const rate = 0.25;');
        const win = planner.computeSparseReplayWindow({
            filePath: 'src/tax.ts',
            oldContent: SOURCE,
            newContent: edited,
            changedLines: [4, 4],
        });

        expect(win).toMatchObject({
            isBounded: true,
            requiresFullReplay: false,
            isSparseBridged: false,
            startLine: 3,
            endLine: 6,
        });
        expect(win.sparseReferences).toHaveLength(0);
    });

    it('merges adjacent anchors into a compound window and degrades honestly above cap', () => {
        const edited = SOURCE.replaceAll('return amount * 0.9;', 'return amount * 0.85;');
        const baseline = new SwaBoundedReplayManager().computeReplayWindow(
            'src/tax.ts',
            SOURCE,
            edited,
            [4, 9],
        );
        expect(baseline.reason).toBe(REASON_MULTI_ANCHOR_SPAN);
        expect(baseline.requiresFullReplay).toBe(true);

        const win = new SparseReferenceReplayManager().computeSparseReplayWindow({
            filePath: 'src/tax.ts',
            oldContent: SOURCE,
            newContent: edited,
            changedLines: [4, 9],
        });
        expect(win).toMatchObject({
            reason: REASON_COMPOUND_ANCHOR_WINDOW,
            isBounded: true,
            requiresFullReplay: false,
            startLine: 3,
            endLine: 10,
        });
        expect(win.effectiveSpanLines).toBeLessThanOrEqual(DEFAULT_MAX_COMPOUND_WINDOW_LINES);

        const capped = new SparseReferenceReplayManager(undefined, {
            maxCompoundWindowLines: 2,
        }).computeSparseReplayWindow({
            filePath: 'src/tax.ts',
            oldContent: SOURCE,
            newContent: edited,
            changedLines: [4, 9],
        });
        expect(capped).toMatchObject({
            isBounded: false,
            requiresFullReplay: true,
            reason: REASON_MULTI_ANCHOR_SPAN,
        });
    });

    it('bridges signature mutations with budgeted call sites and degrades without resolver', () => {
        const edited = SOURCE.replaceAll(
            'export function calculateTax(amount: number): number {',
            'export function calculateTax(amount: number, discount: number = 0): number {',
        );
        const baseline = new SwaBoundedReplayManager().computeReplayWindow(
            'src/tax.ts',
            SOURCE,
            edited,
            [3, 3],
        );
        expect(baseline.reason).toBe(REASON_SIGNATURE_MUTATION);
        expect(baseline.requiresFullReplay).toBe(true);

        const bridged = computeTaxSignatureWindow(
            new SparseReferenceReplayManager(),
            createCallGraphReferenceResolver(buildCallGraph(5)),
        );
        expect(bridged).toMatchObject({
            reason: REASON_SPARSE_BRIDGED_SIGNATURE,
            isBounded: true,
            requiresFullReplay: false,
            isSparseBridged: true,
            startLine: 3,
        });
        expect(bridged.sparseReferences).toHaveLength(5);
        expect(bridged.sparseReferences[0].symbol).toBe('calculateTax');

        const budgeted = computeTaxSignatureWindow(
            new SparseReferenceReplayManager(undefined, { maxSparseReferences: 3 }),
            createCallGraphReferenceResolver(buildCallGraph(40)),
        );
        expect(budgeted.sparseReferences).toHaveLength(3);
        expect(budgeted.effectiveSpanLines).toBeLessThanOrEqual(DEFAULT_MAX_COMPOUND_WINDOW_LINES);

        const noResolver = computeTaxSignatureWindow(new SparseReferenceReplayManager(), undefined);
        expect(noResolver).toMatchObject({
            isBounded: false,
            requiresFullReplay: true,
            isSparseBridged: false,
        });
    });

    it('keeps import mutations as whole-file replays even with a resolver', () => {
        const edited = SOURCE.replaceAll(
            'import { util } from "./util";',
            'import { util, extra } from "./util";',
        );
        const win = new SparseReferenceReplayManager().computeSparseReplayWindow({
            filePath: 'src/tax.ts',
            oldContent: SOURCE,
            newContent: edited,
            changedLines: [1, 1],
            resolveReferences: createCallGraphReferenceResolver(buildCallGraph(5)),
        });

        expect(win).toMatchObject({
            isBounded: false,
            requiresFullReplay: true,
            reason: REASON_GLOBAL_MUTATION,
        });
    });

    it('ranks cross-file callers first deterministically and delegates issue pruning', () => {
        const index = new SymbolIndex();
        index.addDefinitions([
            { name: 'shared', kind: 'function', file: 'src/shared.ts', line: 1 },
        ]);
        index.addReferences([
            {
                name: 'shared',
                file: 'src/shared.ts',
                line: 20,
                kind: 'call',
                caller: 'localCaller',
            },
            {
                name: 'shared',
                file: 'src/remote.ts',
                line: 8,
                kind: 'call',
                caller: 'remoteCaller',
            },
        ]);
        const resolver = createCallGraphReferenceResolver(new CallGraph(index));
        const first = resolver('shared', 1);
        const second = resolver('shared', 1);

        expect(first).toHaveLength(1);
        expect(first[0].file).toBe('src/remote.ts');
        expect(first).toEqual(second);
        expect(referenceFiles(first)).toEqual(['src/remote.ts']);
        expect(resolver('shared', 0)).toEqual([]);

        const planner = new SparseReferenceReplayManager();
        const edited = SOURCE.replaceAll('const rate = 0.2;', 'const rate = 0.25;');
        const win = planner.computeSparseReplayWindow({
            filePath: 'src/tax.ts',
            oldContent: SOURCE,
            newContent: edited,
            changedLines: [4, 4],
        });
        const issues = [1, 4, 12].map(
            (line) =>
                ({
                    id: `r:${line}`,
                    analyzer: 'hygiene',
                    rule: 'HYG-001',
                    severity: 'info',
                    message: 'm',
                    location: {
                        file: 'src/tax.ts',
                        start: { line, column: 1 },
                        end: { line, column: 1 },
                    },
                }) as Issue,
        );
        const pruned = planner.pruneIssuesOutsideWindow(issues, win);
        expect(pruned).toHaveLength(1);
        expect(pruned[0].location.start.line).toBe(4);
    });
});
