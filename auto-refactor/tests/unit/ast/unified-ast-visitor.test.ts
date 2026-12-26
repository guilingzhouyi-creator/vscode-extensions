/**
 * Module: Unit Test — UnifiedAstVisitor Parity & LIFO Stack Invariants
 * File Path: tests/unit/ast/unified-ast-visitor.test.ts
 * Architecture Role: Verifies single-pass TypeScript AST traversal multiplexing, strict parity
 *   with recursive ts.forEachChild passes, enter/leave LIFO invariants, and edge-case handling.
 * Dependencies & Triggers: Consumes vitest, typescript, and UnifiedAstVisitor; executed via
 *   `vitest run`.
 * Responsibilities:
 *   1. Assert simultaneous multi-category collection in a single walk pass;
 *   2. Assert 100% node-reference parity against ts.forEachChild on synthetic and real files;
 *   3. Assert balanced LIFO enter/leave call-stack ordering and depth/parent consistency;
 *   4. Assert null/undefined guards, kind deduplication, and partial enter/leave listeners.
 * Exit Semantics & Design Rationale: Deterministic pure TypeScript compiler AST tests.
 */

import * as fs from 'fs';
import * as path from 'path';
import * as ts from 'typescript';
import { describe, expect, it } from 'vitest';
import { UnifiedAstVisitor } from '../../../src/core/ast/unified-ast-visitor';

function parseSource(sourceText: string, fileName = 'sample-test.ts'): ts.SourceFile {
    return ts.createSourceFile(fileName, sourceText, ts.ScriptTarget.Latest, true);
}

function traditionalCollect(rootNode: ts.Node, targetKind: ts.SyntaxKind): ts.Node[] {
    const results: ts.Node[] = [];
    const visit = (node: ts.Node): void => {
        if (node.kind === targetKind) results.push(node);
        ts.forEachChild(node, visit);
    };
    visit(rootNode);
    return results;
}

function assertSourceParity(source: ts.SourceFile): void {
    const kinds = [
        ts.SyntaxKind.FunctionDeclaration,
        ts.SyntaxKind.MethodDeclaration,
        ts.SyntaxKind.VariableDeclaration,
        ts.SyntaxKind.ClassDeclaration,
        ts.SyntaxKind.InterfaceDeclaration,
    ];
    const baseline = new Map<ts.SyntaxKind, ts.Node[]>(
        kinds.map((kind) => [kind, traditionalCollect(source, kind)]),
    );

    const unified = new Map<ts.SyntaxKind, ts.Node[]>();
    const visitor = new UnifiedAstVisitor();
    for (const kind of kinds) {
        const list: ts.Node[] = [];
        unified.set(kind, list);
        visitor.register({
            name: `collector-kind-${kind}`,
            kinds: [kind],
            enter: (node) => list.push(node),
        });
    }
    visitor.walk(source);

    for (const kind of kinds) {
        const expected = baseline.get(kind)!;
        const actual = unified.get(kind)!;
        expect(actual).toHaveLength(expected.length);
        for (let i = 0; i < expected.length; i++) {
            expect(actual[i]).toBe(expected[i]);
        }
    }
}

