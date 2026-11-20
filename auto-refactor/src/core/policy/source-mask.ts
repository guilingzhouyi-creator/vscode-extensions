/**
 * Module: Core Engine — Source Masking for Content-Oriented Analyzers
 * File Path: src/core/policy/source-mask.ts
 * Architecture Role: Shared lexical helper for every analyzer that scans file CONTENT instead of a
 *     parsed AST (the language modernization packs and the governance rule families); it knows just
 *     enough syntax to blank out comments and literals without moving a single character, and it is
 *     the single place that maps a language or a file extension to that syntax.
 * Dependencies & Triggers: core types only; imported by `src/analyzers/*Modern.ts`, by the
 *     governance analyzer, and by content heuristics such as `core/intelligence/data-flow.ts`.
 * Responsibilities: Split file content into raw lines and a same-length masked copy where comment,
 *     string/template and (opt-in) regular-expression bodies are spaces; carry block-comment/quote
 *     state across lines so multi-line constructs stay masked; publish the per-language comment,
 *     quote and regex syntax as data plus the extension-to-language mapping, so no caller invents
 *     its own lexical stripping.
 * Exit Semantics & Design Rationale: Pure and total — it never throws and never reorders or drops a
 *     character, so reported columns keep pointing at the real source. Masking is deliberately
 *     lexical, not a parser. Regular-expression literals are modelled only when a preset opts in
 *     (`regexLiterals`), because `/` is ambiguous with division: the opt-in presets buy accuracy
 *     for the C family, while the default keeps the helper small enough to trust. A `#` or `//`
 *     inside a literal can only be seen once strings are masked, so callers must read the masked
 *     view rather than re-deriving a cleaned line from the raw text.
 */

/** Comment and literal syntax of one language family. */
export interface SourceMaskConfig {
    /** Line-comment prefix (`//` for the C family, `#` for Python/GDScript). */
    lineComment: string;
    /** Block-comment open/close pair, when the language has block comments. */
    blockComment?: { open: string; close: string };
    /** Characters that open a string or template literal; each is closed by itself. */
    quoteChars: string;
    /** True when a template literal (backtick) may span lines, keeping the quote open. */
    multilineTemplates?: boolean;
    /**
     * True to also blank regular-expression literals (`/.../flags`).
     *
     * Off by default: `/` is ambiguous with division, so the disambiguation is a heuristic and
     * opt-in. Enable it for languages whose source routinely embeds regexes, or a rule that counts
     * operators/braces will read a regex body as code.
     */
    regexLiterals?: boolean;
    /** True to also blank HTML comments (<!-- ... -->). */
    htmlComment?: boolean;
    /** True to recognize Rust raw string literals (r"...", r#"..."#). */
    rawStrings?: boolean;
}

import { sharedMemoryGovernor, CacheEvictionTier } from '../memory/memory-governor';
import { defaultLanguageRegistry } from '../ast/language-registry';

const RUNTIME_MASK_PRESETS = new Map<string, SourceMaskConfig>();

/** Bitmask flag indicating a line is completely blank (whitespace only). */
export const LINE_FLAG_BLANK = 1 << 0;
/** Bitmask flag indicating a line contains only comments (blank after masking). */
export const LINE_FLAG_COMMENT_ONLY = 1 << 1;
/** Bitmask flag indicating a line contains `(` (candidate call or declaration). */
export const LINE_FLAG_HAS_CALL_PAREN = 1 << 2;
/** Bitmask flag indicating a line contains `?` and `:` (candidate ternary). */
export const LINE_FLAG_HAS_TERNARY = 1 << 3;
/** Bitmask flag indicating a line contains `&&` or `||` (candidate logical chain). */
export const LINE_FLAG_HAS_LOGICAL_OP = 1 << 4;
/** Bitmask flag indicating a line contains `{` or `}` (scope brace). */
export const LINE_FLAG_HAS_BRACE = 1 << 5;
/** Bitmask flag indicating a line contains `;` (statement terminator). */
export const LINE_FLAG_HAS_SEMICOLON = 1 << 6;
/** Bitmask flag indicating a line contains non-ASCII characters (charCode >= 128). */
export const LINE_FLAG_HAS_NON_ASCII = 1 << 7;

/** Single-pass per-line feature tape shared across analyzers. */
export interface LineFeatureTape {
    readonly lineFlags: Uint32Array;
    readonly lineIndents: Uint16Array;
}

/** Raw lines plus the masked view used by the keyword rules. */
export interface MaskedSource {
    /** Source lines with the trailing carriage return removed. */
    raw: string[];
    /** Same-length copy of each line with comment/literal bodies replaced by spaces. */
    masked: string[];
    /** Optional total line count computed during masking pass. */
    lines?: number;
    /** Optional non-blank line count computed during masking pass. */
    nonBlankLines?: number;
}

/** Canonical language ids supported by the shared source masker. */
export const MASK_LANGUAGES = Object.freeze({
    TYPESCRIPT: 'typescript',
    JAVASCRIPT: 'javascript',
    PYTHON: 'python',
    GDSCRIPT: 'gdscript',
    RUST: 'rust',
    GO: 'go',
    SHELL: 'shell',
    POWERSHELL: 'powershell',
} as const);

const COMMENT_SLASH_LINE = '//';
const COMMENT_SLASH_BLOCK_OPEN = '/*';
const COMMENT_SLASH_BLOCK_CLOSE = '*/';
const COMMENT_HASH_LINE = '#';
const COMMENT_PS_BLOCK_OPEN = '<#';
const COMMENT_PS_BLOCK_CLOSE = '#>';
const QUOTE_CHARS_COMMON = '\'"';
const QUOTE_CHARS_ALL = '\'"`';
const QUOTE_CHARS_DOUBLE_TICK = '"`';
const QUOTE_CHARS_DOUBLE = '"';

