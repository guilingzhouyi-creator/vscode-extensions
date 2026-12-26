/**
 * Module: Unit Test — Data Flow Graph and Growth Detection
 * File Path: tests/unit/intelligence/data-flow.test.ts
 * Architecture Role: Verifies the public data-flow API on deterministic source fixtures.
 * Dependencies & Triggers: Vitest imports `src/api`.
 * Responsibilities: Check lifecycle traversal and unbounded collection-growth evidence.
 * Exit Semantics & Design Rationale: Explicit guard cases distinguish real bounds from prose.
 */

import { expect, test } from 'vitest';
import { DataFlowGraph, detectUnboundedGrowth, type DataFlowNode } from '../../../src/api';

test('traverses all seven lifecycle stages and reports the end-to-end pipeline', () => {
    const graph = new DataFlowGraph();
    const nodes: Pick<DataFlowNode, 'id' | 'name' | 'stage' | 'lifetime'>[] = [
        { id: 'n1', name: 'HttpRequestInput', stage: 'Source', lifetime: 'ephemeral' },
        { id: 'n2', name: 'validateRequest', stage: 'Validation', lifetime: 'scoped' },
        { id: 'n3', name: 'normalizePayload', stage: 'Transformation', lifetime: 'scoped' },
        { id: 'n4', name: 'saveRecord', stage: 'Storage', lifetime: 'persistent' },
        { id: 'n5', name: 'eventBus.emit', stage: 'Bus', lifetime: 'scoped' },
        { id: 'n6', name: 'auditHandler', stage: 'Consumer', lifetime: 'scoped' },
        { id: 'n7', name: 'externalLog', stage: 'SideEffect', lifetime: 'ephemeral' },
    ];
    for (const node of nodes) {
        graph.addNode({ ...node, filePath: 'src/pipeline/order.ts', ownership: 'order.domain' });
    }
    graph.addEdge({ from: 'n1', to: 'n2', transferType: 'direct' });
    graph.addEdge({ from: 'n2', to: 'n3', transferType: 'direct' });
    graph.addEdge({ from: 'n3', to: 'n4', transferType: 'storage' });
    graph.addEdge({ from: 'n4', to: 'n5', transferType: 'event' });
    graph.addEdge({ from: 'n5', to: 'n6', transferType: 'async' });
    graph.addEdge({ from: 'n6', to: 'n7', transferType: 'direct' });

    expect(graph.computeLifecycleTrace('n1')).toEqual(nodes.map((node) => node.stage));
    expect(graph.findPipelines()).toMatchObject([
        { startNode: { id: 'n1' }, endNode: { id: 'n7' } },
    ]);
    expect(graph.stats()).toMatchObject({
        totalNodes: 7,
        totalEdges: 6,
        stageDistribution: { Source: 1, SideEffect: 1 },
    });
});

test.each([
    {
        kind: 'timer',
        complexity: 'O(t)',
        lines: [
            'const eventHistory = [];',
            'setInterval(() => {',
            '  const event = fetchEvent();',
            '  eventHistory.push(event);',
            '}, 1000);',
        ],
    },
    {
        kind: 'input loop',
        complexity: 'O(n)',
        lines: [
            'const entityCache = new Map();',
            'function ingestStream(items) {',
            '  for (const item of items) {',
            '    entityCache.set(item.id, item);',
            '  }',
            '}',
        ],
    },
])('reports $complexity growth in a $kind with runtime evidence', ({ complexity, lines }) => {
    const issues = detectUnboundedGrowth('src/collection.ts', lines.join('\n'));
    expect(issues).toMatchObject([
        {
            rule: 'PRF-LEAK-001',
            detail: { complexity },
            evidence: { requiresRuntime: true },
            message: expect.stringContaining(`${complexity} unbounded memory growth`),
        },
    ]);
});

test.each([
    {
        reason: 'explicit capacity bound',
        count: 0,
        lines: [
            'const samples = [];',
            'setInterval(() => {',
            '  samples.push(Math.random());',
            '  if (samples.length > 100) samples.shift();',
            '}, 1000);',
        ],
    },
    {
        reason: 'ring-buffer name without a bound',
        count: 1,
        lines: [
            'const ringBuffer = [];',
            'setInterval(() => {',
            '  ringBuffer.push(1);',
            '}, 1000);',
        ],
    },
    {
        reason: 'prose mentioning a limit',
        count: 1,
        lines: [
            'const cache = [];',
            'setInterval(() => {',
            '  cache.push(1);',
            '}, 1000);',
            '// TODO: consider a limit later',
        ],
    },
    {
        reason: 'closing brace inside a string',
        count: 1,
        lines: [
            'const items = [];',
            'setInterval(() => {',
            "  console.log('}');",
            '  items.push(1);',
            '}, 10);',
        ],
    },
    {
        reason: 'class field growing with input',
        count: 1,
        lines: [
            'class Cache {',
            '  private entries: string[] = [];',
            '  ingest(items: string[]): void {',
            '    for (const item of items) {',
            '      this.entries.push(item);',
            '    }',
            '  }',
            '}',
        ],
    },
])('emits $count growth findings for $reason', ({ lines, count }) => {
    expect(detectUnboundedGrowth('src/collection.ts', lines.join('\n'))).toHaveLength(count);
});

test('keeps a one-line timer scope from leaking into the following statement', () => {
    const content = [
        'const TICK_MS = 250;',
        'const items = [];',
        'setInterval(() => { items.push(1); }, TICK_MS);',
        'items.push(2);',
    ].join('\n');
    expect(detectUnboundedGrowth('src/timer.ts', content)).toMatchObject([
        { location: { start: { line: 3 } } },
    ]);
});
