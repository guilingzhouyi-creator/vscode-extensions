/**
 * Module: Fractal Git — Auto Review Gate Interlock Bridge
 * File Path: ts/gate-bridge.ts
 * Architecture Role: Bridges Fractal Git staging areas with the Auto code review gate,
 *   performing pre-commit AST slice checks and topological risk calculations.
 * Dependencies & Triggers: Triggered when an agent attempts to advance an in-pre-review workspace.
 * Responsibilities: Run deterministic AST and hygiene checks, compute scores,
 *   and enforce pass/fail gates.
 * Exit Semantics & Design Rationale: Enforces "tests passing != gate passing" axiom; rejects
 *   flawed code in under 10ms; adheres to CC <= 15 and Depth <= 4.
 */

import type { GateAuditVerdict, StagedFileEntry } from './contracts';

/** Maximum line length scanned inline before short-circuiting pathological single-line blobs. */
const MAX_INLINE_ALLOC_SCAN_CHARS = 1024 * 1024;

/** Bounded single-line TS/JS loop allocation match without nested quantifiers. */
const RE_TS_ALLOC_TOKEN = /\bnew\s+(?:Array|Object|Map|Set)\b/;

/** Bounded single-line Rust loop allocation match without nested quantifiers. */
const RE_RS_ALLOC_TOKEN = /\b(?:Vec::new|String::from|Box::new)\b|\bvec!\s*\[|\.(?:to_string|to_owned)\(\)|format!\(/;

/** Line-start detector for JS/TS and Rust loops (`for`, `while`, `loop`). */
const RE_LOOP_HEADER_START = /^(?:for|while|loop)(?:[\s({]|$)/;

/** Production Rust panic and unwrap patterns aligned with `FGT-ERR-001`. */
const RE_RS_PANIC_OR_UNWRAP = /\.(?:unwrap|expect)\s*\(|\b(?:panic!|todo!|unimplemented!)\s*\(/;

/** Code extensions eligible for loop-allocation scanning. */
const RE_CODE_EXTENSION = /\.(?:rs|ts|tsx|js|jsx|mjs|cjs)$/i;

/** Canonical 40-hex OID detector for gitlink mode `160000`. */
const RE_HEX_OID_40 = /^[0-9a-fA-F]{40}$/;

/**
 * Returns `true` when `text` contains only ASCII/Unicode whitespace without allocating a trimmed copy.
 */
function isWhitespaceOnly(text: string): boolean {
    for (let index = 0; index < text.length; index++) {
        const code = text.charCodeAt(index);
        if (code !== 0x20 && code !== 0x09 && code !== 0x0a && code !== 0x0d && code !== 0x0c && code !== 0x0b) {
            if (text.slice(index, index + 1).trim().length > 0) {
                return false;
            }
        }
    }
    return true;
}

/**
 * Iterates lines in `text` without allocating an array of all lines, passing each trimmed-CR line
 * to `visitor` until `visitor` returns `true` (early exit).
 */
function visitLines(text: string, visitor: (line: string) => boolean): boolean {
    let start = 0;
    while (start <= text.length) {
        const newline = text.indexOf('\n', start);
        const end = newline === -1 ? text.length : newline;
        const rawEnd = end > start && text.charCodeAt(end - 1) === 0x0d ? end - 1 : end;
        if (visitor(text.slice(start, rawEnd))) {
            return true;
        }
        if (newline === -1) {
            break;
        }
        start = newline + 1;
    }
    return false;
}

/**
 * Detects line-anchored Git conflict markers (`<<<<<<<`, `|||||||`, exact `=======`, `>>>>>>>`) in O(N) time,
 * matching `fg-gate::conflict_guard::scan_conflict_markers` without false positives on
 * Markdown/ASCII divider banners (`========`).
 */
function hasLineAnchoredConflictMarker(text: string): boolean {
    return visitLines(text, (line) => (
        line === '<<<<<<<' ||
        line.startsWith('<<<<<<< ') ||
        line === '|||||||' ||
        line.startsWith('||||||| ') ||
        line === '=======' ||
        line === '>>>>>>>' ||
        line.startsWith('>>>>>>> ')
    ));
}

function hasUnsafeOrReservedPath(filePath: string): boolean {
    const normalized = filePath.replace(/\\/g, '/').trim();
    if (normalized.length === 0 || normalized.startsWith('/')) {
        return true;
    }
    return normalized.split('/').some((seg) => {
        const lower = seg.toLowerCase();
        return seg.length === 0 || seg === '.' || seg === '..' || lower === '.git' || lower === '.taxis';
    });
}

function decodeTextStrict(content: Uint8Array | string): string | null {
    if (typeof content === 'string') {
        return content.includes('\0') ? null : content;
    }
    if (content.includes(0)) {
        return null;
    }
    try {
        return new TextDecoder('utf-8', { fatal: true }).decode(content);
    } catch {
        return null;
    }
}

function isRustTestFile(filePath: string): boolean {
    const norm = filePath.replace(/\\/g, '/').toLowerCase();
    return norm.includes('tests/') || norm.endsWith('_tests.rs') || norm.endsWith('/unit_tests.rs');
}

function scanRustProductionSafety(text: string, filePath: string, violations: string[]): void {
    if (isRustTestFile(filePath)) {
        return;
    }
    let pendingTestAttr = false;
    let inTestBlock = false;
    let testDepth = 0;
    let safetyProofPending = false;
    let foundErr = false;
    let foundUnsafe = false;

    visitLines(text, (line) => {
        const trimmed = line.trim();
        if (inTestBlock) {
            testDepth += braceBalance(trimmed);
            if (testDepth <= 0) {
                inTestBlock = false;
                testDepth = 0;
            }
            return false;
        }
        if (/^#\[cfg\(test\)\]/.test(trimmed)) {
            pendingTestAttr = true;
            return false;
        }
        if (pendingTestAttr && !trimmed.startsWith('#[')) {
            pendingTestAttr = false;
            if (/\bmod\s+[A-Za-z0-9_]+\s*\{|\bfn\s+[A-Za-z0-9_]+/.test(trimmed)) {
                inTestBlock = true;
                testDepth = braceBalance(trimmed);
                return false;
            }
        }
        if (/^\/\/[/!]?\s*SAFETY:/.test(trimmed)) {
            safetyProofPending = true;
            return false;
        }
        if (trimmed.startsWith('//') || trimmed.startsWith('/*') || trimmed.startsWith('*')) {
            return false;
        }
        if (!foundErr && RE_RS_PANIC_OR_UNWRAP.test(trimmed)) {
            foundErr = true;
            violations.push(`FGT-ERR-001: Unsafe unwrap/expect/panic call detected in production Rust file ${filePath}`);
        }
        if (!foundUnsafe && /\bunsafe\s*\{/.test(trimmed) && !safetyProofPending) {
            foundUnsafe = true;
            violations.push(`FGT-SAF-001: Undocumented unsafe block missing // SAFETY: proof in ${filePath}`);
        }
        safetyProofPending = false;
        return foundErr && foundUnsafe;
    });
}

/**
 * Counts `{` minus `}` brace balance on a single line.
 */
function braceBalance(line: string): number {
    let delta = 0;
    for (let index = 0; index < line.length; index++) {
        const ch = line.charCodeAt(index);
        if (ch === 0x7b) {
            delta += 1;
        } else if (ch === 0x7d) {
            delta -= 1;
        }
    }
    return delta;
}

/**
 * Linear-time O(N) detector for transient heap allocations inside loops, immune to ReDoS.
 */
function hasLoopHeapAllocation(text: string, isRust: boolean): boolean {
    if (text.length > MAX_INLINE_ALLOC_SCAN_CHARS) {
        return false;
    }
    const allocToken = isRust ? RE_RS_ALLOC_TOKEN : RE_TS_ALLOC_TOKEN;
    let inLoop = false;
    let loopBraceDepth = 0;

    return visitLines(text, (line) => {
        const trimmed = line.trim();
        if (!inLoop && RE_LOOP_HEADER_START.test(trimmed)) {
            inLoop = true;
            loopBraceDepth = braceBalance(trimmed);
            if (loopBraceDepth > 0 && allocToken.test(trimmed)) {
                return true;
            }
            if (loopBraceDepth <= 0 && trimmed.includes('}')) {
                inLoop = false;
                loopBraceDepth = 0;
            }
            return false;
        }
        if (!inLoop) {
            return false;
        }
        if (allocToken.test(trimmed)) {
            return true;
        }
        loopBraceDepth += braceBalance(trimmed);
        if (loopBraceDepth <= 0) {
            inLoop = false;
            loopBraceDepth = 0;
        }
        return false;
    });
}

/**
 * Checks a single staged file against hygiene and zero-allocation constraints.
 *
 * @param file - Staged file entry to inspect.
 * @param violations - Mutable array accumulating violation strings.
 */
function auditSingleFile(file: StagedFileEntry, violations: string[]): void {
    if (hasUnsafeOrReservedPath(file.path)) {
        violations.push(`FGT-GAT-001: Illegal or reserved repository path detected at ${file.path}`);
    }
    const rawLen = typeof file.content === 'string' ? file.content.length : file.content.byteLength;
    if (rawLen === 0) {
        violations.push(`FGT-GAT-001: Empty physical file detected at ${file.path}`);
        return;
    }
    const text = decodeTextStrict(file.content);
    if (text === null) {
        if (file.mode === '160000') {
            violations.push(`FGT-GAT-001: Invalid gitlink OID payload at ${file.path}`);
        }
        return;
    }
    if (file.mode === '160000') {
        if (!RE_HEX_OID_40.test(text.trim())) {
            violations.push(`FGT-GAT-001: Invalid 40-hex gitlink OID at ${file.path}`);
        }
        return;
    }
    if (isWhitespaceOnly(text)) {
        violations.push(`FGT-GAT-001: Whitespace-only physical file detected at ${file.path}`);
        return;
    }
    if (hasLineAnchoredConflictMarker(text)) {
        violations.push(`FGT-GAT-001: Unresolved Git conflict marker detected in ${file.path}`);
    }
    const isRust = file.path.endsWith('.rs');
    if (RE_CODE_EXTENSION.test(file.path) && hasLoopHeapAllocation(text, isRust)) {
        violations.push(`FGT-PRF-001: Transient heap allocation detected inside loop in ${file.path}`);
    }
    if (isRust) {
        scanRustProductionSafety(text, file.path, violations);
    }
}

/**
 * Validates staged files against strict Auto review gate constraints.
 *
 * @param files - Readonly array of candidate files staged in the pre-review zone.
 * @returns Comprehensive gate verdict with score, violation list, and escalation flag.
 */
export function verifyPreReviewZone(files: readonly StagedFileEntry[]): GateAuditVerdict {
    const startMs = Date.now();
    const violations: string[] = [];

    for (const file of files) {
        auditSingleFile(file, violations);
    }

    const passed = violations.length === 0;
    const score = passed ? 100.0 : Math.max(0, 100.0 - violations.length * 20.0);
    const shouldEscalateToL3A = violations.some(
        (v) => v.startsWith('FGT-GAT-001') || v.startsWith('FGT-ERR-001') || v.startsWith('FGT-SAF-001')
    );

    return {
        passed,
        score,
        violations,
        shouldEscalateToL3A,
        auditDurationMs: Date.now() - startMs,
    };
}
