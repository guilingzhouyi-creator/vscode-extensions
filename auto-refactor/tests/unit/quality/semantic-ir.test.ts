/**
 * Module: Unit Test — Unified Semantic IR & Graph Engine
 * File Path: tests/unit/quality/semantic-ir.test.ts
 * Architecture Role: Validates the language-agnostic SemanticNode, SemanticEdge, and
 *   SemanticGraph topology engine across indexing, bidirectional queries, subgraph slicing,
 *   cycle detection, topological sorting, and JSON roundtrip serialization.
 * Dependencies & Triggers: Consumes vitest and SemanticGraph; executed via `vitest run`
 *   or `npm run validate-semantic-ir`.
 * Responsibilities: Verify multi-language IR abstraction and graph algorithms.
 * Exit Semantics & Design Rationale: Pure in-memory graph unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { SemanticGraph } from '../../../src/core/semantic/semanticGraph';
import type { SemanticNode } from '../../../src/core/semantic/types';

function createFixtureNodes(): {
    tsNode: SemanticNode;
    pyNode: SemanticNode;
    dbNode: SemanticNode;
} {
    const tsNode: SemanticNode = {
        id: 'typescript:src/service/auth.ts#login',
        language: 'typescript',
        kind: 'function',
        name: 'login',
        scope: 'AuthService',
        location: {
            file: 'src/service/auth.ts',
            start: { line: 10, column: 5 },
            end: { line: 30, column: 6 },
        },
        attributes: {
            visibility: 'public',
            isAsync: true,
            isPure: false,
            returnType: 'Promise<UserSession>',
        },
        metrics: {
            cyclomaticComplexity: 4,
            nestingDepth: 2,
            lineCount: 20,
            parameterCount: 2,
        },
    };

    const pyNode: SemanticNode = {
        id: 'python:backend/auth/crypto.py#verify_hash',
        language: 'python',
        kind: 'function',
        name: 'verify_hash',
        location: {
            file: 'backend/auth/crypto.py',
            start: { line: 15, column: 1 },
            end: { line: 25, column: 18 },
        },
        attributes: {
            visibility: 'public',
            isAsync: false,
            isPure: true,
            returnType: 'bool',
        },
        metrics: {
            cyclomaticComplexity: 2,
            nestingDepth: 1,
            lineCount: 10,
            parameterCount: 2,
        },
    };

    const dbNode: SemanticNode = {
        id: 'sql:schema/users.sql#table_users',
        language: 'sql',
        kind: 'database_operation',
        name: 'users_table',
        location: {
            file: 'schema/users.sql',
            start: { line: 1, column: 1 },
            end: { line: 12, column: 2 },
        },
        attributes: {
            isExported: true,
        },
    };

    return { tsNode, pyNode, dbNode };
}

function buildConnectedGraph(): {
    graph: SemanticGraph;
    tsNode: SemanticNode;
    pyNode: SemanticNode;
    dbNode: SemanticNode;
} {
    const graph = new SemanticGraph();
    const { tsNode, pyNode, dbNode } = createFixtureNodes();

    graph.addNode(tsNode).addNode(pyNode).addNode(dbNode);
    graph.addEdge({
        id: 'edge:auth-to-crypto',
        fromNodeId: tsNode.id,
        toNodeId: pyNode.id,
        kind: 'calls',
        weight: 1,
        context: { inTryCatch: true },
    });
    graph.addEdge({
        id: 'edge:crypto-to-db',
        fromNodeId: pyNode.id,
        toNodeId: dbNode.id,
        kind: 'reads',
        weight: 1,
    });

    return { graph, tsNode, pyNode, dbNode };
}

describe('Unified Semantic IR & Graph Engine', () => {
    it('indexes multi-language nodes, bidirectional edges, DAG order, and directional slices', () => {
        const { graph, tsNode, pyNode, dbNode } = buildConnectedGraph();

        expect(graph.getAllNodes()).toHaveLength(3);
        expect(graph.hasNode(tsNode.id)).toBe(true);
        expect(graph.getNode(pyNode.id)?.language).toBe('python');

        expect(graph.getAllEdges()).toHaveLength(2);
        expect(graph.getOutgoingEdges(tsNode.id)).toHaveLength(1);
        expect(graph.getOutgoingEdges(tsNode.id, 'calls')[0].toNodeId).toBe(pyNode.id);
        expect(graph.getIncomingEdges(pyNode.id)).toHaveLength(1);
        expect(graph.getIncomingEdges(dbNode.id, 'reads')).toHaveLength(1);

        const topoOrder = graph.getTopologicalSort();
        expect(topoOrder).not.toBeNull();
        expect(topoOrder).toHaveLength(3);
        expect(topoOrder![0]).toBe(tsNode.id);
        expect(topoOrder![2]).toBe(dbNode.id);

        const forwardSlice = graph.getSlice(tsNode.id, 2, 'forward');
        expect(forwardSlice.nodes).toHaveLength(3);
        expect(forwardSlice.edges).toHaveLength(2);

        const shallowSlice = graph.getSlice(tsNode.id, 1, 'forward');
        expect(shallowSlice.nodes).toHaveLength(2);

        const backwardSlice = graph.getSlice(dbNode.id, 2, 'backward');
        expect(backwardSlice.nodes).toHaveLength(3);
    });

    it('detects cycles, computes whole-graph metrics, and roundtrips JSON serialization', () => {
        const { graph, tsNode, dbNode } = buildConnectedGraph();

        graph.addEdge({
            id: 'edge:db-cycle-ts',
            fromNodeId: dbNode.id,
            toNodeId: tsNode.id,
            kind: 'depends_on',
        });

        const cycles = graph.findCycles();
        expect(cycles).toHaveLength(1);
        expect(cycles[0][0]).toBe(tsNode.id);
        expect(cycles[0][cycles[0].length - 1]).toBe(tsNode.id);
        expect(graph.getTopologicalSort()).toBeNull();

        const metrics = graph.computeMetrics();
        expect(metrics.nodeCount).toBe(3);
        expect(metrics.edgeCount).toBe(3);
        expect(metrics.cycleCount).toBe(1);
        expect(metrics.componentCount).toBe(1);
        expect(metrics.density).toBe(0.5);

        const serialized = graph.toJSON();
        const restoredGraph = SemanticGraph.fromJSON(serialized);
        expect(restoredGraph.getAllNodes()).toHaveLength(3);
        expect(restoredGraph.getAllEdges()).toHaveLength(3);
        expect(restoredGraph.findCycles()).toHaveLength(1);
    });
});