interface MaskConfigParams {
    lineComment: string;
    quoteChars: string;
    blockOpen?: string;
    blockClose?: string;
    hasMultilineTemplates?: boolean;
    regexLiterals?: boolean;
    htmlComment?: boolean;
    rawStrings?: boolean;
}

function buildMaskConfig(params: MaskConfigParams): SourceMaskConfig {
    const config: SourceMaskConfig = {
        lineComment: params.lineComment,
        quoteChars: params.quoteChars,
    };
    if (params.blockOpen && params.blockClose) {
        config.blockComment = { open: params.blockOpen, close: params.blockClose };
    }
    if (params.hasMultilineTemplates) {
        config.multilineTemplates = true;
    }
    if (params.regexLiterals) {
        config.regexLiterals = true;
    }
    if (params.htmlComment) {
        config.htmlComment = true;
    }
    if (params.rawStrings) {
        config.rawStrings = true;
    }
    return Object.freeze(config);
}

/** The C-family syntax shared by TypeScript and JavaScript. */
const C_FAMILY_MASK = buildMaskConfig({
    lineComment: COMMENT_SLASH_LINE,
    blockOpen: COMMENT_SLASH_BLOCK_OPEN,
    blockClose: COMMENT_SLASH_BLOCK_CLOSE,
    quoteChars: QUOTE_CHARS_ALL,
    hasMultilineTemplates: true,
    regexLiterals: true,
    htmlComment: true,
});

/**
 * Comment, quote and regex syntax per canonical language id.
 *
 * Quote sets deliberately mirror each language pack's own choice so one language never gets two
 * different masking policies: Rust omits `'` because char literals and lifetimes would otherwise
 * swallow the rest of the line, and only the C family opts into regex literals.
 */
export const SOURCE_MASK_PRESETS: Readonly<Record<string, SourceMaskConfig>> = Object.freeze({
    [MASK_LANGUAGES.TYPESCRIPT]: C_FAMILY_MASK,
    [MASK_LANGUAGES.JAVASCRIPT]: C_FAMILY_MASK,
    [MASK_LANGUAGES.PYTHON]: buildMaskConfig({
        lineComment: COMMENT_HASH_LINE,
        quoteChars: QUOTE_CHARS_COMMON,
    }),
    [MASK_LANGUAGES.GDSCRIPT]: buildMaskConfig({
        lineComment: COMMENT_HASH_LINE,
        quoteChars: QUOTE_CHARS_ALL,
    }),
    [MASK_LANGUAGES.RUST]: buildMaskConfig({
        lineComment: COMMENT_SLASH_LINE,
        blockOpen: COMMENT_SLASH_BLOCK_OPEN,
        blockClose: COMMENT_SLASH_BLOCK_CLOSE,
        quoteChars: QUOTE_CHARS_DOUBLE,
        rawStrings: true,
    }),
    [MASK_LANGUAGES.GO]: buildMaskConfig({
        lineComment: COMMENT_SLASH_LINE,
        blockOpen: COMMENT_SLASH_BLOCK_OPEN,
        blockClose: COMMENT_SLASH_BLOCK_CLOSE,
        quoteChars: QUOTE_CHARS_DOUBLE_TICK,
        hasMultilineTemplates: true,
    }),
    [MASK_LANGUAGES.SHELL]: buildMaskConfig({
        lineComment: COMMENT_HASH_LINE,
        quoteChars: QUOTE_CHARS_COMMON,
    }),
    [MASK_LANGUAGES.POWERSHELL]: buildMaskConfig({
        lineComment: COMMENT_HASH_LINE,
        blockOpen: COMMENT_PS_BLOCK_OPEN,
        blockClose: COMMENT_PS_BLOCK_CLOSE,
        quoteChars: QUOTE_CHARS_COMMON,
    }),
});

/** Fallback syntax for a language this module does not know: the C family without regex support. */
const DEFAULT_MASK: SourceMaskConfig = buildMaskConfig({
    lineComment: COMMENT_SLASH_LINE,
    blockOpen: COMMENT_SLASH_BLOCK_OPEN,
    blockClose: COMMENT_SLASH_BLOCK_CLOSE,
    quoteChars: QUOTE_CHARS_ALL,
    hasMultilineTemplates: true,
});

/** Additional mask-only extensions not backed by a dedicated AST language spec. */
const EXTRA_EXTENSION_LANGUAGE: Readonly<Record<string, string>> = {
    '.mts': MASK_LANGUAGES.TYPESCRIPT,
    '.cts': MASK_LANGUAGES.TYPESCRIPT,
    '.html': MASK_LANGUAGES.JAVASCRIPT,
    '.htm': MASK_LANGUAGES.JAVASCRIPT,
    '.vue': MASK_LANGUAGES.TYPESCRIPT,
    '.svelte': MASK_LANGUAGES.TYPESCRIPT,
};

const ASCII_TABLE_SIZE = 128;
const CHAR_TAB = 9;
const CHAR_CR = 13;
const CHAR_SPACE = 32;
const CHAR_DOUBLE_QUOTE = 34;
const CHAR_HASH = 35;
const CHAR_SINGLE_QUOTE = 39;
const CHAR_ASTERISK = 42;
const CHAR_SLASH = 47;
const CHAR_DIGIT_0 = 48;
const CHAR_DIGIT_9 = 57;
const CHAR_LESS_THAN = 60;
const CHAR_UPPER_A = 65;
const CHAR_UPPER_Z = 90;
const CHAR_OPEN_BRACKET = 91;
const CHAR_BACKSLASH = 92;
const CHAR_CLOSE_BRACKET = 93;
const CHAR_UNDERSCORE = 95;
const CHAR_BACKTICK = 96;
const CHAR_LOWER_A = 97;
const CHAR_LOWER_B = 98;
const CHAR_LOWER_C = 99;
const CHAR_LOWER_R = 114;
const CHAR_LOWER_Z = 122;
const CHAR_EXCLAMATION = 33;
const TRIGGER_DIRECT = 1;
const TRIGGER_RAW_R = 2;
const TRIGGER_RAW_BC = 3;
const TRIGGER_LT_PREFIX = 4;
const HTML_COMMENT_OPEN = '<!--';
const HTML_COMMENT_CLOSE = '-->';
const DOUBLE_QUOTE_STR = '"';

