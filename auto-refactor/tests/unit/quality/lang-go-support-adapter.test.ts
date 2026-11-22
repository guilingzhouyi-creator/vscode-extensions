/**
 * Module: Unit Tests — Go Language Adapter NodeKind Mapping
 * File Path: tests/unit/quality/lang-go-support-adapter.test.ts
 * Architecture Role: Locks `GoAdapter` `NodeKind` extraction and registry resolution (`adapterFor`,
 *   `hasAdapterFor`) split from `validate-go-support.js` to stay within ELOC budgets.
 * Dependencies & Triggers: Vitest unit suite; loads `GoAdapter`, `NodeKind`, `adapterFor`, and
 *   `hasAdapterFor` from built `dist/` runtime.
 * Responsibilities:
 *   1. Assert all 14 `NodeKind` categories (SourceFile through Literal) map accurately on Go syntax;
 *   2. Assert `GoAdapter` id, `.go` extension registration, and `adapterFor`/`hasAdapterFor` resolution.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory AST adapter assertions.
 */

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { NormalizedNode } from '../../../src/core/ast/multilang';

const requireFromHere = createRequire(import.meta.url);
const { GoAdapter } = requireFromHere(
    '../../../dist/core/ast/go-adapter',
) as typeof import('../../../src/core/ast/go-adapter');
const { NodeKind } = requireFromHere(
    '../../../dist/core/ast/multilang',
) as typeof import('../../../src/core/ast/multilang');
const { adapterFor, hasAdapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');

const GO_FIXTURE = [
    '// Package sample is a sample Go package.',
    'package sample',
    '',
    'import (',
    '\t"context"',
    '\t"fmt"',
    '\t"os"',
    ')',
    '',
    '// MaxRetries is the maximum number of retries.',
    'const MaxRetries = 3',
    '',
    'const (',
    '\tStatusOK       = 200',
    '\tStatusNotFound = 404',
    ')',
    '',
    'var globalCounter int',
    '',
    '// User represents a system user.',
    'type User struct {',
    '\tID   int',
    '\tName string',
    '\tAge  int',
    '}',
    '',
    '// Repository defines the data access interface.',
    'type Repository interface {',
    '\tGetUser(ctx context.Context, id int) (*User, error)',
    '}',
    '',
    '// UserRepository implements Repository.',
    'type UserRepository struct {',
    '\tdb string',
    '}',
    '',
    '// NewUserRepository creates a new UserRepository.',
    'func NewUserRepository(db string) *UserRepository {',
    '\treturn &UserRepository{db: db}',
    '}',
    '',
    '// GetUser retrieves a user by ID.',
    'func (r *UserRepository) GetUser(ctx context.Context, id int) (*User, error) {',
    '\tif id <= 0 {',
    '\t\treturn nil, fmt.Errorf("invalid id: %d", id)',
    '\t}',
    '\tfor i := 0; i < MaxRetries; i++ {',
    '\t\tswitch id {',
    '\t\tcase 1:',
    '\t\t\treturn &User{ID: 1, Name: "Alice", Age: 30}, nil',
    '\t\tcase 2:',
    '\t\t\treturn &User{ID: 2, Name: "Bob", Age: 25}, nil',
    '\t\tdefault:',
    '\t\t\treturn nil, os.ErrNotExist',
    '\t\t}',
    '\t}',
    '\treturn nil, nil',
    '}',
    '',
    '// processData handles data with concurrency.',
    'func processData(items []string, timeout float64) {',
    '\tch := make(chan string, len(items))',
    '\tfor _, item := range items {',
    '\t\tgo func(s string) {',
    '\t\t\tdefer close(ch)',
    '\t\t\tch <- s',
    '\t\t}(item)',
    '\t}',
    '\tselect {',
    '\tcase result := <-ch:',
    '\t\tfmt.Println("got:", result)',
    '\tcase <-time.After(timeout):',
    '\t\tfmt.Println("timeout")',
    '\t}',
    '}',
    '',
].join('\n');

function findNodes(root: NormalizedNode, kind: string): NormalizedNode[] {
    const results: NormalizedNode[] = [];
    const stack: NormalizedNode[] = [root];
    while (stack.length > 0) {
        const node = stack.pop()!;
        if (node.kind === kind) results.push(node);
        for (const child of node.children ?? []) {
            stack.push(child);
        }
    }
    return results;
}

describe('Go Language Adapter NodeKind Mapping', () => {
    it('extracts all expected NodeKind categories and resolves adapter registration', () => {
        const adapter = new GoAdapter();
        const ast = adapter.parse(GO_FIXTURE, 'sample.go');

        expect(ast.root.kind).toBe(NodeKind.SourceFile);

        const funcs = findNodes(ast.root, NodeKind.Function);
        expect(funcs.length).toBeGreaterThanOrEqual(2);
        const funcNames = funcs.map((f) => f.name);
        expect(funcNames).toContain('NewUserRepository');
        expect(funcNames).toContain('processData');

        const methods = findNodes(ast.root, NodeKind.Method);
        expect(methods.length).toBeGreaterThanOrEqual(1);
        expect(methods[0].name).toBe('GetUser');
        expect(methods[0].functionLike).toBe(true);

        const structs = findNodes(ast.root, NodeKind.Struct);
        expect(structs.length).toBeGreaterThanOrEqual(2);
        const structNames = structs.map((s) => s.name);
        expect(structNames).toContain('User');
        expect(structNames).toContain('UserRepository');
        expect(structs[0].isClassDefining).toBe(true);

        const ifaces = findNodes(ast.root, NodeKind.Interface);
        expect(ifaces.length).toBeGreaterThanOrEqual(1);
        expect(ifaces[0].name).toBe('Repository');
        expect(ifaces[0].isClassDefining).toBe(true);

        const vars = findNodes(ast.root, NodeKind.Variable);
        expect(vars.some((v) => v.name === 'globalCounter')).toBe(true);

        const consts = findNodes(ast.root, NodeKind.Constant);
        expect(consts.length).toBeGreaterThanOrEqual(2);
        expect(consts.some((c) => c.name === 'MaxRetries')).toBe(true);
        expect(consts[0].isConstBound).toBe(true);

        const cfNodes = findNodes(ast.root, NodeKind.ControlFlow);
        expect(cfNodes.length).toBeGreaterThanOrEqual(4);
        expect(cfNodes.every((n) => (n.branchWeight ?? 0) >= 1)).toBe(true);

        const strings = findNodes(ast.root, NodeKind.StringLiteral);
        expect(strings.length).toBeGreaterThanOrEqual(3);
        expect(strings.every((s) => s.isString === true)).toBe(true);

        const numbers = findNodes(ast.root, NodeKind.NumericLiteral);
        expect(numbers.length).toBeGreaterThanOrEqual(3);
        expect(numbers.every((n) => n.isNumeric === true)).toBe(true);

        const fields = findNodes(ast.root, NodeKind.Field);
        expect(fields.length).toBeGreaterThanOrEqual(3);
        expect(fields.some((f) => f.name === 'ID' || f.name === 'Name' || f.name === 'Age')).toBe(
            true,
        );

        expect(findNodes(ast.root, NodeKind.Call).length).toBeGreaterThanOrEqual(3);

        const blocks = findNodes(ast.root, NodeKind.Block);
        expect(blocks.length).toBeGreaterThanOrEqual(5);
        expect(blocks.every((b) => b.increasesNesting === true)).toBe(true);

        expect(findNodes(ast.root, NodeKind.Literal).length).toBeGreaterThanOrEqual(1);

        expect(adapter.id).toBe('go');
        expect(adapter.extensions).toEqual(['.go']);
        expect(hasAdapterFor('foo.go')).toBe(true);
        expect(adapterFor('foo.go').id).toBe('go');
    });
});
