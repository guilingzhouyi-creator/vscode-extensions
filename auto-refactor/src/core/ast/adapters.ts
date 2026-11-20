/**
 * Module: Core Engine — Language Adapter Registry
 * File Path: src/core/ast/adapters.ts
 * Architecture Role: Extension/parser-to-adapter resolution boundary; owns adapter
 *   registration and lazy construction for every scanned language.
 * Dependencies & Triggers: Imports `path`, `LanguageAdapter` from ./multilang, and
 *   `ParserKind` from ./types; `adapterFor` is called per file by the scan engine, while
 *   `registerAdapter` lets runtime adapters (e.g. Rust/tree-sitter) register themselves.
 * Responsibilities: Keep the built-in factory map (`oxc`, `rust`, `gdscript`, etc.);
 *   lazily `require` and cache adapter modules on first use; expose `registerAdapter` to add
 *   or override adapters; resolve a file by lowercased extension, honoring parser='oxc'
 *   first, then built-in factory order, then runtime registrations, and finally falling
 *   back to the Oxc adapter.
 * Exit Semantics & Design Rationale: `adapterFor` always returns a LanguageAdapter and never
 *   throws for unknown extensions, preserving historical fallback behavior; deleting the cache
 *   entry in `registerAdapter` makes runtime adapters win over built-ins.
 */
import * as path from 'path';
import type { LanguageAdapter } from './multilang';
import type { ParserKind } from '../types';

const ADAPTER_ID_OXC = 'oxc';
const LEGACY_PARSER_TYPESCRIPT = 'typescript';

/** Adapter-registry id of the Go adapter. */
const ADAPTER_ID_GO = 'go';

/** Adapter-registry id of the Markdown adapter. */
const ADAPTER_ID_MARKDOWN = 'markdown';

/** Adapter-registry id of the YAML structured-data adapter. */
const ADAPTER_ID_YAML = 'yaml';

/** Adapter-registry id of the shell-script adapter (POSIX shell and PowerShell dialects). */
const ADAPTER_ID_SHELL = 'shell';

/**
 * Extension -> built-in adapter id.
 *
 * Resolving an extension through this table keeps a scan from CONSTRUCTING every adapter just to
 * learn which one claims the file: construction order used to load the TypeScript compiler and
 * tree-sitter even for a Python-only scan. The table is asserted against each adapter's own
 * `extensions` list by scripts/validate-language-support.js, so it cannot drift silently; anything
 * not listed here (including runtime-registered adapters) takes the historical
 * construction-order path.
 */
export const EXTENSION_ADAPTER_IDS: Readonly<Record<string, string>> = {
    '.ts': ADAPTER_ID_OXC,
    '.tsx': ADAPTER_ID_OXC,
    '.js': ADAPTER_ID_OXC,
    '.jsx': ADAPTER_ID_OXC,
    '.mjs': ADAPTER_ID_OXC,
    '.cjs': ADAPTER_ID_OXC,
    '.rs': 'rust',
    '.gd': 'gdscript',
    '.py': 'python',
    '.md': ADAPTER_ID_MARKDOWN,
    '.go': ADAPTER_ID_GO,
    '.yml': ADAPTER_ID_YAML,
    '.yaml': ADAPTER_ID_YAML,
    '.sh': ADAPTER_ID_SHELL,
    '.bash': ADAPTER_ID_SHELL,
    '.zsh': ADAPTER_ID_SHELL,
    '.ps1': ADAPTER_ID_SHELL,
    '.psm1': ADAPTER_ID_SHELL,
    '.psd1': ADAPTER_ID_SHELL,
};

const cache: Record<string, LanguageAdapter> = {};
const registered: Record<string, LanguageAdapter> = {};

const ADAPTER_MODULES = {
    oxc: './oxc-adapter',
    rust: './rust-adapter',
    gdscript: './gdscript-adapter',
    python: './python-adapter',
    markdown: './markdown-adapter',
    go: './go-adapter',
    [ADAPTER_ID_YAML]: './data-adapter',
    [ADAPTER_ID_SHELL]: './shell-adapter',
} as const;

const factories: Record<string, () => LanguageAdapter> = {
    oxc: () => new (require(ADAPTER_MODULES.oxc).OxcAdapter)(),
    rust: () => new (require(ADAPTER_MODULES.rust).RustAdapter)(),
    gdscript: () => new (require(ADAPTER_MODULES.gdscript).GDScriptAdapter)(),
    python: () => new (require(ADAPTER_MODULES.python).PythonAdapter)(),
    [ADAPTER_ID_MARKDOWN]: () => new (require(ADAPTER_MODULES.markdown).MarkdownAdapter)(),
    [ADAPTER_ID_GO]: () => new (require(ADAPTER_MODULES.go).GoAdapter)(),
    [ADAPTER_ID_YAML]: () => new (require(ADAPTER_MODULES[ADAPTER_ID_YAML]).DataAdapter)(),
    [ADAPTER_ID_SHELL]: () => new (require(ADAPTER_MODULES[ADAPTER_ID_SHELL]).ShellAdapter)(),
};