/** Characters that, immediately before a `/`, mean the slash opens a regex literal. */
const REGEX_PREFIX_TABLE = (() => {
    const table = new Uint8Array(ASCII_TABLE_SIZE);
    const chars = '([{,=:!&|?;+-*%<>';
    for (let i = 0; i < chars.length; i++) {
        table[chars.charCodeAt(i)] = TRIGGER_DIRECT;
    }
    return table;
})();

/**
 * Split content into raw lines and a masked copy, keeping every index in place.
 *
 * Uses the deterministic pure JavaScript lexical state machine directly.
 *
 * @param content - Full file content as read from disk.
 * @param config - Comment and quote syntax of the language being scanned.
 * @returns Both views; `raw` feeds evidence text, `masked` feeds the rule patterns.
 */
export function maskSourceText(content: string, config: SourceMaskConfig): MaskedSource {
    const raw = content.split('\n');
    const len = raw.length;
    const masked = new Array<string>(len);
    const tables = getCompiledMaskTables(config);
    const useFullRawMode = Boolean(config.rawStrings) || config.lineComment === COMMENT_HASH_LINE;
    const useHtml =
        !useFullRawMode && Boolean(config.htmlComment) && content.includes(HTML_COMMENT_OPEN);
    const state: MaskState = {
        inBlockComment: false,
        inHtmlComment: false,
        quoteCode: 0,
        rawString: null,
        triggerTable: useFullRawMode
            ? tables.fullTable
            : useHtml
              ? tables.fastHtmlTable
              : tables.fastTable,
        searchRe: useFullRawMode ? null : useHtml ? tables.fastHtmlSearchRe : tables.fastSearchRe,
        close: config.blockComment?.close ?? '',
        config,
    };
    if (content.indexOf('\r') === -1) {
        for (let i = 0; i < len; i++) {
            masked[i] = maskLine(raw[i], state, config);
        }
        return { raw, masked };
    }
    for (let i = 0; i < len; i++) {
        let line = raw[i];
        if (line.length > 0 && line.charCodeAt(line.length - 1) === CHAR_CR) {
            line = line.slice(0, -1);
            raw[i] = line;
        }
        masked[i] = maskLine(line, state, config);
    }
    return { raw, masked };
}

function clearMaskMemo(): void {
    lastMaskContent = null;
    lastMaskPreset = null;
    lastMaskedSource = null;
}

/**
 * Register or override a runtime source-masking preset for a language id.
 *
 * @param languageId - Canonical language identifier (e.g. `'zig'`).
 * @param config - Comment and literal masking syntax for that language.
 */
export function registerSourceMaskConfig(languageId: string, config: SourceMaskConfig): void {
    RUNTIME_MASK_PRESETS.set(languageId, Object.freeze({ ...config }));
    if (lastMaskPreset !== null) clearMaskMemo();
}

/**
 * Remove a previously registered runtime source-masking preset.
 *
 * @param languageId - Canonical language identifier to unregister.
 * @returns True if a runtime preset existed and was removed, false otherwise.
 */
export function unregisterSourceMaskConfig(languageId: string): boolean {
    const removed = RUNTIME_MASK_PRESETS.delete(languageId);
    if (removed && lastMaskPreset !== null) clearMaskMemo();
    return removed;
}

/**
 * Resolve a file path to a canonical language id.
 *
 * @param filePath - Path of the source file, in any separator style.
 * @returns The canonical language id, or null when the extension is not mapped.
 */
export function getLanguageIdFromPath(filePath: string): string | null {
    const lower = filePath.replace(/\\/g, '/').toLowerCase();
    const slash = lower.lastIndexOf('/');
    const dot = lower.lastIndexOf('.');
    if (dot <= slash) return null;
    const ext = lower.slice(dot);
    return (
        defaultLanguageRegistry.getMaskLanguageForExtension(ext) ??
        EXTRA_EXTENSION_LANGUAGE[ext] ??
        null
    );
}

/**
 * Resolve the masking syntax for a language id.
 *
 * @param languageId - Canonical language id, or null/undefined when it is unknown.
 * @returns The preset for that language, or the C-family default.
 */
export function maskPresetForLanguage(languageId: string | null | undefined): SourceMaskConfig {
    if (!languageId) return DEFAULT_MASK;
    return RUNTIME_MASK_PRESETS.get(languageId) ?? SOURCE_MASK_PRESETS[languageId] ?? DEFAULT_MASK;
}

let lastMaskContent: string | null = null;
let lastMaskPreset: SourceMaskConfig | null = null;
let lastMaskedSource: MaskedSource | null = null;

sharedMemoryGovernor.register({
    name: 'SourceMask.lastMaskedSource',
    tier: CacheEvictionTier.Ephemeral,
    clear: clearMaskMemo,
    getSize: () => (lastMaskedSource ? 1 : 0),
});

/**
 * Build or retrieve the memoized `{ raw, masked }` source view for a file.
 *
 * @param content - Full file content as read from disk.
 * @param languageId - Canonical language id, or null to fall back to default preset.
 * @returns Shared `MaskedSource` with `raw` and `masked` line arrays.
 */
export function getMaskedSource(
    content: string,
    languageId: string | null | undefined,
): MaskedSource {
    const preset = maskPresetForLanguage(languageId);
    if (content === lastMaskContent && preset === lastMaskPreset && lastMaskedSource !== null) {
        return lastMaskedSource;
    }
    const maskedSource = maskSourceText(content, preset);
    lastMaskContent = content;
    lastMaskPreset = preset;
    lastMaskedSource = maskedSource;
    return maskedSource;
}

