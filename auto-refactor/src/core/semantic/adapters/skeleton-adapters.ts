/**
 * Module: Core Engine — Multi-Language Semantic Adapter Skeletons
 * File Path: src/core/semantic/adapters/skeleton-adapters.ts
 * Architecture Role: Provides lexical graph extraction for Go and GDScript.
 *   These approximate declarations do not establish compiler-validated AST coverage.
 * Dependencies & Triggers: Extends UnifiedLanguageAdapter from ./base.
 * Responsibilities: Parse declarations and dependencies for backend and game
 *   scripting languages.
 * Exit Semantics & Design Rationale: Standardized inductive regex parsers allow instant
 *   graph generation without requiring platform-native compiler toolchains.
 */

import { getMaskedSource } from '../../policy/source-mask';
import type { SemanticGraph } from '../semanticGraph';
import { UnifiedLanguageAdapter } from './base';
import { buildCanonicalSymbolId, normalizeCanonicalPath } from './path-utils';

export { RustSemanticAdapter } from './rust-semantic-adapter';

export { GoSemanticAdapter } from './go-semantic-adapter';

const GDSCRIPT_FUNCTION =
    /^(?:@\w+(?:\([^()]*\))?\s+)*(?:static\s+)?func\s+(\w+)\s*\(([^)]*)\)/;

/**
 * Semantic adapter for Godot GDScript language source files (.gd).
 */
export class GDScriptSemanticAdapter extends UnifiedLanguageAdapter {
    public readonly language = 'gdscript';
    public override readonly version = '2';
    public override readonly graphExtraction = 'lexical';
    public readonly fileExtensions = ['.gd'];

    public extractToGraph(filePath: string, content: string, graph: SemanticGraph): void {
        const canonicalFile = normalizeCanonicalPath(filePath);
        const { raw: lines, masked } = getMaskedSource(content, this.language);
        const moduleNode = this.createModuleNode(canonicalFile, lines.length);
        graph.addNode(moduleNode);

        for (let i = 0; i < lines.length; i++) {
            const lineNum = i + 1;
            const trimmed = masked[i].trim();

            // Match 'extends Node' or 'extends "res://..."'
            const extendsMatch = /^extends\b/.test(trimmed)
                ? /^extends\s+([A-Za-z0-9_]+|"res:\/\/[^"]+")/.exec(lines[i].trim())
                : null;
            if (extendsMatch) {
                const baseId = buildCanonicalSymbolId(
                    this.language,
                    canonicalFile,
                    extendsMatch[1],
                );
                graph.addEdge({
                    id: `inherits:${moduleNode.id}->${baseId}`,
                    fromNodeId: moduleNode.id,
                    toNodeId: baseId,
                    kind: 'inherits',
                });
                continue;
            }

            // Match 'func _ready():' or 'func custom_logic(val: int):'
            const funcMatch = GDSCRIPT_FUNCTION.exec(trimmed);
            if (funcMatch) {
                const fnName = funcMatch[1];
                const params = funcMatch[2]
                    ? funcMatch[2].split(',').filter((paramStr) => paramStr.trim().length > 0)
                    : [];
                const node = this.createFunctionNode(
                    canonicalFile,
                    fnName,
                    fnName,
                    {
                        file: canonicalFile,
                        start: { line: lineNum, column: 1 },
                        end: { line: lineNum, column: 1 },
                    },
                    { visibility: fnName.startsWith('_') ? 'private' : 'public' },
                    { parameterCount: params.length },
                );
                graph.addNode(node);
            }
        }
    }
}
