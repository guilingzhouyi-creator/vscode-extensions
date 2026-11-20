import { describe, expect, it } from 'vitest';
import { SemanticAdapterRegistry } from '../../../src/core/semantic/adapters/registry';
import { SemanticGraph } from '../../../src/core/semantic/semanticGraph';

const FILE = 'src/lib.rs';

describe('Rust semantic structure', () => {
    it('projects actual declarations and their multiline spans', async () => {
        const registry = new SemanticAdapterRegistry();
        const graph = new SemanticGraph();
        const source = [
            '/*',
            'fn hidden_by_comment() {}',
            '*/',
            'const EXAMPLE: &str = r#"',
            'fn hidden_by_string() {}',
            '"#;',
            '#[allow(dead_code)]',
            'pub(crate) async fn compute<T>(value: T) -> T',
            'where T: Copy,',
            '{',
            '    value',
            '}',
        ].join('\n');

        await expect(Promise.resolve(registry.extractFileToGraph(FILE, source, graph)))
            .resolves.toBe(true);
        const functions = graph.getNodesByFile(FILE).filter((node) => node.kind === 'function');
        expect(functions.map((node) => node.name)).toEqual(['compute']);
        expect(functions[0].location).toEqual({
            file: FILE,
            start: { line: 8, column: 1 },
            end: { line: 12, column: 2 },
        });
        expect(registry.getCapabilitiesForFile(FILE)?.graphExtraction).toBe('ast');
    });

    it('keeps associated declarations distinct and retains dependency identities', async () => {
        const registry = new SemanticAdapterRegistry();
        const graph = new SemanticGraph();
        const source = [
            'use crate::network::{self, Client as RpcClient};',
            'use std::io as sio;',
            'pub use crate::other::*;',
            'struct Model;',
            'impl Model { fn process(&self) {} }',
            'impl Runner for Model { fn process(&self) {} }',
            'trait Runner { fn process(&self); }',
            'mod nested { fn process() {} }',
        ].join('\n');

        await registry.extractFileToGraph(FILE, source, graph);
        const methods = graph.getNodesByFile(FILE).filter((node) => node.name === 'process');
        expect(methods.map((node) => node.location?.start.line)).toEqual([5, 6, 7, 8]);
        expect(new Set(methods.map((node) => node.id)).size).toBe(4);
        expect(graph.getAllEdges().map((edge) => edge.toNodeId).sort()).toEqual([
            'rust:crate::network#module',
            'rust:crate::other#module',
            'rust:std::io#module',
        ]);
    });

    it('rejects syntax errors without publishing partial declarations', async () => {
        const registry = new SemanticAdapterRegistry();
        const graph = new SemanticGraph();
        await registry.extractFileToGraph(FILE, 'fn established() {}', graph);
        const established = graph.toJSON();

        await expect(async () => registry.extractFileToGraph(FILE, 'pub fn broken(', graph))
            .rejects.toThrow('Rust syntax');
        expect(graph.toJSON()).toEqual(established);
    });
});