/**
 * Build or retrieve the memoized `{ raw, masked }` source view from a file path and content.
 *
 * @param filePath - Path of the source file, used to infer the language.
 * @param content - Full file content as read from disk.
 * @returns Shared `MaskedSource` with `raw` and `masked` line arrays.
 */
export function getMaskedSourceOfPath(filePath: string, content: string): MaskedSource {
    return getMaskedSource(content, getLanguageIdFromPath(filePath));
}

const CHAR_BIT_QUESTION = 1 << 16;
const CHAR_BIT_COLON = 1 << 17;
const CHAR_BIT_BOTH_TERNARY = CHAR_BIT_QUESTION | CHAR_BIT_COLON;
const CHAR_BIT_MASK_PUBLIC = 0xffff;

const LINE_CHAR_FLAG_TABLE = (() => {
    const table = new Uint32Array(ASCII_TABLE_SIZE);
    table[40 /* '(' */] = LINE_FLAG_HAS_CALL_PAREN;
    table[59 /* ';' */] = LINE_FLAG_HAS_SEMICOLON;
    table[123 /* '{' */] = LINE_FLAG_HAS_BRACE;
    table[125 /* '}' */] = LINE_FLAG_HAS_BRACE;
    table[63 /* '?' */] = CHAR_BIT_QUESTION;
    table[58 /* ':' */] = CHAR_BIT_COLON;
    return table;
})();

function measureIndentAndNonAscii(rawLine: string, indentOut: Uint16Array, idx: number): number {
    const rLen = rawLine.length;
    let indent = 0;
    while (indent < rLen) {
        const c = rawLine.charCodeAt(indent);
        if (c !== CHAR_SPACE && c !== CHAR_TAB) break;
        indent++;
    }
    indentOut[idx] = indent;
    if (indent === rLen) return LINE_FLAG_BLANK;
    for (let j = indent; j < rLen; j++) {
        if (rawLine.charCodeAt(j) >= ASCII_TABLE_SIZE) return LINE_FLAG_HAS_NON_ASCII;
    }
    return 0;
}

function scanSingleLineFlags(
    rawLine: string,
    maskedLine: string,
    indentOut: Uint16Array,
    idx: number,
): number {
    let flags = measureIndentAndNonAscii(rawLine, indentOut, idx);
    if ((flags & LINE_FLAG_BLANK) !== 0) return flags;

    const indent = indentOut[idx];
    let hasCodeChar = false;
    const mLen = maskedLine.length;
    for (let j = indent; j < mLen; j++) {
        const code = maskedLine.charCodeAt(j);
        if (code <= CHAR_SPACE) continue;
        hasCodeChar = true;
        if (code < ASCII_TABLE_SIZE) {
            flags |= LINE_CHAR_FLAG_TABLE[code];
            if ((code === 38 || code === 124) && maskedLine.charCodeAt(j + 1) === code) {
                flags |= LINE_FLAG_HAS_LOGICAL_OP;
            }
        }
    }
    if (!hasCodeChar) return (flags & CHAR_BIT_MASK_PUBLIC) | LINE_FLAG_COMMENT_ONLY;
    if ((flags & CHAR_BIT_BOTH_TERNARY) === CHAR_BIT_BOTH_TERNARY) {
        flags |= LINE_FLAG_HAS_TERNARY;
    }
    return flags & CHAR_BIT_MASK_PUBLIC;
}

/**
 * Compute single-pass line feature flags and leading indentation widths from `raw` and `masked`.
 *
 * @param raw - Raw source lines without trailing carriage returns.
 * @param masked - Comment/literal-masked lines of matching length.
 * @returns Compact typed arrays `lineFlags` (`Uint32Array`) and `lineIndents` (`Uint16Array`).
 */
export function computeLineFeatureTape(
    raw: readonly string[],
    masked: readonly string[],
): LineFeatureTape {
    const len = raw.length;
    const lineFlags = new Uint32Array(len);
    const lineIndents = new Uint16Array(len);
    for (let i = 0; i < len; i++) {
        lineFlags[i] = scanSingleLineFlags(raw[i], masked[i] ?? '', lineIndents, i);
    }
    return { lineFlags, lineIndents };
}

/**
 * Build the masked view of a file, resolving the syntax from a language id when one is known.
 *
 * This is the single entry point content-oriented rules should use: it guarantees that comments,
 * string literals and (for the C family) regex literals are blanked before any rule pattern runs,
 * and that the mask is resolved from one shared table instead of per-rule heuristics.
 *
 * @param content - Full file content as read from disk.
 * @param languageId - Canonical language id, or null to fall back to extension/preset inference.
 * @returns One masked string per line, each the same length as its raw line.
 */
export function getMaskedLines(content: string, languageId: string | null | undefined): string[] {
    return getMaskedSource(content, languageId).masked;
}

/**
 * Build the masked view of a file from its path alone.
 *
 * Convenience wrapper for callers that receive a path and content but no resolved language id.
 *
 * @param filePath - Path of the source file, used to infer the language.
 * @param content - Full file content as read from disk.
 * @returns One masked string per line, each the same length as its raw line.
 */
export function getMaskedLinesOfPath(filePath: string, content: string): string[] {
    return getMaskedLines(content, getLanguageIdFromPath(filePath));
}

/** Legacy alias for backward compatibility. */
export const maskedLinesOfPath = getMaskedLinesOfPath;

