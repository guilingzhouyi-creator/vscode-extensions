/**
 * Module: Core Engine — Rust semantic adapter
 * File Path: src/core/semantic/adapters/rust-semantic-adapter.ts
 * Architecture Role: Projects source-local Rust declarations into the semantic graph.
 * Dependencies & Triggers: The semantic registry invokes the shared Rust CST parser for .rs files.
 * Responsibilities: Capture scoped declarations, source spans, and syntactic dependencies.
 * Exit Semantics & Design Rationale: Reject recovered syntax before publishing any graph facts.
 *     This projection does not perform Cargo or macro resolution.
 */

import { parseRustSyntax } from '../../ast/rust-syntax-parser';
import type { TreeSitterNode } from '../../ast/tree-sitter-types';
import type { SemanticGraph } from '../semanticGraph';
import type { NodeLocation } from '../types';
import { UnifiedLanguageAdapter } from './base';
import { buildCanonicalSymbolId, normalizeCanonicalPath } from './path-utils';

const TYPE_ITEMS = new Set(['struct_item', 'enum_item', 'trait_item', 'union_item', 'type_item']);
const DECLARATION_LIST = 'declaration_list';
const FUNCTION_ITEM = 'function_item';
const FUNCTION_SIGNATURE = 'function_signature_item';
const FUNCTION_MODIFIERS = 'function_modifiers';
const USE_DECLARATION = 'use_declaration';
const IMPL_ITEM = 'impl_item';

interface Projection {
    readonly file: string;
    readonly graph: SemanticGraph;
    readonly moduleId: string;
}

/**
 * Convert a concrete span to one-based graph coordinates.
 * @param file - Canonical source path.
 * @param node - Declaration syntax node.
 * @returns The declaration's full source span.
 */
function getDeclarationLocation(file: string, node: TreeSitterNode): NodeLocation {
    return {
        file,
        start: { line: node.startPosition.row + 1, column: node.startPosition.column + 1 },
        end: { line: node.endPosition.row + 1, column: node.endPosition.column + 1 },
    };
}

/**
 * Find the syntactic import target while preserving the established grouped-module identity.
 * @param node - Use declaration syntax node.
 * @returns The written dependency path, or undefined for an unscoped group.
 */
function getImportPath(node: TreeSitterNode): string | undefined {
    const argument = node.childForFieldName?.('argument');
    switch (argument?.type) {
        case 'scoped_use_list':
        case 'use_as_clause':
            return argument.childForFieldName?.('path')?.text;
        case 'use_wildcard':
            return argument.namedChildren?.[0]?.text;
        case 'use_list':
            return undefined;
        default:
            return argument?.text;
    }
}

/**
 * Describe an impl scope using both written types when it implements a trait.
 * @param node - Impl syntax node.
 * @returns Scoped identity for declarations in the implementation.
 */
function getImplementationScope(node: TreeSitterNode): string | undefined {
    const type = node.childForFieldName?.('type')?.text;
    const trait = node.childForFieldName?.('trait')?.text;
    return type && trait ? `<${type} as ${trait}>` : type;
}

/** Semantic adapter for Rust source files. */
export class RustSemanticAdapter extends UnifiedLanguageAdapter {
    public readonly language = 'rust';
    public override readonly version = '2';
    public override readonly graphExtraction = 'ast';
    public readonly fileExtensions = ['.rs'];

    /**
     * Extract source-local facts from a clean Rust syntax tree.
     * @param filePath - Source path used for IDs and locations.
     * @param content - Fixed Rust source bytes decoded as text.
     * @param graph - Destination graph.
     */
    public extractToGraph(filePath: string, content: string, graph: SemanticGraph): void {
        const { rootNode } = parseRustSyntax(content);
        if (rootNode.hasError) throw new Error('Rust syntax errors prevent semantic extraction');
        const file = normalizeCanonicalPath(filePath);
        const module = this.createModuleNode(file, rootNode.endPosition.row + 1);
        graph.addNode(module);
        this.projectDeclarations({ file, graph, moduleId: module.id }, rootNode, '');
    }

    /**
     * Walk the declaration scopes and skip expression bodies.
     * @param projection - Source and destination for the current file.
     * @param container - Root or named declaration list.
     * @param prefix - Qualified declaration prefix.
     */
    private projectDeclarations(
        projection: Projection,
        container: TreeSitterNode,
        prefix: string,
    ): void {
        for (const item of container.namedChildren ?? []) {
            this.projectItem(projection, item, prefix);
        }
    }

    /**
     * Add one declaration or dependency and descend into its named declaration list.
     * @param projection - Source and destination for the current file.
     * @param item - Concrete syntax item.
     * @param prefix - Qualified declaration prefix.
     */
    private projectItem(projection: Projection, item: TreeSitterNode, prefix: string): void {
        if (item.type === USE_DECLARATION) {
            const path = getImportPath(item);
            if (path) {
                const target = buildCanonicalSymbolId(this.language, path, 'module');
                projection.graph.addEdge(this.createDependencyEdge(projection.moduleId, target));
            }
            return;
        }
        const name =
            item.type === IMPL_ITEM
                ? getImplementationScope(item)
                : item.childForFieldName?.('name')?.text;
        if (!name) return;

        const symbol = prefix + name;
        this.addDeclaration(projection, item, symbol, name);
        const body = item.childForFieldName?.('body');
        if (body?.type === DECLARATION_LIST) {
            this.projectDeclarations(projection, body, `${symbol}.`);
        }
    }

    /**
     * Project recognized type and function declarations without traversing their expressions.
     * @param projection - Source and destination for the current file.
     * @param item - Declaration syntax node.
     * @param symbol - Scope-qualified symbol path.
     * @param name - Unqualified name for presentation.
     */
    private addDeclaration(
        projection: Projection,
        item: TreeSitterNode,
        symbol: string,
        name: string,
    ): void {
        const { file, graph } = projection;
        if (item.type === FUNCTION_ITEM || item.type === FUNCTION_SIGNATURE) {
            const modifiers = item.namedChildren?.find(
                (child) => child.type === FUNCTION_MODIFIERS,
            );
            const isAsync = modifiers?.children?.some((child) => child.type === 'async') ?? false;
            const location = getDeclarationLocation(file, item);
            graph.addNode(this.createFunctionNode(file, symbol, name, location, { isAsync }));
        } else if (TYPE_ITEMS.has(item.type)) {
            const type = this.createTypeNode(file, symbol, getDeclarationLocation(file, item));
            graph.addNode({ ...type, name });
        }
    }
}