describe('UnifiedAstVisitor', () => {
    it('collects functions and variables simultaneously in a single pass', () => {
        const fixture = [
            'const globalLimit = 100;',
            'let retryCount = 0;',
            'function executeWorkflow(taskName: string): boolean {',
            '    const stepId = "step_1";',
            '    function logStep(msg: string): void { const timestamp = Date.now(); }',
            '    return true;',
            '}',
            'class PipelineWorker {',
            '    private status = "idle";',
            '    public processItem(item: string): void { const processed = item.trim(); }',
            '    public shutdown(): void { const graceful = true; }',
            '}',
        ].join('\n');

        const sourceFile = parseSource(fixture);
        const visitor = new UnifiedAstVisitor();
        const functions: string[] = [];
        const variables: string[] = [];

        visitor.register({
            name: 'function-and-method-collector',
            kinds: [ts.SyntaxKind.FunctionDeclaration, ts.SyntaxKind.MethodDeclaration],
            enter(node) {
                const decl = node as ts.FunctionDeclaration | ts.MethodDeclaration;
                functions.push(decl.name ? decl.name.getText(sourceFile) : '<anonymous>');
            },
        });
        visitor.register({
            name: 'variable-collector',
            kinds: [ts.SyntaxKind.VariableDeclaration],
            enter(node) {
                const decl = node as ts.VariableDeclaration;
                variables.push(decl.name.getText(sourceFile));
            },
        });
        visitor.walk(sourceFile);

        expect(functions).toEqual(['executeWorkflow', 'logStep', 'processItem', 'shutdown']);
        expect(variables).toEqual([
            'globalLimit',
            'retryCount',
            'stepId',
            'timestamp',
            'processed',
            'graceful',
        ]);
    });

    it('matches traditional ts.forEachChild passes across synthetic and real project files', () => {
        const synthetic = parseSource(
            [
                'interface Config { timeout: number; }',
                'const alpha = 1;',
                'let beta = 2;',
                'function compute(val: number): number {',
                '    const factor = 10;',
                '    return val * factor;',
                '}',
                'class Service {',
                '    public run(): void { const flag = true; }',
                '    private cleanup(): void { const err = null; }',
                '}',
            ].join('\n'),
        );
        const repoFile = path.resolve(__dirname, '../../../src/core/ast/oxc-predicates.ts');
        const realSource = parseSource(fs.readFileSync(repoFile, 'utf8'), 'oxc-predicates.ts');

        assertSourceParity(synthetic);
        assertSourceParity(realSource);
    });

    it('enforces balanced LIFO enter/leave nesting invariants', () => {
        const sourceFile = parseSource('function outer() { if (true) { const innerVal = 42; } }');
        const visitor = new UnifiedAstVisitor();
        const stack: Array<{ node: ts.Node; parent: ts.Node | undefined; depth: number }> = [];
        const enterIndices = new Map<ts.Node, number>();
        const leaveIndices = new Map<ts.Node, number>();
        let eventIndex = 0;

        visitor.register({
            name: 'stack-invariant-validator',
            enter(node, parent, depth = -1) {
                if (depth === 0) {
                    expect(parent).toBeUndefined();
                    expect(node).toBe(sourceFile);
                } else {
                    expect(stack.length).toBeGreaterThan(0);
                    expect(parent).toBe(stack[stack.length - 1].node);
                }
                expect(depth).toBe(stack.length);
                stack.push({ node, parent, depth });
                enterIndices.set(node, eventIndex++);
            },
            leave(node, parent, depth = -1) {
                const popped = stack.pop();
                expect(popped).toBeDefined();
                expect(popped?.node).toBe(node);
                expect(popped?.parent).toBe(parent);
                expect(popped?.depth).toBe(depth);
                leaveIndices.set(node, eventIndex++);
            },
        });
        visitor.walk(sourceFile);

        expect(stack).toHaveLength(0);
        expect(enterIndices.size).toBeGreaterThan(0);
        expect(enterIndices.size).toBe(leaveIndices.size);
        for (const [node, enterIdx] of enterIndices.entries()) {
            const leaveIdx = leaveIndices.get(node);
            expect(leaveIdx).toBeDefined();
            expect(enterIdx).toBeLessThan(leaveIdx!);
        }
    });

    it('handles empty/null inputs, duplicate kinds, and partial enter/leave listeners', () => {
        const visitor = new UnifiedAstVisitor();
        expect(() => visitor.walk(undefined as unknown as ts.SourceFile)).not.toThrow();
        expect(() => visitor.walk(null as unknown as ts.SourceFile)).not.toThrow();

        const sourceFile = parseSource('function duplicateKindTest() {}');
        let duplicateCount = 0;
        visitor.register({
            name: 'duplicate-kind-listener',
            kinds: [ts.SyntaxKind.FunctionDeclaration, ts.SyntaxKind.FunctionDeclaration],
            enter: () => {
                duplicateCount++;
            },
        });
        visitor.walk(sourceFile);
        expect(duplicateCount).toBe(1);

        let enterCalls = 0;
        let leaveCalls = 0;
        const partial = new UnifiedAstVisitor();
        partial.register({ name: 'enter-only', enter: () => void enterCalls++ });
        partial.register({ name: 'leave-only', leave: () => void leaveCalls++ });
        partial.walk(sourceFile);
        expect(enterCalls).toBeGreaterThan(0);
        expect(enterCalls).toBe(leaveCalls);
    });
});