/** Masking state carried across lines: block comments and template literals span lines. */
interface MaskState {
    /** True while inside an unterminated block comment. */
    inBlockComment: boolean;
    /** True while inside an unterminated HTML comment. */
    inHtmlComment: boolean;
    /** Active quote character code, or 0 when scanning ordinary code. */
    quoteCode: number;
    /** Active raw string hash count, or null when scanning ordinary code. */
    rawString: number | null;
    /** Precomputed 128-entry ASCII trigger table for the active file variant. */
    triggerTable: Uint8Array;
    /**
     * Precompiled native RegExp trigger scanner for lines in normal state, or null when
     * raw/fallback mode is active.
     */
    searchRe: RegExp | null;
    /** Block-comment closing delimiter, or empty string if none. */
    close: string;
    /** Active language masking syntax configuration. */
    config: SourceMaskConfig;
}

/** Precompiled trigger lookup tables and fast-path search regexes per config. */
interface CompiledMaskTables {
    fullTable: Uint8Array;
    fastTable: Uint8Array;
    fastHtmlTable: Uint8Array;
    fastSearchRe: RegExp | null;
    fastHtmlSearchRe: RegExp | null;
}

/** Trigger-character lookup tables per config, built once per config instance. */
const COMPILED_TABLES_CACHE = new WeakMap<SourceMaskConfig, CompiledMaskTables>();

/**
 * Build a pure ASCII character-class RegExp matching every TRIGGER_DIRECT entry in `table`.
 */
function buildTriggerSearchRegex(table: Uint8Array, includeHtmlOpen: boolean): RegExp | null {
    const escaped: string[] = [];
    for (let code = 0; code < ASCII_TABLE_SIZE; code++) {
        if (table[code] === TRIGGER_DIRECT) {
            escaped.push(`\\x${code.toString(16).padStart(2, '0')}`);
        }
    }
    if (escaped.length === 0) return includeHtmlOpen ? /<!--/ : null;
    const charClass = `[${escaped.join('')}]`;
    return includeHtmlOpen ? new RegExp(`${charClass}|<!--`) : new RegExp(charClass);
}

/**
 * Build and cache full and fast-path trigger tables for `config`.
 *
 * @param config - Comment and quote syntax of the language.
 * @returns Cached tables and native RegExp matchers keyed by config identity.
 */
function buildFastMaskTable(config: SourceMaskConfig): Uint8Array {
    const fastTable = new Uint8Array(ASCII_TABLE_SIZE);
    if (config.rawStrings) fastTable[CHAR_DOUBLE_QUOTE] = TRIGGER_DIRECT;
    for (let i = 0; i < config.quoteChars.length; i++) {
        const code = config.quoteChars.charCodeAt(i);
        if (code < ASCII_TABLE_SIZE) fastTable[code] = TRIGGER_DIRECT;
    }
    const lineChar = config.lineComment!.charCodeAt(0);
    if (lineChar < ASCII_TABLE_SIZE) fastTable[lineChar] = TRIGGER_DIRECT;
    const blockChar = config.blockComment?.open.charCodeAt(0);
    if (blockChar !== undefined && blockChar < ASCII_TABLE_SIZE) {
        fastTable[blockChar] = TRIGGER_DIRECT;
    }
    if (config.regexLiterals) fastTable[CHAR_SLASH] = TRIGGER_DIRECT;
    return fastTable;
}

function getCompiledMaskTables(config: SourceMaskConfig): CompiledMaskTables {
    const cached = COMPILED_TABLES_CACHE.get(config);
    if (cached) return cached;

    if (!config.lineComment) {
        const table = new Uint8Array(ASCII_TABLE_SIZE).fill(TRIGGER_DIRECT);
        const compiled: CompiledMaskTables = {
            fullTable: table,
            fastTable: table,
            fastHtmlTable: table,
            fastSearchRe: null,
            fastHtmlSearchRe: null,
        };
        COMPILED_TABLES_CACHE.set(config, compiled);
        return compiled;
    }

    const fastTable = buildFastMaskTable(config);

    const fastHtmlTable =
        config.htmlComment && fastTable[CHAR_LESS_THAN] !== TRIGGER_DIRECT
            ? (() => {
                  const t = new Uint8Array(fastTable);
                  t[CHAR_LESS_THAN] = TRIGGER_LT_PREFIX;
                  return t;
              })()
            : fastTable;

    const hasRawBase = config.quoteChars.includes(DOUBLE_QUOTE_STR) || Boolean(config.rawStrings);
    const fullTable = hasRawBase ? new Uint8Array(fastHtmlTable) : fastHtmlTable;
    if (hasRawBase) {
        fullTable[CHAR_DOUBLE_QUOTE] = TRIGGER_DIRECT;
        fullTable[CHAR_LOWER_B] = TRIGGER_RAW_BC;
        fullTable[CHAR_LOWER_C] = TRIGGER_RAW_BC;
        fullTable[CHAR_LOWER_R] = TRIGGER_RAW_R;
    }

    const fastSearchRe = buildTriggerSearchRegex(fastTable, false);
    const fastHtmlSearchRe = config.htmlComment
        ? buildTriggerSearchRegex(fastTable, true)
        : fastSearchRe;
    const compiled: CompiledMaskTables = {
        fullTable,
        fastTable,
        fastHtmlTable,
        fastSearchRe,
        fastHtmlSearchRe,
    };
    COMPILED_TABLES_CACHE.set(config, compiled);
    return compiled;
}

/**
 * Decide whether a slash opens a regex literal rather than dividing.
 */
function checkOpeningRegexLiteral(line: string, index: number): boolean {
    for (let back = index - 1; back >= 0; back -= 1) {
        const code = line.charCodeAt(back);
        if (code === CHAR_SPACE || code === CHAR_TAB) continue;
        return code < ASCII_TABLE_SIZE && REGEX_PREFIX_TABLE[code] === TRIGGER_DIRECT;
    }
    return true;
}

/**
 * Scan forward inside a quoted literal, updating quote state when terminated.
 */
