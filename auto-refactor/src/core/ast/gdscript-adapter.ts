/**
 * Module: Core Engine — GDScript Language Adapter
 * File Path: src/core/ast/gdscript-adapter.ts
 * Architecture Role: LanguageAdapter implementation that projects GDScript source into the
 *                    language-agnostic NormalizedNode AST consumed by multi-language analyzers.
 * Dependencies & Triggers: Registered by the multi-language adapter registry for `.gd` files;
 *                    relies on the multilang NodeKind/NormalizedNode/NormalizedAst/
 *                    LanguageAdapter/Position contracts.
 * Responsibilities: Parse line-oriented classes/functions/control flow/const declarations into
 *                    nested NormalizedNodes, compute branch weights for cyclomatic decisions,
 *                    extract string/numeric literals with const and tolerance flags, and
 *                    implement root/children traversal.
 * Exit Semantics & Design Rationale: `parse` is synchronous and total for any input—malformed
 *                    or empty text still yields a SourceFile root—so one bad GDScript file cannot
 *                    abort a scan. Regex plus indentation parsing avoids a native Godot parser,
 *                    keeping the adapter project-agnostic and dependency-free.
 */

import { BaseAstAdapter, NodeKind, type NormalizedNode, type NormalizedAst } from './multilang';

/** String literals shorter than this stay tolerated: they cannot carry a meaningful value. */
const MIN_SIGNIFICANT_STRING_LENGTH = 3;

/**
 * GDScriptAdapter — General-purpose GDScript language adapter for Godot 4.x / 3.x.
 *
 * Implements a pure, robust, lightweight AST & lexical hierarchy parser that maps
 * GDScript declarations, control flows, and literals to `NormalizedNode`.
 *
 * Features:
 * - Maps `class_name` & `class Inner` to `NodeKind.Class` with `isClassDefining = true`.
 * - Maps `func` & `static func` to `NodeKind.Function` / `NodeKind.Method` with
 *   `functionLike = true`.
 * - Computes cyclomatic decision points for `if`, `elif`, `for`, `while`, `match`, and
 *   logical operators.
 * - Extracts numeric & string literals with const-binding and tolerated-context detection.
 * - 100% project-agnostic, zero external native dependencies, ultra-fast execution.
 */