const adapterExtensionSets = new WeakMap<LanguageAdapter, Set<string>>();

/**
 * Checks whether an adapter supports the given file extension using a cached Set lookup.
 *
 * @param adapter - The LanguageAdapter instance to query.
 * @param ext - Lowercased file extension (e.g. '.ts').
 * @returns True if the extension is claimed by the adapter, false otherwise.
 */
function adapterSupportsExtension(adapter: LanguageAdapter, ext: string): boolean {
    let set = adapterExtensionSets.get(adapter);
    if (!set) {
        set = new Set(adapter.extensions);
        adapterExtensionSets.set(adapter, set);
    }
    return set.has(ext);
}

function getAdapter(adapterId: string): LanguageAdapter {
    if (registered[adapterId]) return registered[adapterId];
    return (cache[adapterId] ??= factories[adapterId]());
}

/**
 * Register a runtime language adapter, replacing any built-in or previously registered adapter
 * with the same `adapterId`.
 *
 * The adapter is stored by `adapter.id`, and any lazily cached instance under that id is
 * evicted so the next `adapterFor` call resolves to this registration. Registration is
 * synchronous, process-local and last-writer-wins; a later registration always shadows an
 * earlier one for the same id.
 *
 * @param adapter - Adapter instance to register; its `id` becomes the lookup key and its
 *   `extensions` decide which files it claims. Stored by reference, so it must remain usable
 *   for the lifetime of the process.
 */
export function registerAdapter(adapter: LanguageAdapter): void {
    registered[adapter.id] = adapter;
    delete cache[adapter.id]; // a registered adapter always wins over a lazily-built built-in
}

/**
 * Pick the adapter for a file. `parser` defaults to `'oxc'` (and legacy `'typescript'`
 * selections route seamlessly to `'oxc'`). Non-TS/JS files (e.g. `.rs`, `.py`) always
 * resolve by extension regardless of `parser`.
 *
 * @param filePath - Path to classify; only its lower-cased extension participates in the
 *   lookup, so the file does not need to exist on disk.
 * @param parser - Parser family preference for TS/JS-family extensions: `'oxc'` (or legacy
 *   `'typescript'`) consults the oxc adapter first before falling back to extension lookup.
 * @returns The matching LanguageAdapter; unknown extensions fall back to the Oxc
 *   adapter, so the result is never undefined.
 */
export function adapterFor(filePath: string, parser: ParserKind = 'oxc'): LanguageAdapter {
    const ext = path.extname(filePath).toLowerCase();
    if (parser === ADAPTER_ID_OXC || parser === LEGACY_PARSER_TYPESCRIPT) {
        const oxc = getAdapter(ADAPTER_ID_OXC);
        if (adapterSupportsExtension(oxc, ext)) return oxc;
    }
    const known = EXTENSION_ADAPTER_IDS[ext];
    if (known && !registered[known]) {
        const adapter = getAdapter(known);
        if (adapterSupportsExtension(adapter, ext)) return adapter;
    }
    for (const adapterId of Object.keys(factories)) {
        const currentAdapter = getAdapter(adapterId);
        if (adapterSupportsExtension(currentAdapter, ext)) return currentAdapter;
    }
    for (const regAdapter of Object.values(registered)) {
        if (adapterSupportsExtension(regAdapter, ext)) return regAdapter;
    }
    return getAdapter(ADAPTER_ID_OXC);
}

/**
 * Report whether a real language adapter claims this file's extension.
 *
 * `adapterFor` never throws: unknown extensions fall back to the Oxc adapter for backward
 * compatibility. Callers that must distinguish "parsed by a language adapter" from "silently
 * parsed via fallback" use this predicate to fail closed instead of reporting zero findings.
 *
 * @param filePath - File path whose extension is inspected (case-insensitive).
 * @param parser - Selected TS-family parser; `'oxc'` or legacy `'typescript'` checks oxc first.
 * @returns True when an adapter explicitly declares the extension, false for the fallback case.
 */
export function hasAdapterFor(filePath: string, parser: ParserKind = 'oxc'): boolean {
    const ext = path.extname(filePath).toLowerCase();
    if (
        (parser === ADAPTER_ID_OXC || parser === LEGACY_PARSER_TYPESCRIPT) &&
        adapterSupportsExtension(getAdapter(ADAPTER_ID_OXC), ext)
    ) {
        return true;
    }
    const known = EXTENSION_ADAPTER_IDS[ext];
    if (known && !registered[known]) {
        if (adapterSupportsExtension(getAdapter(known), ext)) return true;
    }
    for (const adapterId of Object.keys(factories)) {
        if (adapterSupportsExtension(getAdapter(adapterId), ext)) return true;
    }
    for (const regAdapter of Object.values(registered)) {
        if (adapterSupportsExtension(regAdapter, ext)) return true;
    }
    return false;
}