function scanQuotedSpan(
    line: string,
    startIndex: number,
    quoteCode: number,
    state: MaskState,
): number {
    const quoteChar = String.fromCharCode(quoteCode);
    const firstEscape = line.indexOf('\\', startIndex);
    const closeIdx = line.indexOf(quoteChar, startIndex);
    if (firstEscape === -1 || (closeIdx !== -1 && closeIdx < firstEscape)) {
        if (closeIdx === -1) return line.length;
        state.quoteCode = 0;
        return closeIdx + 1;
    }

    const len = line.length;
    let index = firstEscape;
    while (index < len) {
        const code = line.charCodeAt(index);
        if (code === CHAR_BACKSLASH) {
            index += 2;
            continue;
        }
        if (code === quoteCode) {
            state.quoteCode = 0;
            return index + 1;
        }
        index++;
    }
    return index;
}

/**
 * Advance past regex trailing flags starting at the character immediately after closing slash.
 */
function scanRegexFlags(line: string, startIndex: number): number {
    let cursor = startIndex;
    const len = line.length;
    while (cursor < len) {
        const lowerCode = line.charCodeAt(cursor) | CHAR_SPACE;
        if (lowerCode < CHAR_LOWER_A || lowerCode > CHAR_LOWER_Z) break;
        cursor++;
    }
    return cursor;
}

/**
 * Scan forward through a regular expression literal body and trailing flags.
 */
function scanRegexSpan(line: string, startIndex: number): number {
    let cursor = startIndex + 1;
    let inClass = false;
    const len = line.length;
    while (cursor < len) {
        const regexChar = line.charCodeAt(cursor);
        if (regexChar === CHAR_BACKSLASH) {
            cursor += 2;
            continue;
        }
        if (regexChar === CHAR_OPEN_BRACKET) {
            inClass = true;
        } else if (regexChar === CHAR_CLOSE_BRACKET) {
            inClass = false;
        } else if (regexChar === CHAR_SLASH && !inClass) {
            return scanRegexFlags(line, cursor + 1);
        }
        cursor++;
    }
    return cursor;
}

/**
 * Advance past continuing block comment content.
 */
function scanBlockCommentContinuation(line: string, index: number, state: MaskState): number {
    const close = state.close;
    const cIdx = close ? line.indexOf(close, index) : -1;
    if (cIdx !== -1) {
        state.inBlockComment = false;
        return cIdx + close.length;
    }
    return line.length;
}

/**
 * Check and advance past an opening block comment if present.
 */
function scanOpeningBlockComment(
    line: string,
    index: number,
    config: SourceMaskConfig,
    state: MaskState,
): number {
    const block = config.blockComment;
    if (!block || !line.startsWith(block.open, index)) return -1;
    state.inBlockComment = true;
    const close = block.close;
    const cIdx = close ? line.indexOf(close, index + block.open.length) : -1;
    if (cIdx !== -1) {
        state.inBlockComment = false;
        return cIdx + close.length;
    }
    return line.length;
}

/**
 * Check and advance past a quote literal or regex literal if present.
 */
function scanQuoteOrRegex(
    line: string,
    index: number,
    config: SourceMaskConfig,
    state: MaskState,
): number {
    const char = line[index];
    if (config.quoteChars.includes(char)) {
        if (char === '`' && !config.multilineTemplates) {
            return index + 1;
        }
        const code = line.charCodeAt(index);
        state.quoteCode = code;
        return scanQuotedSpan(line, index + 1, code, state);
    }
    if (config.regexLiterals && char === '/' && checkOpeningRegexLiteral(line, index)) {
        return scanRegexSpan(line, index);
    }
    return -1;
}

/**
 * Check whether closing hashes match the expected count after a quote.
 */
function matchesClosingHashes(line: string, start: number, count: number): boolean {
    if (start + count > line.length) return false;
    for (let k = 0; k < count; k++) {
        if (line.charCodeAt(start + k) !== CHAR_HASH) return false;
    }
    return true;
}

/**
 * Scan forward through a raw string body looking for the closing quote and hashes.
 */
function scanRawStringBody(
    line: string,
    startIndex: number,
    hashes: number,
    state: MaskState,
): number {
    let cursor = startIndex;
    const len = line.length;
    while (cursor < len) {
        if (
            line.charCodeAt(cursor) === CHAR_DOUBLE_QUOTE &&
            matchesClosingHashes(line, cursor + 1, hashes)
        ) {
            state.rawString = null;
            return cursor + 1 + hashes;
        }
        cursor++;
    }
    state.rawString = hashes;
    return len;
}

/**
 * Check whether character at index is preceded by an identifier character.
 */
function isPrecededByIdentChar(line: string, index: number): boolean {
    if (index === 0) return false;
    const prev = line.charCodeAt(index - 1);
    return (
        (prev >= CHAR_DIGIT_0 && prev <= CHAR_DIGIT_9) ||
        (prev >= CHAR_UPPER_A && prev <= CHAR_UPPER_Z) ||
        (prev >= CHAR_LOWER_A && prev <= CHAR_LOWER_Z) ||
        prev === CHAR_UNDERSCORE
    );
}

/**
 * Check and advance past an opening raw string literal if present.
 */
function scanOpeningRawString(
    line: string,
    index: number,
    config: SourceMaskConfig,
    state: MaskState,
): number {
    if (!config.quoteChars.includes(DOUBLE_QUOTE_STR) && !config.rawStrings) {
        return -1;
    }

    const code = line.charCodeAt(index);
    let rPos = index;
    if (
        (code === CHAR_LOWER_B || code === CHAR_LOWER_C) &&
        line.charCodeAt(index + 1) === CHAR_LOWER_R
    ) {
        rPos = index + 1;
    } else if (code !== CHAR_LOWER_R) {
        return -1;
    }

    if (isPrecededByIdentChar(line, index)) {
        return -1;
    }

    let pos = rPos + 1;
    let hashes = 0;
    while (pos < line.length && line.charCodeAt(pos) === CHAR_HASH) {
        hashes++;
        pos++;
    }

    if (pos >= line.length || line.charCodeAt(pos) !== CHAR_DOUBLE_QUOTE) {
        return -1;
    }

    return scanRawStringBody(line, pos + 1, hashes, state);
}

