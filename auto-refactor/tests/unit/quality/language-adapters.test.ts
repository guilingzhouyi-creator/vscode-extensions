/**
 * Module: Unit Test — Multi-Language Semantic Adapters & AST Graph Bridge
 * File Path: tests/unit/quality/language-adapters.test.ts
 * Architecture Role: Verifies canonical path normalization, symbol ID building, multi-language
 *   adapter routing (TS, Python, Rust, Go, GDScript), TS/Python AST extraction into
 *   SemanticGraph, cross-language metrics, and forward impact slicing.
 * Dependencies & Triggers: Consumes vitest and src/core/semantic modules; executed via
 *   `vitest run` or `npm run validate-language-adapters`.
 * Responsibilities:
 *   1. Assert `normalizeCanonicalPath` and `buildCanonicalSymbolId`;
 *   2. Assert `defaultSemanticAdapterRegistry` routing for TS, Python, Rust, Go, and GDScript;
 *   3. Assert TypeScript & Python joint extraction (modules, imports, classes, inheritance,
 *      async methods, parameter counts, call edges), graph metrics, and forward impact slicing.
 * Exit Semantics & Design Rationale: Pure in-memory AST parsing and graph construction tests.
 */

import { describe, expect, it } from 'vitest';
import {
    buildCanonicalSymbolId,
    normalizeCanonicalPath,
} from '../../../src/core/semantic/adapters/path-utils';
import { defaultSemanticAdapterRegistry } from '../../../src/core/semantic/adapters/registry';
import { SemanticGraph } from '../../../src/core/semantic/semanticGraph';

const TS_SAMPLE_FILE = 'src/service/userService.ts';
const TS_SAMPLE_CODE = `
import { Database } from './database';

export class UserService {
    async findUser(id: string): Promise<User> {
        validateId(id);
        return Database.query(id);
    }
}

export async function validateId(id: string): Promise<boolean> {
    return id.length > 0;
}
`;

const PY_SAMPLE_FILE = 'controllers/auth.py';
const PY_SAMPLE_CODE = `
import os
from auth.token import verify_token

class BaseController:
    pass

class AuthController(BaseController):
    async def handle_login(self, username, password):
        verify_token(username)
        return True

def standalone_helper(x, y, z):
    return x + y + z
`;

function assertTypeScriptGraphTopology(graph: SemanticGraph): string {
    const tsModuleId = 'typescript:src/service/userService.ts#module';
    const tsModuleNode = graph.getNode(tsModuleId);
    expect(tsModuleNode).toBeDefined();
    expect(tsModuleNode?.kind).toBe('module');

    const tsOutEdges = graph.getOutgoingEdges(tsModuleId, 'depends_on');
    expect(tsOutEdges.some((edge) => edge.toNodeId.includes('database'))).toBe(true);

    const classNode = graph.getNode('typescript:src/service/userService.ts#UserService');
    expect(classNode).toBeDefined();
    expect(classNode?.kind).toBe('type');

    const methodId = 'typescript:src/service/userService.ts#UserService.findUser';
    const methodNode = graph.getNode(methodId);
    expect(methodNode).toBeDefined();
    expect(methodNode?.kind).toBe('function');
    expect(methodNode?.attributes?.isAsync).toBe(true);
    expect(methodNode?.metrics?.parameterCount).toBe(1);

    const findUserCalls = graph.getOutgoingEdges(methodId, 'calls');
    expect(findUserCalls.some((edge) => edge.toNodeId.includes('validateId'))).toBe(true);
    return methodId;
}

