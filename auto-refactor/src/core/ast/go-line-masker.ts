/**
 * Module: Core Engine — Go Source Line Comment & Literal Masker
 * File Path: src/core/ast/go-line-masker.ts
 * Architecture Role: Lexical line masking helper consumed by go-adapter-parser.ts to strip
 *   single-line/block comments and neutralize string, rune, and raw backtick literals while
 *   preserving column alignment for brace and control-flow tracking.
 * Dependencies & Triggers: Zero external dependencies; invoked per line by GoAdapter parser.
 * Responsibilities:
 *   1. Resume multi-line block comment and raw backtick string state across lines;
 *   2. Scan escaped double-quoted strings, rune literals, and raw backtick literals;
 *   3. Produce column-aligned code-without-strings and code-with-strings views.
 * Exit Semantics & Design Rationale: Pure state-machine helper mutating only the caller's
 *   multi-line comment/raw-string cursor flags; never throws on malformed or unterminated literals.
 */

const BLOCK_COMMENT_END = '*/';

/** Minimal multi-line lexical state mutated across consecutive Go source lines. */
export interface GoLineMaskState {
    /** Inside a `/* ... *\/` block comment. */
    inBlockComment: boolean;
    /** Inside a multi-line raw backtick string literal. */
    inRawString?: boolean;
}

/** Dual masked representations of a single Go source line. */
export interface MaskedGoLine {
    /** Code with comments stripped and string/rune contents blanked out. */
    codeNoStrings: string;
    /** Trimmed code with comments stripped and string literals preserved. */
    codeWithStrings: string;
    /** True when the line contains only whitespace or comments. */
    isCommentOnly: boolean;
}

function scanQuotedLiteral(
    rawLine: string,
    startIdx: number,
    quote: string,
): { endIdx: number; closed: boolean } {
    if (quote === '`') {
        const closeIdx = rawLine.indexOf('`', startIdx + 1);
        return closeIdx === -1
            ? { endIdx: rawLine.length - 1, closed: false }
            : { endIdx: closeIdx, closed: true };
    }
    let idx = startIdx + 1;
    while (idx < rawLine.length) {
        if (rawLine[idx] === '\\') {
            idx += 2;
            continue;
        }
        if (rawLine[idx] === quote) {
            return { endIdx: idx, closed: true };
        }
        idx++;
    }
    return { endIdx: rawLine.length - 1, closed: true };
}

function resumeMultilineLexState(
    rawLine: string,
    state: GoLineMaskState,
): { startIdx: number; earlyResult?: MaskedGoLine } {
    if (state.inBlockComment) {
        const endIdx = rawLine.indexOf(BLOCK_COMMENT_END);
        if (endIdx === -1) {
            return {
                startIdx: rawLine.length,
                earlyResult: { codeNoStrings: '', codeWithStrings: '', isCommentOnly: true },
            };
        }
        state.inBlockComment = false;
        return { startIdx: endIdx + 2 };
    }
    if (state.inRawString) {
        const endIdx = rawLine.indexOf('`');
        if (endIdx === -1) {
            return {
                startIdx: rawLine.length,
                earlyResult: { codeNoStrings: '', codeWithStrings: rawLine, isCommentOnly: false },
            };
        }
        state.inRawString = false;
        return { startIdx: endIdx + 1 };
    }
    return { startIdx: 0 };
}

function formatMaskedLiteral(quote: string, span: number, closed: boolean): string {
    if (quote === "'") return ' '.repeat(span);
    return `${quote}${' '.repeat(Math.max(0, span - 2))}${closed ? quote : ''}`;
}

const QUOTE_CHARS = new Set(['"', "'", '`']);

interface GoLineMaskCursor {
    idx: number;
    noStr: string;
    withStr: string;
    done: boolean;
}

function findBlockCommentClose(rawLine: string, openIdx: number): number {
    const closeIdx = rawLine.indexOf(BLOCK_COMMENT_END, openIdx + 2);
    return closeIdx === -1 ? -1 : closeIdx + 2;
}

function handleInlineBlockComment(
    rawLine: string,
    state: GoLineMaskState,
    cursor: GoLineMaskCursor,
): void {
    const closeEnd = findBlockCommentClose(rawLine, cursor.idx);
    if (closeEnd === -1) {
        state.inBlockComment = true;
        cursor.done = true;
        return;
    }
    const spaces = ' '.repeat(closeEnd - cursor.idx);
    cursor.noStr += spaces;
    cursor.withStr += spaces;
    cursor.idx = closeEnd;
}

function handleQuotedSegment(
    rawLine: string,
    quote: string,
    state: GoLineMaskState,
    cursor: GoLineMaskCursor,
): void {
    const scanned = scanQuotedLiteral(rawLine, cursor.idx, quote);
    const span = scanned.endIdx - cursor.idx + 1;
    cursor.withStr += rawLine.slice(cursor.idx, scanned.endIdx + 1);
    cursor.noStr += formatMaskedLiteral(quote, span, scanned.closed);
    if (quote === '`' && !scanned.closed) {
        state.inRawString = true;
        cursor.done = true;
        return;
    }
    cursor.idx = scanned.endIdx + 1;
}

function stepGoMaskChar(rawLine: string, state: GoLineMaskState, cursor: GoLineMaskCursor): void {
    const ch = rawLine[cursor.idx];
    const next = rawLine[cursor.idx + 1];
    if (ch === '/' && next === '/') {
        cursor.done = true;
        return;
    }
    if (ch === '/' && next === '*') {
        handleInlineBlockComment(rawLine, state, cursor);
        return;
    }
    if (QUOTE_CHARS.has(ch)) {
        handleQuotedSegment(rawLine, ch, state, cursor);
        return;
    }
    cursor.noStr += ch;
    cursor.withStr += ch;
    cursor.idx++;
}

/**
 * Strip comments and mask string/rune literals on a single Go source line while preserving offsets.
 *
 * @param rawLine - Raw source line.
 * @param state - Mutable parse context tracking multi-line comments and raw strings.
 * @returns Masked code views and comment-only indicator.
 */
export function maskGoLine(rawLine: string, state: GoLineMaskState): MaskedGoLine {
    const resumed = resumeMultilineLexState(rawLine, state);
    if (resumed.earlyResult) return resumed.earlyResult;

    const padding = ' '.repeat(resumed.startIdx);
    const cursor: GoLineMaskCursor = {
        idx: resumed.startIdx,
        noStr: padding,
        withStr: padding,
        done: false,
    };
    while (cursor.idx < rawLine.length && !cursor.done) {
        stepGoMaskChar(rawLine, state, cursor);
    }

    const trimmedWithStr = cursor.withStr.trim();
    return {
        codeNoStrings: cursor.noStr,
        codeWithStrings: trimmedWithStr,
        isCommentOnly: trimmedWithStr.length === 0,
    };
}