/**
 * Scans continuing multi-line construct (quote, raw string, block comment, or HTML comment).
 */
function scanMultiLineState(
    line: string,
    index: number,
    state: MaskState,
    config: SourceMaskConfig,
): number {
    if (state.quoteCode !== 0) {
        return scanQuotedSpan(line, index, state.quoteCode, state);
    }
    if (state.rawString !== null) {
        return scanRawStringBody(line, index, state.rawString, state);
    }
    if (state.inBlockComment) {
        return scanBlockCommentContinuation(line, index, state);
    }
    if (config.htmlComment && state.inHtmlComment) {
        const cIdx = line.indexOf(HTML_COMMENT_CLOSE, index);
        if (cIdx !== -1) {
            state.inHtmlComment = false;
            return cIdx + HTML_COMMENT_CLOSE.length;
        }
        return line.length;
    }
    return -1;
}

/**
 * Fast-path check and scan for quote tokens (', ", `).
 */
function scanQuoteFast(line: string, index: number, state: MaskState): number {
    const code = line.charCodeAt(index);
    if (code !== CHAR_SINGLE_QUOTE && code !== CHAR_DOUBLE_QUOTE && code !== CHAR_BACKTICK) {
        return -1;
    }
    if (state.triggerTable[code] !== TRIGGER_DIRECT) {
        return -1;
    }
    if (code === CHAR_BACKTICK && !state.config.multilineTemplates) {
        return index + 1;
    }
    state.quoteCode = code;
    return scanQuotedSpan(line, index + 1, code, state);
}

/**
 * Fast-path check and scan for slash tokens (line comment, block comment, or regex literal).
 */
function scanSlashFast(
    line: string,
    index: number,
    state: MaskState,
    config: SourceMaskConfig,
): number {
    const nextCode = line.charCodeAt(index + 1);
    if (nextCode === CHAR_SLASH && config.lineComment === COMMENT_SLASH_LINE) {
        return line.length;
    }
    if (nextCode === CHAR_ASTERISK && config.blockComment?.open === COMMENT_SLASH_BLOCK_OPEN) {
        state.inBlockComment = true;
        const close = state.close || COMMENT_SLASH_BLOCK_CLOSE;
        const cIdx = line.indexOf(close, index + 2);
        if (cIdx !== -1) {
            state.inBlockComment = false;
            return cIdx + close.length;
        }
        return line.length;
    }
    if (config.regexLiterals && checkOpeningRegexLiteral(line, index)) {
        return scanRegexSpan(line, index);
    }
    return -1;
}

/**
 * Fast-path check and scan for hash comments, HTML comments, or raw strings.
 */
function scanOtherPrefixFast(line: string, index: number, state: MaskState): number {
    const code = line.charCodeAt(index);
    const config = state.config;
    if (code === CHAR_HASH && config.lineComment === COMMENT_HASH_LINE) {
        return line.length;
    }
    if (code === CHAR_LESS_THAN) {
        if (config.htmlComment && line.startsWith(HTML_COMMENT_OPEN, index)) {
            state.inHtmlComment = true;
            const cIdx = line.indexOf(HTML_COMMENT_CLOSE, index + HTML_COMMENT_OPEN.length);
            if (cIdx !== -1) {
                state.inHtmlComment = false;
                return cIdx + HTML_COMMENT_CLOSE.length;
            }
            return line.length;
        }
        return -1;
    }
    if (code === CHAR_LOWER_R || code === CHAR_LOWER_B || code === CHAR_LOWER_C) {
        return scanOpeningRawString(line, index, config, state);
    }
    return -1;
}

/**
 * Fallback scanner for custom language syntax configurations.
 */
function scanFallback(
    line: string,
    index: number,
    state: MaskState,
    config: SourceMaskConfig,
): number {
    if (line.startsWith(config.lineComment, index)) {
        return line.length;
    }
    const bcEnd = scanOpeningBlockComment(line, index, config, state);
    return bcEnd !== -1 ? bcEnd : scanQuoteOrRegex(line, index, config, state);
}

/**
 * Scans the next masked span starting at `index`.
 * Returns the end index of the span, or -1 if the current character is unmasked.
 */
function scanNextMaskSpan(
    line: string,
    index: number,
    state: MaskState,
    config: SourceMaskConfig,
): number {
    if (!isNormalMaskState(state)) {
        return scanMultiLineState(line, index, state, config);
    }

    const code = line.charCodeAt(index);
    if (code === CHAR_SLASH) {
        return scanSlashFast(line, index, state, config);
    }

    const qEnd = scanQuoteFast(line, index, state);
    if (qEnd !== -1) return qEnd;

    const pEnd = scanOtherPrefixFast(line, index, state);
    return pEnd !== -1 ? pEnd : scanFallback(line, index, state, config);
}

/**
 * Checks whether the masker is in normal top-level code state (no open multi-line construct).
 */
function isNormalMaskState(state: MaskState): boolean {
    return (
        state.quoteCode === 0 &&
        !state.inBlockComment &&
        !state.inHtmlComment &&
        state.rawString === null
    );
}

/**
 * Checks whether an extended (multi-character prefix) trigger entry at `index` hits.
 */
function isExtendedTriggerHit(line: string, index: number, trig: number): boolean {
    if (trig === TRIGGER_RAW_R) {
        const next1 = line.charCodeAt(index + 1);
        return next1 === CHAR_DOUBLE_QUOTE || next1 === CHAR_HASH;
    }
    if (trig === TRIGGER_RAW_BC) {
        if (line.charCodeAt(index + 1) !== CHAR_LOWER_R) return false;
        const next2 = line.charCodeAt(index + 2);
        return next2 === CHAR_DOUBLE_QUOTE || next2 === CHAR_HASH;
    }
    return line.charCodeAt(index + 1) === CHAR_EXCLAMATION;
}

