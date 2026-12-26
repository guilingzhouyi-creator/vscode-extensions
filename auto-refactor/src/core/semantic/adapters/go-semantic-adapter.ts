/**
 * Module: Core Engine — Go semantic adapter
 * File Path: src/core/semantic/adapters/go-semantic-adapter.ts
 * Architecture Role: Projects lexical Go declarations and imports into the semantic graph.
 * Dependencies & Triggers: Semantic registry dispatches Go files through the shared source masker.
 * Responsibilities: Preserve declaration offsets and collect explicit import targets.
 * Exit Semantics & Design Rationale: Reports lexical observations with no type resolution.
 */

import { getMaskedSource } from '../../policy/source-mask';
import type { SemanticGraph } from '../semanticGraph';
import type { NodeLocation } from '../types';
import { UnifiedLanguageAdapter } from './base';
import { buildCanonicalSymbolId, normalizeCanonicalPath } from './path-utils';

const GROUP_START = /^import\s*\(/;
const GROUP_END = /\)/;
const IMPORT_DECLARATION = /^import\b/;
const IMPORT_TOKEN = /\/\*[\s\S]*?\*\/|\/\/[^\r\n]*|"([^"\r\n]*)"|`([^`\r\n]*)`/g;
const TYPE_DECLARATION = /^type\s+(\w+)\s+(?:struct|interface)\b/;
const FUNCTION_DECLARATION = /^func\b/;

/** Semantic adapter for Go source files. */
export class GoSemanticAdapter extends UnifiedLanguageAdapter {
    public readonly language = 'go';
    public override readonly version = '2';
    public override readonly graphExtraction = 'lexical';
    public readonly fileExtensions = ['.go'];

    /**
     * Project explicit imports and declarations after masking comments and literals.
     * @param filePath - Source path used for graph identity.
     * @param content - Source text.
     * @param graph - Destination graph.
     */
    public extractToGraph(filePath: string, content: string, graph: SemanticGraph): void {
        const file = normalizeCanonicalPath(filePath);
        const { raw, masked } = getMaskedSource(content, this.language);
        const module = this.createModuleNode(file, raw.length);
        graph.addNode(module);
        this.addImports(raw, masked, graph, module.id);
        this.addDeclarations(masked, graph, file);
    }

    /**
     * Find import groups in masked code and read their quoted targets from the original text.
     * @param raw - Original source lines.
     * @param masked - Source lines with comments and literals blanked.
     * @param graph - Destination graph.
     * @param moduleId - Importing module identity.
     */
    private addImports(
        raw: string[],
        masked: string[],
        graph: SemanticGraph,
        moduleId: string,
    ): void {
        for (let index = 0; index < masked.length; index++) {
            const line = masked[index].trimStart();
            if (!IMPORT_DECLARATION.test(line)) continue;
            const start = index;
            if (GROUP_START.test(line)) {
                while (index < masked.length && !GROUP_END.test(masked[index])) index++;
                if (index === masked.length) break;
            }
            const column = masked[start].length - masked[start].trimStart().length;
            const text = raw
                .slice(start, index + 1)
                .join('\n')
                .slice(column);
            for (const token of text.matchAll(IMPORT_TOKEN)) {
                const target = token[1] ?? token[2];
                if (target) {
                    const id = buildCanonicalSymbolId(this.language, target, 'module');
                    graph.addEdge(this.createDependencyEdge(moduleId, id));
                }
            }
        }
    }

    /**
     * Project declaration headers from the masked text at their starting offsets.
     * @param lines - Masked source lines.
     * @param graph - Destination graph.
     * @param file - Canonical source path.
     */
    private addDeclarations(lines: string[], graph: SemanticGraph, file: string): void {
        const source = lines.join('\n');
        const header = /func[ \t]+(?:\([^)]+\)[ \t]+)?(\w+)(?:\[[^\]]*\])?\s*\(/y;
        let offset = 0;
        for (let index = 0; index < lines.length; index++) {
            const raw = lines[index];
            const line = raw.trimStart();
            const indentation = raw.length - line.length;
            header.lastIndex = offset + indentation;
            offset += raw.length + 1;
            const start = { line: index + 1, column: indentation + 1 };
            const location: NodeLocation = { file, start, end: start };
            const type = TYPE_DECLARATION.exec(line)?.[1];
            if (type) graph.addNode(this.createTypeNode(file, type, location));
            if (!FUNCTION_DECLARATION.test(line)) continue;
            const name = header.exec(source)?.[1];
            if (name) {
                const attributes = { isExported: /^[A-Z]/.test(name) };
                graph.addNode(this.createFunctionNode(file, name, name, location, attributes));
            }
        }
    }
}
