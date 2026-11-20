import { describe, expect, it } from 'vitest';
import { SemanticAdapterRegistry } from '../../../src/core/semantic/adapters/registry';
import { SemanticGraph } from '../../../src/core/semantic/semanticGraph';

describe('lexical semantic structure', () => {
    it('projects Go grouped imports and multiline method receivers', async () => {
        const registry = new SemanticAdapterRegistry();
        const graph = new SemanticGraph();
        const file = 'example.go';
        const source = [
            'package example',
            'import (',
            '    stdfmt "fmt"',
            '    "io"',
            ')',
            'type Receiver struct{}',
            '/*',
            'func Hidden() {}',
            '*/',
            'func (',
            '    r *Receiver,',
            ') Run(w io.Writer) { stdfmt.Fprint(w, "ready") }',
        ].join('\n');
        await registry.extractFileToGraph(file, source, graph);
        expect(graph.getNodesByFile(file).filter((node) => node.kind === 'function')
            .map((node) => [node.name, node.location?.start.line])).toEqual([['Run', 10]]);
        expect(graph.getAllEdges().map((edge) => edge.toNodeId).sort())
            .toEqual(['go:fmt#module', 'go:io#module']);
        expect(registry.getCapabilitiesForFile(file)?.graphExtraction).toBe('lexical');
    });

    it('projects GDScript functions following an annotation on the same line', async () => {
        const registry = new SemanticAdapterRegistry();
        const graph = new SemanticGraph();
        const file = 'example.gd';
        const source = 'extends Node\n\n@rpc("any_peer") func sync_state() -> void:\n    pass\n';
        await registry.extractFileToGraph(file, source, graph);
        expect(graph.getNodesByFile(file).filter((node) => node.kind === 'function')
            .map((node) => [node.name, node.location?.start.line])).toEqual([['sync_state', 3]]);
        expect(graph.getAllEdges().some((edge) => edge.kind === 'inherits')).toBe(true);
        expect(registry.getCapabilitiesForFile(file)?.graphExtraction).toBe('lexical');
    });
});
