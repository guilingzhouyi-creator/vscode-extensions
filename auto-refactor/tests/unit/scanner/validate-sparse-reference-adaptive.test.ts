/**
 * Verifies sparse reference replay boundary guards and adaptive calibration: window shifting
 * containment, full multiline signature preservation, AST/text anchor cache isolation, polyglot
 * GDScript/Rust anchor extraction, and code-density adaptive window cap integration.
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { NormalizedNode } from '../../../src/core/ast/multilang';
import type { CodeDensityMetrics } from '../../../src/core/intelligence/code-density-analyzer';

const requireFromHere = createRequire(import.meta.url);
const {
    SparseReferenceReplayManager,
    SwaBoundedReplayManager,
    createCallGraphReferenceResolver,
    REASON_COMPOUND_ANCHOR_WINDOW,
    REASON_CHANGE_SPAN_EXCEEDS_CAP,
    DEFAULT_MAX_COMPOUND_WINDOW_LINES,
    resolveWindowCap,
    MIN_ADAPTIVE_WINDOW_CAP,
    MAX_ADAPTIVE_WINDOW_CAP,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { SymbolIndex } = requireFromHere(
    '../../../dist/core/intelligence/symbol-index',
) as typeof import('../../../src/core/intelligence/symbol-index');
const { CallGraph } = requireFromHere(
    '../../../dist/core/intelligence/callGraph',
) as typeof import('../../../src/core/intelligence/callGraph');

function buildThreeCallerGraph(): InstanceType<typeof CallGraph> {
    const index = new SymbolIndex();
    index.addDefinitions([
        { name: 'calculateTax', kind: 'function', file: 'src/calc.ts', line: 1 },
    ]);
    index.addReferences(
        Array.from({ length: 3 }, (_, i) => ({
            name: 'calculateTax',
            file: `src/caller-${i}.ts`,
            line: 10 + i,
            kind: 'call' as const,
            caller: `caller${i}`,
        })),
    );
    return new CallGraph(index);
}

describe('sparse reference replay boundary guards and adaptive caps', () => {
    it('shifts windows to guarantee change containment and rejects oversized spans', () => {
        const swa = new SwaBoundedReplayManager();
        const lines = ['export function processBatch(items: string[]): void {'];
        for (let i = 2; i < 400; i++) lines.push(`    const step${i} = ${i};`);
        lines.push('}');
        const source = lines.join('\n');

        const win129 = swa.computeReplayWindow(
            'src/batch.ts',
            source,
            source.replaceAll('const step129 = 129;', 'const step129 = 9999;'),
            [129, 129],
        );
        expect(win129.isBounded).toBe(true);
        expect(win129.requiresFullReplay).toBe(false);
        expect(win129.startLine).toBeLessThanOrEqual(129);
        expect(win129.endLine).toBeGreaterThanOrEqual(129);
        expect(win129.effectiveSpanLines).toBeLessThanOrEqual(128);

        const win200 = swa.computeReplayWindow(
            'src/batch.ts',
            source,
            source.replaceAll('const step200 = 200;', 'const step200 = 9999;'),
            [200, 200],
        );
        expect(win200.isBounded).toBe(true);
        expect(win200.startLine).toBeLessThanOrEqual(200);
        expect(win200.endLine).toBeGreaterThanOrEqual(200);
        expect(win200.effectiveSpanLines).toBeLessThanOrEqual(128);

        const editedOver = source
            .replaceAll('const step50 = 50;', 'const step50 = 9999;')
            .replaceAll('const step250 = 250;', 'const step250 = 9999;');
        const winOver = swa.computeReplayWindow('src/batch.ts', source, editedOver, [50, 250]);
        expect(winOver).toMatchObject({
            isBounded: false,
            requiresFullReplay: true,
            reason: REASON_CHANGE_SPAN_EXCEEDS_CAP,
        });
    });

    it('covers full multiline declarations on signature edits and isolates AST/text caches', () => {
        const multilineSource = [
            'export function calculateTax(',
            '    amount: number,',
            '    rate: number,',
            '): number {',
            '    const tax = amount * rate;',
            '    return tax;',
            '}',
        ].join('\n');
        const sigWin = new SparseReferenceReplayManager().computeSparseReplayWindow({
            filePath: 'src/calc.ts',
            oldContent: multilineSource,
            newContent: multilineSource.replaceAll(
                'export function calculateTax(',
                'export function calculateTaxNew(',
            ),
            changedLines: [1, 1],
            resolveReferences: createCallGraphReferenceResolver(buildThreeCallerGraph()),
        });
        expect(sigWin).toMatchObject({
            isBounded: true,
            startLine: 1,
            endLine: 7,
            effectiveSpanLines: 7,
            isSparseBridged: true,
        });

        const swa = new SwaBoundedReplayManager();
        const stmtSource = [
            'const A = 1;',
            'const B = 2;',
            'const C = 3;',
            'export function f(): void {',
            '    return;',
            '}',
        ].join('\n');
        const anchors = swa.indexAnchors('src/stmts.ts', stmtSource);
        expect(anchors.map((a) => [a.name, a.startLine, a.endLine])).toEqual([
            ['A', 1, 1],
            ['B', 2, 2],
            ['C', 3, 3],
            ['f', 4, 6],
        ]);

        const syntheticAstRoot = {
            kind: 'SourceFile',
            children: [
                {
                    kind: 'Function',
                    name: 'astOnlyFunc',
                    start: { line: 10, column: 1 },
                    end: { line: 20, column: 1 },
                    text: 'function astOnlyFunc() {}',
                    introducesBinding: true,
                },
            ],
        } as unknown as NormalizedNode;
        const astAnchors = swa.indexAnchors('src/stmts.ts', stmtSource, syntheticAstRoot);
        expect(astAnchors).toHaveLength(1);
        expect(astAnchors[0].name).toBe('astOnlyFunc');

        const textAgain = swa.indexAnchors('src/stmts.ts', stmtSource);
        expect(textAgain).toHaveLength(4);
        expect(textAgain[0].name).toBe('A');
    });

    it('recognizes polyglot GDScript and Rust anchors accurately', () => {
        const swa = new SwaBoundedReplayManager();
        const gdScript = [
            'var health = 100',
            'const MAX_HEALTH = 200',
            '',
            'func _ready() -> void:',
            '    print("ready")',
            '',
            'func _process(delta: float) -> void:',
            '    pass',
        ].join('\n');
        const gdAnchors = swa.indexAnchors('scripts/player.gd', gdScript);
        expect(gdAnchors.map((a) => [a.name, a.startLine, a.endLine])).toEqual([
            ['health', 1, 1],
            ['MAX_HEALTH', 2, 2],
            ['_ready', 4, 5],
            ['_process', 7, 8],
        ]);

        const rustScript = [
            'pub fn query(&self);',
            'pub fn compute(&self) -> u32 {',
            '    42',
            '}',
        ].join('\n');
        const rsAnchors = swa.indexAnchors('src/engine.rs', rustScript);
        expect(rsAnchors.map((a) => [a.name, a.startLine, a.endLine])).toEqual([
            ['query', 1, 1],
            ['compute', 2, 4],
        ]);
    });

    it('calibrates adaptive compound window caps from code density metrics', () => {
        const planner = new SparseReferenceReplayManager();
        const densityOf = (effectiveDensity: number): CodeDensityMetrics =>
            ({ effectiveDensity }) as unknown as CodeDensityMetrics;
        expect(resolveWindowCap()).toBe(DEFAULT_MAX_COMPOUND_WINDOW_LINES);
        expect(planner.resolveWindowCap()).toBe(DEFAULT_MAX_COMPOUND_WINDOW_LINES);
        expect(resolveWindowCap(densityOf(0.9))).toBe(185);
        expect(resolveWindowCap(densityOf(0.35))).toBe(475);
        expect(resolveWindowCap(densityOf(0.05))).toBe(MAX_ADAPTIVE_WINDOW_CAP);
        expect(resolveWindowCap(densityOf(1.0))).toBeGreaterThanOrEqual(MIN_ADAPTIVE_WINDOW_CAP);

        const mkTwoFns = (bodyLines: number, p1: string, p2: string): string =>
            [
                'export function f1(): void {',
                ...Array.from({ length: bodyLines }, (_, i) => `  const ${p1}${i} = ${i};`),
                '}',
                'export function f2(): void {',
                ...Array.from({ length: bodyLines }, (_, i) => `  const ${p2}${i} = ${i};`),
                '}',
            ].join('\n');

        const content = mkTwoFns(98, 'x', 'y');
        const edited = content
            .replaceAll('const x0 = 0;', 'const x0 = 999;')
            .replaceAll('const y0 = 0;', 'const y0 = 999;');

        const winDefault = planner.computeSparseReplayWindow({
            filePath: 'src/compound.ts',
            oldContent: content,
            newContent: edited,
            changedLines: [2, 102],
        });
        expect(winDefault.isBounded).toBe(true);
        expect(winDefault.reason).toBe(REASON_COMPOUND_ANCHOR_WINDOW);

        const winDense = planner.computeSparseReplayWindow({
            filePath: 'src/compound.ts',
            oldContent: content,
            newContent: edited,
            changedLines: [2, 102],
            density: densityOf(0.9),
        });
        expect(winDense.isBounded).toBe(false);
        expect(winDense.requiresFullReplay).toBe(true);

        const bigContent = mkTwoFns(148, 'a', 'b');
        const bigEdited = bigContent
            .replaceAll('const a0 = 0;', 'const a0 = 999;')
            .replaceAll('const b0 = 0;', 'const b0 = 999;');
        const winBigSparse = planner.computeSparseReplayWindow({
            filePath: 'src/sparse-compound.ts',
            oldContent: bigContent,
            newContent: bigEdited,
            changedLines: [2, 152],
            density: densityOf(0.35),
        });
        expect(winBigSparse.isBounded).toBe(true);
        expect(winBigSparse.reason).toBe(REASON_COMPOUND_ANCHOR_WINDOW);
    });
});
