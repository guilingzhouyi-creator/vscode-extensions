/**
 * Module: Unit Tests — Sliding Symbol Stream Bounded Working Set
 * File Path: tests/unit/scanner/sliding-symbol-stream.test.ts
 * Architecture Role: Verifies `SlidingSymbolStream` active-file budget enforcement, saliency
 *     hot-file protection against cold churn, and `SymbolIndex.createSlidingView` projection.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `SlidingSymbolStream`, `SymbolIndex`, `collectSymbols`, and `NodeKind`.
 * Responsibilities:
 *     1. Assert declarations survive eviction while reference edges stay within active budget;
 *     2. Assert recency/saliency shields hot files from eviction by cold newcomers;
 *     3. Assert `SymbolIndex.createSlidingView` preserves definitions, calls, and stats.
 * Exit Semantics & Design Rationale: Pure in-memory stream and index assertions; zero I/O.
 */

import { describe, expect, it } from 'vitest';
import { NodeKind } from '../../../src/core/ast/multilang';
import { SlidingSymbolStream } from '../../../src/core/intelligence/sliding-symbol-stream';
import {
    SymbolIndex,
    collectSymbols,
    type SymbolDefinition,
    type SymbolReference,
} from '../../../src/core/intelligence/symbol-index';

/** Build deterministic symbol definitions and call references for file `fileIndex`. */
function makeSymbolFixture(fileIndex: number): {
    definitions: SymbolDefinition[];
    references: SymbolReference[];
} {
    const file = `src/file-${fileIndex}.ts`;
    const caller = `handler${fileIndex}`;
    return {
        definitions: [{ name: caller, kind: 'function', file, line: 1 }],
        references: [{ name: 'shared', file, line: 2, kind: 'call', caller }],
    };
}

describe('SlidingSymbolStream budget eviction and saliency', () => {
    it('retains all declarations within active-file budget', () => {
        const stream = new SlidingSymbolStream(8);
        for (let idx = 0; idx < 40; idx += 1) {
            const fixture = makeSymbolFixture(idx);
            const targetFile = `src/file-${idx}.ts`;
            stream.admit(targetFile, fixture.definitions, fixture.references);
        }

        const summary = stream.stats();
        expect(summary.budget).toBe(8);
        expect(summary.activeFiles).toBe(8);
        expect(summary.evictedFiles).toBeGreaterThanOrEqual(32);
        expect(summary.retainedDefinitions).toBe(40);
        expect(summary.retainedReferences).toBeLessThanOrEqual(8);
        expect(stream.isActive('src/file-0.ts')).toBe(false);
        expect(stream.isActive('src/file-39.ts')).toBe(true);
        expect(stream.definitionsOf('handler0')).toHaveLength(1);
        expect(stream.referencesOf('shared')).toHaveLength(summary.retainedReferences);
    });

    it('shields frequently accessed hot files from cold eviction', () => {
        const stream = new SlidingSymbolStream(3);
        for (let idx = 0; idx < 5; idx += 1) {
            stream.admit(
                'src/hot.ts',
                [],
                [
                    {
                        name: 'hot',
                        file: 'src/hot.ts',
                        line: idx + 1,
                        kind: 'call',
                        caller: 'hotCaller',
                    },
                ],
            );
        }
        for (let idx = 0; idx < 10; idx += 1) {
            const coldFile = `src/cold-${idx}.ts`;
            stream.admit(
                coldFile,
                [],
                [{ name: 'cold', file: coldFile, line: 1, kind: 'call', caller: 'coldCaller' }],
            );
        }
        expect(stream.isActive('src/hot.ts')).toBe(true);
        expect(stream.stats().activeFiles).toBeLessThanOrEqual(3);
    });
});

describe('SlidingSymbolStream creation from SymbolIndex', () => {
    it('reproduces definitions, call edges, and stats via createSlidingView', () => {
        const index = new SymbolIndex();
        const parsed = collectSymbols(
            {
                kind: NodeKind.SourceFile,
                children: [
                    {
                        kind: NodeKind.Function,
                        name: 'alpha',
                        start: { line: 1, column: 1 },
                        children: [
                            { kind: NodeKind.Call, name: 'beta', start: { line: 2, column: 3 } },
                        ],
                    },
                    {
                        kind: NodeKind.Function,
                        name: 'beta',
                        start: { line: 5, column: 1 },
                        children: [],
                    },
                ],
            },
            'src/alpha.ts',
        );
        index.addDefinitions(parsed.definitions);
        index.addReferences(parsed.references);

        const slidingView = index.createSlidingView(16);
        expect(slidingView.definitionsOf('alpha')).toHaveLength(1);
        expect(slidingView.referencesOf('beta')).toHaveLength(1);
        const resolved = slidingView.resolve('beta');
        expect(resolved.definitions).toHaveLength(1);
        expect(resolved.references).toHaveLength(1);
        expect(slidingView.stats().activeFiles).toBe(1);
        expect(slidingView.stats().evictedFiles).toBe(0);
    });
});