const FUNC_RE = /^\s*(?:static\s+)?func\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*\(/;
const CLASS_NAME_RE = /^\s*class_name\s+([a-zA-Z_][a-zA-Z0-9_]*)/;
const INNER_CLASS_RE = /^\s*class\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*:/;
const CONST_DECL_RE = /^\s*const\s+([a-zA-Z_][a-zA-Z0-9_]*)/;
const CONTROL_RE = /^\s*(if|elif|while|for|match)\b/;
const GDSCRIPT_CALL_KEYWORD_EXCLUSIONS = new Set([
    'if',
    'elif',
    'while',
    'for',
    'return',
    'match',
    'func',
    'var',
    'const',
    'signal',
    'enum',
    'class',
    'extends',
    'is',
    'as',
    'in',
    'pass',
    'assert',
    'preload',
    'load',
    'breakpoint',
]);

interface ScopeFrame {
    indent: number;
    node: NormalizedNode;
}

function findCallClosingParen(rawLine: string, openIdx: number): number {
    let depth = 1;
    let inStr: string | null = null;
    for (let i = openIdx + 1; i < rawLine.length; i++) {
        const charCode = rawLine[i];
        if (inStr) {
            if (charCode === '\\') {
                i++;
            } else if (charCode === inStr) {
                inStr = null;
            }
            continue;
        }
        if (charCode === '"' || charCode === "'") {
            inStr = charCode;
        } else if (charCode === '(') {
            depth++;
        } else if (charCode === ')') {
            depth--;
            if (depth === 0) return i;
        }
    }
    return -1;
}

function pushParamIdentifier(params: string[], rawToken: string): void {
    const trimmed = rawToken.trim();
    if (!trimmed) return;
    const idMatch = trimmed.match(/^([a-zA-Z_][a-zA-Z0-9_]*)/);
    if (idMatch) params.push(idMatch[1]);
}

function updateQuoteAndDepth(
    charStr: string,
    state: { inStr: string | null; depth: number },
): void {
    if (state.inStr) {
        if (charStr === state.inStr) state.inStr = null;
        return;
    }
    if (charStr === '"' || charStr === "'") {
        state.inStr = charStr;
    } else if (charStr === '(' || charStr === '[' || charStr === '{') {
        state.depth++;
    } else if (charStr === ')' || charStr === ']' || charStr === '}') {
        state.depth--;
    }
}

function extractGDScriptParams(rawLine: string, openIdx: number): string[] {
    const closeIdx = findCallClosingParen(rawLine, openIdx);
    if (closeIdx === -1) return [];
    const paramStr = rawLine.slice(openIdx + 1, closeIdx).trim();
    if (!paramStr) return [];

    const params: string[] = [];
    let currentParamText = '';
    const state = { inStr: null as string | null, depth: 0 };

    for (let i = 0; i < paramStr.length; i++) {
        const charStr = paramStr[i];
        if (state.inStr && charStr === '\\') {
            currentParamText += charStr + (paramStr[++i] || '');
            continue;
        }
        if (charStr === ',' && !state.inStr && state.depth === 0) {
            pushParamIdentifier(params, currentParamText);
            currentParamText = '';
            continue;
        }
        updateQuoteAndDepth(charStr, state);
        currentParamText += charStr;
    }
    pushParamIdentifier(params, currentParamText);
    return params;
}

/** Engine and framework method names whose argument lists carry canonical keys or tokens. */
export const TOLERANT_CALL_NAMES: ReadonlySet<string> = new Set([
    'render_narrative',
    'emit_narrative_by_key',
    'get',
    'set',
    'has',
    'get_meta',
    'set_meta',
    'has_meta',
    'emit_signal',
    'connect',
    'disconnect',
    'is_action_pressed',
    'is_action_just_pressed',
    'is_action_just_released',
    'play',
    'play_backwards',
    'change_scene_to_file',
    'rpc',
    'rpc_id',
]);

/** Default PascalCase `*Config` receiver pattern (e.g. `Config.*`, `GameConfig.*`). */
const DEFAULT_TOLERANT_CONFIG_RECEIVER_RE = '(?:[A-Z][A-Za-z0-9_]*)?Config';

/** Options customizing GDScript adapter literal tolerance behavior. */
export interface GDScriptAdapterOptions {
    /** Custom singleton receiver names whose method arguments carry canonical config keys. */
    readonly tolerantSingletonPrefixes?: readonly string[];
}

function escapeRegExpLiteral(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function buildTolerantCallRegex(singletonPrefixes?: readonly string[]): RegExp {
    const singletonBranch =
        singletonPrefixes && singletonPrefixes.length > 0
            ? singletonPrefixes
                  .map((prefix) => `${escapeRegExpLiteral(prefix)}\\.[A-Za-z0-9_]+`)
                  .join('|')
            : `${DEFAULT_TOLERANT_CONFIG_RECEIVER_RE}\\.[A-Za-z0-9_]+`;
    return new RegExp(
        `\\b(?:${singletonBranch}|${[...TOLERANT_CALL_NAMES].join('|')})\\s*\\(`,
        'g',
    );
}

const TOLERANT_CALL_RE = buildTolerantCallRegex();

interface TolerantCallSpan {
    open: number;
    close: number;
}

/**
 * Line-level single-pass collection of argument spans for tolerant calls.
 */
function collectTolerantCallSpans(
    rawLine: string,
    tolerantCallPattern: RegExp = TOLERANT_CALL_RE,
): TolerantCallSpan[] {
    const spans: TolerantCallSpan[] = [];
    const callRe = new RegExp(tolerantCallPattern.source, 'g');
    let callMatch: RegExpExecArray | null;
    while ((callMatch = callRe.exec(rawLine)) !== null) {
        let openIdx = callMatch.index + callMatch[0].length - 1;
        while (openIdx >= callMatch.index && rawLine.charCodeAt(openIdx) !== 0x28) {
            openIdx--;
        }
        if (openIdx < callMatch.index) {
            continue;
        }
        const closeIdx = findCallClosingParen(rawLine, openIdx);
        if (closeIdx !== -1) {
            spans.push({ open: openIdx, close: closeIdx });
        }
    }
    return spans;
}

function isInsideTolerantSpans(col0: number, spans: readonly TolerantCallSpan[]): boolean {
    for (let i = 0; i < spans.length; i++) {
        if (col0 >= spans[i].open && col0 <= spans[i].close) {
            return true;
        }
    }
    return false;
}

function tryParseClassDecl(
    rawLine: string,
    lineNum: number,
    indent: number,
    parentNode: NormalizedNode,
    scopeStack: ScopeFrame[],
): boolean {
    const mClassName = rawLine.match(CLASS_NAME_RE);
    if (mClassName) {
        const classNode: NormalizedNode = {
            kind: NodeKind.Class,
            name: mClassName[1],
            isClassDefining: true,
            topLevel: true,
            exported: true,
            start: { line: lineNum, column: indent + 1 },
            end: { line: lineNum, column: rawLine.length + 1 },
            children: [],
        };
        parentNode.children ||= [];
        parentNode.children.push(classNode);
        return true;
    }
    const mInnerClass = rawLine.match(INNER_CLASS_RE);
    if (mInnerClass) {
        const innerClassNode: NormalizedNode = {
            kind: NodeKind.Class,
            name: mInnerClass[1],
            isClassDefining: true,
            topLevel: false,
            start: { line: lineNum, column: indent + 1 },
            end: { line: lineNum, column: rawLine.length + 1 },
            children: [],
        };
        parentNode.children ||= [];
        parentNode.children.push(innerClassNode);
        scopeStack.push({ indent, node: innerClassNode });
        return true;
    }
    return false;
}

function tryParseFuncDecl(
    rawLine: string,
    lineNum: number,
    indent: number,
    parentNode: NormalizedNode,
    scopeStack: ScopeFrame[],
    adapter: GDScriptAdapter,
): boolean {
    const mFunc = rawLine.match(FUNC_RE);
    if (!mFunc) return false;
    const openIdx = rawLine.indexOf('(', mFunc.index ?? 0);
    const params = openIdx !== -1 ? extractGDScriptParams(rawLine, openIdx) : [];
    const isMethod =
        scopeStack.length > 1 && scopeStack[scopeStack.length - 1].node.isClassDefining;
    const fnNode: NormalizedNode = {
        kind: isMethod ? NodeKind.Method : NodeKind.Function,
        name: mFunc[1],
        functionLike: true,
        parameters: params,
        increasesNesting: true,
        topLevel: indent === 0,
        start: { line: lineNum, column: indent + 1 },
        end: { line: lineNum, column: rawLine.length + 1 },
        children: [],
    };
    parentNode.children ||= [];
    parentNode.children.push(fnNode);
    scopeStack.push({ indent, node: fnNode });
    adapter.extractLiterals(rawLine, lineNum, fnNode, false);
    return true;
}

function tryParseControlStmt(
    rawLine: string,
    lineNum: number,
    indent: number,
    parentNode: NormalizedNode,
    scopeStack: ScopeFrame[],
    adapter: GDScriptAdapter,
): boolean {
    const mCtrl = rawLine.match(CONTROL_RE);
    if (!mCtrl) return false;
    let weight = 1;
    const opMatches = rawLine.match(/\b(and|or)\b|&&|\|\|/g);
    if (opMatches) weight += opMatches.length;
    const ctrlNode: NormalizedNode = {
        kind: NodeKind.ControlFlow,
        branchWeight: weight,
        increasesNesting: true,
        start: { line: lineNum, column: indent + 1 },
        end: { line: lineNum, column: rawLine.length + 1 },
        children: [],
    };
    parentNode.children ||= [];
    parentNode.children.push(ctrlNode);
    scopeStack.push({ indent, node: ctrlNode });
    adapter.extractLiterals(rawLine, lineNum, ctrlNode, false);
    return true;
}

function tryParseStructureStmt(
    rawLine: string,
    lineNum: number,
    indent: number,
    parentNode: NormalizedNode,
    scopeStack: ScopeFrame[],
    adapter: GDScriptAdapter,
): boolean {
    return (
        tryParseClassDecl(rawLine, lineNum, indent, parentNode, scopeStack) ||
        tryParseFuncDecl(rawLine, lineNum, indent, parentNode, scopeStack, adapter) ||
        tryParseControlStmt(rawLine, lineNum, indent, parentNode, scopeStack, adapter)
    );
}

/**
 * Language adapter projecting GDScript syntax into normalized language-agnostic AST.
 */
export class GDScriptAdapter extends BaseAstAdapter {
    id = 'gdscript' as const;
    extensions = ['.gd'];
    private readonly tolerantCallPattern: RegExp;

    constructor(options?: GDScriptAdapterOptions) {
        super();
        this.tolerantCallPattern = options?.tolerantSingletonPrefixes?.length
            ? buildTolerantCallRegex(options.tolerantSingletonPrefixes)
            : TOLERANT_CALL_RE;
    }

    parse(content: string, _filePath: string): NormalizedAst {
        const lines = content.split(/\r?\n/);
        const rootNode: NormalizedNode = {
            kind: NodeKind.SourceFile,
            start: { line: 1, column: 1 },
            end: { line: Math.max(1, lines.length), column: 1 },
            children: [],
        };

        const scopeStack: ScopeFrame[] = [{ indent: -1, node: rootNode }];

        for (let lineIdx = 0; lineIdx < lines.length; lineIdx++) {
            const lineNum = lineIdx + 1;
            const rawLine = lines[lineIdx];
            const trimmed = rawLine.trim();

            if (!trimmed || trimmed.startsWith('#')) {
                continue;
            }

            const indent = rawLine.search(/\S/);

            // Pop scopes when indent decreases
            while (scopeStack.length > 1 && indent <= scopeStack[scopeStack.length - 1].indent) {
                scopeStack.pop();
            }

            const parentNode = scopeStack[scopeStack.length - 1].node;

            if (tryParseStructureStmt(rawLine, lineNum, indent, parentNode, scopeStack, this)) {
                continue;
            }

            // Const declaration vs normal statement
            const isConstBound = CONST_DECL_RE.test(rawLine);
            const stmtNode: NormalizedNode = {
                kind: isConstBound ? NodeKind.Constant : NodeKind.Other,
                start: { line: lineNum, column: indent + 1 },
                end: { line: lineNum, column: rawLine.length + 1 },
                children: [],
            };
            parentNode.children ||= [];
            parentNode.children.push(stmtNode);

            this.extractLiterals(rawLine, lineNum, stmtNode, isConstBound);
            this.extractCalls(rawLine, lineNum, stmtNode);
        }

        return { root: rootNode };
    }

    private extractCalls(rawLine: string, lineNum: number, stmtNode: NormalizedNode): void {
        const clean = rawLine.replace(/#.*$/, '');
        const callRegex = /(?:([a-zA-Z_][a-zA-Z0-9_]*)\.)?([a-zA-Z_][a-zA-Z0-9_]*)\s*\(/g;
        let match: RegExpExecArray | null;
        const children = (stmtNode.children ??= []);
        while ((match = callRegex.exec(clean)) !== null) {
            const receiver = match[1];
            const callName = match[2];
            if (GDSCRIPT_CALL_KEYWORD_EXCLUSIONS.has(callName)) continue;
            children.push({
                kind: NodeKind.Call,
                name: callName,
                calleeReceiver: receiver || undefined,
                start: { line: lineNum, column: match.index + 1 },
                end: { line: lineNum, column: match.index + match[0].length + 1 },
            });
        }
    }

    /**
     * Check if a string literal token represents a dictionary key or subscript index in GDScript:
     * 1. Dictionary key: followed by a colon (e.g. `"key": value` or `{"key": value}`).
     * 2. Subscript index: preceded by `[` which follows an expression and followed by `]`
     *    (e.g. `data["key"]`).
     */
    private isDictionaryKeyOrSubscript(
        rawLine: string,
        matchIdx: number,
        matchLen: number,
    ): boolean {
        const afterStr = rawLine.slice(matchIdx + matchLen);
        // 1. Dictionary key: `"key": val`
        if (/^\s*:\s*/.test(afterStr)) {
            return true;
        }

        // 2. Subscript index: `target["key"]`
        const beforeStr = rawLine.slice(0, matchIdx);
        const isIndexedAccess = /[A-Za-z0-9_\)\]]\s*\[\s*$/.test(beforeStr);
        return isIndexedAccess && /^\s*\]/.test(afterStr);
    }

    /** Check if a numeric literal is an index inside a subscript expression, e.g. `arr[0]`. */
    private isNumericSubscriptIndex(rawLine: string, matchIdx: number, matchLen: number): boolean {
        const beforeStr = rawLine.slice(0, matchIdx);
        const afterStr = rawLine.slice(matchIdx + matchLen);
        return /[A-Za-z0-9_\)\]]\s*\[\s*$/.test(beforeStr) && /^\s*\]/.test(afterStr);
    }

    /**
     * Tokenizes and extracts numeric and string literals from a line of GDScript.
     */
    extractLiterals(
        rawLine: string,
        lineNum: number,
        parentNode: NormalizedNode,
        isConstBound: boolean,
    ): void {
        // Check if line contains legacy tolerated idioms (preload/get_node/logging/$) — the whole
        // line is exempt. *Config.* / render_narrative / emit_narrative_by_key calls carry
        // canonical config keys (cf. three-tier configuration reference hierarchy); they
        // are tolerated at token level only (isInsideTolerantCall), so stray hardcoded strings
        // elsewhere on the same line are still flagged.
        const isLegacyToleratedLine =
            /\b(preload|load|get_node|push_error|push_warning|print|printerr)\b|\$/.test(rawLine);
        const tolerantSpans = collectTolerantCallSpans(rawLine, this.tolerantCallPattern);
        const children = (parentNode.children ??= []);

        // String literals ("..." or '...')
        const strRegex = /"([^"\\]*(?:\\.[^"\\]*)*)"|'([^'\\]*(?:\\.[^'\\]*)*)'/g;
        let match: RegExpExecArray | null;

        while ((match = strRegex.exec(rawLine)) !== null) {
            const fullText = match[0];
            const col = match.index + 1;
            const strVal = match[1] !== undefined ? match[1] : match[2];
            const isDictOrIndex = this.isDictionaryKeyOrSubscript(
                rawLine,
                match.index,
                fullText.length,
            );

            const litNode: NormalizedNode = {
                kind: NodeKind.StringLiteral,
                text: strVal,
                isString: true,
                isConstBound,
                tolerated:
                    isLegacyToleratedLine ||
                    isDictOrIndex ||
                    strVal.length < MIN_SIGNIFICANT_STRING_LENGTH ||
                    isInsideTolerantSpans(match.index, tolerantSpans),
                start: { line: lineNum, column: col },
                end: { line: lineNum, column: col + fullText.length },
            };
            children.push(litNode);
        }

        // Numeric literals (integer, float, hex)
        // Avoid matching numbers inside strings or identifiers
        const codeWithoutStrings = rawLine.replace(strRegex, (matchText) =>
            ' '.repeat(matchText.length),
        );
        const numRegex = /\b(0x[0-9a-fA-F]+|\d+\.\d+|\d+)\b/g;

        while ((match = numRegex.exec(codeWithoutStrings)) !== null) {
            const numText = match[0];
            const col = match.index + 1;
            const isSubscriptIndex = this.isNumericSubscriptIndex(
                rawLine,
                match.index,
                numText.length,
            );

            const litNode: NormalizedNode = {
                kind: NodeKind.NumericLiteral,
                text: numText,
                isNumeric: true,
                isConstBound,
                tolerated:
                    isLegacyToleratedLine ||
                    isSubscriptIndex ||
                    isInsideTolerantSpans(match.index, tolerantSpans),
                start: { line: lineNum, column: col },
                end: { line: lineNum, column: col + numText.length },
            };
            children.push(litNode);
        }
    }

    /**
     * Token-level tolerance: returns true when the 0-based `col0` position lies inside the
     * argument span of a *Config.* / render_narrative / emit_narrative_by_key or engine
     * method call. Only literals that are actual arguments of these calls carry canonical
     * names/keys and are exempt; the rest of the line stays analyzable.
     */
    private isInsideTolerantCall(rawLine: string, col0: number): boolean {
        return isInsideTolerantSpans(
            col0,
            collectTolerantCallSpans(rawLine, this.tolerantCallPattern),
        );
    }
}