/**
 * Walk backwards from an ASCII double quote to any `[bc]?r#*` raw-string opener at or after
 * `minBound`.
 */
function adjustRawStringTrigger(line: string, quoteIdx: number, minBound: number): number {
    const prev = line.charCodeAt(quoteIdx - 1);
    if (prev !== CHAR_LOWER_R && prev !== CHAR_HASH) {
        return quoteIdx;
    }
    let pos = quoteIdx - 1;
    while (pos > minBound && line.charCodeAt(pos) === CHAR_HASH) {
        pos--;
    }
    if (line.charCodeAt(pos) !== CHAR_LOWER_R) {
        return quoteIdx;
    }
    if (pos > minBound) {
        const prefix = line.charCodeAt(pos - 1);
        if (prefix === CHAR_LOWER_B || prefix === CHAR_LOWER_C) {
            pos--;
        }
    }
    return isPrecededByIdentChar(line, pos) ? quoteIdx : pos;
}

/**
 * Advance `startIndex` to the next character that can trigger a comment, quote, or regex span.
 */
function advanceToNextTrigger(
    line: string,
    startIndex: number,
    triggerTable: Uint8Array,
    checkRawBacktrack: boolean,
): number {
    const len = line.length;
    for (let index = startIndex; index < len; index++) {
        const code = line.charCodeAt(index);
        const trig = triggerTable[code & 127];
        if (trig === 0 || code >= ASCII_TABLE_SIZE) continue;
        if (trig === TRIGGER_DIRECT) {
            if (checkRawBacktrack && code === CHAR_DOUBLE_QUOTE && index > startIndex) {
                return adjustRawStringTrigger(line, index, startIndex);
            }
            return index;
        }
        if (isExtendedTriggerHit(line, index, trig)) {
            return index;
        }
    }
    return len;
}

/**
 * Advance cursor position to next trigger when in normal code state, or to `nextPos` otherwise.
 */
function advanceMaskIndex(line: string, nextPos: number, state: MaskState): number {
    if (!isNormalMaskState(state)) return nextPos;
    return advanceToNextTrigger(line, nextPos, state.triggerTable, state.searchRe !== null);
}

/**
 * Checks if a line is completely enclosed inside a multi-line comment block.
 */
function isFullyCommentedLine(line: string, state: MaskState): boolean {
    if (state.quoteCode !== 0) return false;
    const close = state.close;
    if (state.inBlockComment && close.length > 0 && !line.includes(close)) {
        return true;
    }
    if (state.rawString !== null && !line.includes(DOUBLE_QUOTE_STR)) {
        return true;
    }
    return state.inHtmlComment && !line.includes(HTML_COMMENT_CLOSE);
}

const PREALLOC_SPACES_LEN = 512;
const PREALLOC_SPACES = ' '.repeat(PREALLOC_SPACES_LEN);

/**
 * Returns a string of spaces of the requested length using a pre-allocated slice when possible.
 */
function getSpaces(len: number): string {
    if (len <= 0) return '';
    if (len <= PREALLOC_SPACES_LEN) return PREALLOC_SPACES.slice(0, len);
    return ' '.repeat(len);
}

/**
 * Execute span masking starting from `startIndex` on `line`.
 */
function maskLineFromIndex(
    line: string,
    startIndex: number,
    state: MaskState,
    config: SourceMaskConfig,
): string {
    const len = line.length;
    let pieces: string[] | null = null;
    let lastCopied = 0;
    let index = startIndex;

    while (index < len) {
        const nextIdx = scanNextMaskSpan(line, index, state, config);
        if (nextIdx === -1) {
            index = advanceMaskIndex(line, index + 1, state);
            continue;
        }
        if (index < nextIdx) {
            if (pieces === null && nextIdx === len) {
                const prefix = index === 0 ? '' : line.slice(0, index);
                return prefix + getSpaces(len - index);
            }
            if (pieces === null) pieces = [];
            if (index > lastCopied) {
                pieces.push(line.slice(lastCopied, index));
            }
            pieces.push(getSpaces(nextIdx - index));
            lastCopied = nextIdx;
        }
        index = advanceMaskIndex(line, nextIdx, state);
    }

    if (pieces === null) return line;
    if (lastCopied < len) {
        pieces.push(line.slice(lastCopied));
    }
    return pieces.join('');
}

/**
 * Mask one raw line in place using contiguous span blanking to avoid array allocations.
 *
 * @param line - Raw source line without its trailing carriage return.
 * @param state - Masking state, mutated so multi-line constructs continue on later lines.
 * @param config - Comment and quote syntax of the language.
 * @returns A same-length copy whose comment and literal characters are spaces.
 */
function maskLine(line: string, state: MaskState, config: SourceMaskConfig): string {
    const len = line.length;
    if (len === 0) return line;
    if (isNormalMaskState(state)) {
        const searchRe = state.searchRe;
        if (searchRe !== null) {
            let firstTrigger = line.search(searchRe);
            if (firstTrigger === -1) return line;
            if (firstTrigger > 0 && line.charCodeAt(firstTrigger) === CHAR_DOUBLE_QUOTE) {
                firstTrigger = adjustRawStringTrigger(line, firstTrigger, 0);
            }
            return maskLineFromIndex(line, firstTrigger, state, config);
        }
        const firstTrigger = advanceToNextTrigger(line, 0, state.triggerTable, false);
        if (firstTrigger >= len) return line;
        return maskLineFromIndex(line, firstTrigger, state, config);
    }
    if (isFullyCommentedLine(line, state)) {
        return getSpaces(len);
    }
    return maskLineFromIndex(line, 0, state, config);
}
