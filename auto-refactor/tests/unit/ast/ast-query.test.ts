import { describe, expect, it } from 'vitest';
import {
    collectCalls,
    collectSubtreeNames,
    computeSubtreeDepth,
    findFirst,
    findNodesByKind,
    walkNormalizedTree,
} from '../../../src/core/ast/ast-query';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';

const tree: NormalizedNode = {
    kind: NodeKind.SourceFile,
    name: 'root',
    children: [
        {
            kind: NodeKind.Function,
            name: 'main',
            children: [
                { kind: NodeKind.Call, name: 'print' },
                {
                    kind: NodeKind.ControlFlow,
                    name: 'if',
                    children: [{ kind: NodeKind.Call, name: 'log' }],
                },
            ],
        },
        { kind: NodeKind.Variable, name: 'count' },
    ],
};

describe('normalized AST queries', () => {
    it('visits nodes in preorder with their depth', () => {
        const visited: Array<{ name: NormalizedNode['name']; depth: number }> = [];
        walkNormalizedTree(tree, (node, depth) => {
            visited.push({ name: node.name, depth });
        });
        expect(visited).toEqual([
            { name: 'root', depth: 0 },
            { name: 'main', depth: 1 },
            { name: 'print', depth: 2 },
            { name: 'if', depth: 2 },
            { name: 'log', depth: 3 },
            { name: 'count', depth: 1 },
        ]);
    });

    it('prunes only the subtree rejected by the visitor', () => {
        const visited: Array<NormalizedNode['name']> = [];
        walkNormalizedTree(tree, (node) => {
            visited.push(node.name);
            return node.name !== 'main';
        });
        expect(visited).toEqual(['root', 'main', 'count']);
    });

    it('selects calls and variables in traversal order', () => {
        expect(collectCalls(tree).map((node) => node.name)).toEqual(['print', 'log']);
        expect(collectCalls(tree, 'log').map((node) => node.name)).toEqual(['log']);
        expect(findFirst(tree, (node) => node.kind === NodeKind.Call)?.name).toBe('print');
        expect(findNodesByKind(tree, NodeKind.Variable).map((node) => node.name)).toEqual([
            'count',
        ]);
    });

    it('computes subtree depth and harvests names', () => {
        expect(computeSubtreeDepth(tree)).toBe(3);
        expect(collectSubtreeNames(tree)).toEqual(
            expect.arrayContaining(['main', 'print', 'log', 'count']),
        );
    });

    it('handles a tree nested 500 levels deep', () => {
        const root: NormalizedNode = { kind: NodeKind.Block, name: 'deep_0' };
        let current = root;
        for (let depth = 1; depth <= 500; depth++) {
            const child: NormalizedNode = { kind: NodeKind.Block, name: `deep_${depth}` };
            current.children = [child];
            current = child;
        }
        expect(computeSubtreeDepth(root)).toBe(500);
    });
});
