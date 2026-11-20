/**
 * Module: Core Engine — Rust concrete syntax parser
 * File Path: src/core/ast/rust-syntax-parser.ts
 * Architecture Role: Shares the Rust parser across normalized AST and semantic graph projections.
 * Dependencies & Triggers: Lazily loads tree-sitter and tree-sitter-rust on Rust parse requests.
 * Responsibilities: Initialize one parser per worker and return a fresh tree for each input.
 * Exit Semantics & Design Rationale: Native binding failures propagate to the caller. Synchronous
 *     parsing allows the parser instance to be reused within a worker.
 */

import { createRequire } from 'node:module';
import type { TreeSitterParser, TreeSitterTree } from './tree-sitter-types';

const loadNativeModule = createRequire(__filename);
const TREE_SITTER_MODULE = 'tree-sitter';
const RUST_GRAMMAR_MODULE = 'tree-sitter-rust';

let parser: TreeSitterParser | null = null;

/**
 * Parse Rust source with the worker-local parser.
 * @param content - Exact source text supplied by the caller.
 * @returns Concrete syntax tree, including any parser recovery nodes.
 */
export function parseRustSyntax(content: string): TreeSitterTree {
    if (!parser) {
        const Parser = loadNativeModule(TREE_SITTER_MODULE);
        const Rust = loadNativeModule(RUST_GRAMMAR_MODULE);
        const parserInstance: TreeSitterParser = new Parser();
        parserInstance.setLanguage(Rust);
        parser = parserInstance;
    }
    return parser.parse(content);
}