function assertPythonGraphTopology(graph: SemanticGraph): void {
    const pyModuleId = 'python:controllers/auth.py#module';
    const pyModuleNode = graph.getNode(pyModuleId);
    expect(pyModuleNode).toBeDefined();

    const pyDepEdges = graph.getOutgoingEdges(pyModuleId, 'depends_on');
    expect(pyDepEdges.some((edge) => edge.toNodeId.includes('auth.token'))).toBe(true);

    const authCtrlId = 'python:controllers/auth.py#AuthController';
    const authCtrlNode = graph.getNode(authCtrlId);
    expect(authCtrlNode).toBeDefined();
    const inheritEdges = graph.getOutgoingEdges(authCtrlId, 'inherits');
    expect(inheritEdges.some((edge) => edge.toNodeId.includes('BaseController'))).toBe(true);

    const pyMethodId = 'python:controllers/auth.py#AuthController.handle_login';
    const pyMethodNode = graph.getNode(pyMethodId);
    expect(pyMethodNode).toBeDefined();
    expect(pyMethodNode?.attributes?.isAsync).toBe(true);
    expect(pyMethodNode?.metrics?.parameterCount).toBe(3);

    const pyMethodCalls = graph.getOutgoingEdges(pyMethodId, 'calls');
    expect(pyMethodCalls.some((edge) => edge.toNodeId.includes('verify_token'))).toBe(true);
}

describe('SemanticAdapterRegistry Path & Routing', () => {
    it('normalizes Windows paths and constructs canonical symbol IDs', () => {
        const winPath = ['C:', 'Project', 'src', 'service', 'authService.ts'].join('\\');
        const posixPath = ['c:', 'Project', 'src', 'service', 'authService.ts'].join('/');
        const canonicalPath = normalizeCanonicalPath(winPath);
        expect(canonicalPath).toBe(posixPath);

        const symbolId = buildCanonicalSymbolId(
            'TypeScript',
            './src//utils/math.ts',
            'Calculator.add',
        );
        expect(symbolId).toBe('typescript:src/utils/math.ts#Calculator.add');
    });

    it('routes TS, Python, Rust, Go, and GDScript extensions via defaultSemanticAdapterRegistry', () => {
        const languages = defaultSemanticAdapterRegistry.getSupportedLanguages();
        expect(languages).toContain('typescript');
        expect(languages).toContain('python');
        expect(languages).toContain('rust');
        expect(languages).toContain('go');
        expect(languages).toContain('gdscript');

        expect(defaultSemanticAdapterRegistry.getAdapterForFile('src/index.ts')?.language).toBe(
            'typescript',
        );
        expect(defaultSemanticAdapterRegistry.getAdapterForFile('scripts/train.py')?.language).toBe(
            'python',
        );
        expect(defaultSemanticAdapterRegistry.getAdapterForFile('core/lib.rs')?.language).toBe(
            'rust',
        );
        expect(defaultSemanticAdapterRegistry.getAdapterForFile('pkg/server.go')?.language).toBe(
            'go',
        );
        expect(defaultSemanticAdapterRegistry.getAdapterForFile('scenes/player.gd')?.language).toBe(
            'gdscript',
        );
    });
});

describe('Multi-Language AST Graph Extraction & Slicing', () => {
    it('extracts joint TS and Python AST topology into SemanticGraph with metrics and forward slice', async () => {
        const graph = new SemanticGraph();

        const extractedTs = await defaultSemanticAdapterRegistry.extractFileToGraph(
            TS_SAMPLE_FILE,
            TS_SAMPLE_CODE,
            graph,
        );
        expect(extractedTs).toBe(true);
        const tsEntryMethodId = assertTypeScriptGraphTopology(graph);

        const extractedPy = await defaultSemanticAdapterRegistry.extractFileToGraph(
            PY_SAMPLE_FILE,
            PY_SAMPLE_CODE,
            graph,
        );
        expect(extractedPy).toBe(true);
        assertPythonGraphTopology(graph);

        const metrics = graph.computeMetrics();
        expect(metrics.nodeCount).toBeGreaterThanOrEqual(7);
        expect(metrics.edgeCount).toBeGreaterThanOrEqual(5);
        expect(metrics.cycleCount).toBe(0);
        expect(metrics.density).toBeGreaterThan(0);

        const slice = graph.getSlice(tsEntryMethodId, 2, 'forward');
        expect(slice.nodes.length).toBeGreaterThanOrEqual(2);
    });
});
