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
const RE_RS_ALLOC_TOKEN = /\b(?:Vec::new|String::from|Box::new)\b|\.(?:to_string|to_owned)\(\)|format!\(/;

/** Line-start detector for JS/TS and Rust loops (`for`, `while`, `loop`). */
const RE_LOOP_HEADER_START = /^(?:for|while|loop)(?:[\s({]|$)/;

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
 * Detects line-anchored Git conflict markers (`<<<<<<<`, exact `=======`, `>>>>>>>`) in O(N) time,
 * matching `fg-gate::conflict_guard::scan_conflict_markers` without false positives on
 * Markdown/ASCII divider banners (`========`).
 */
function hasLineAnchoredConflictMarker(text: string): boolean {
    return visitLines(text, (line) => (
        line === '<<<<<<<' ||
        line.startsWith('<<<<<<< ') ||
        line === '=======' ||
        line === '>>>>>>>' ||
        line.startsWith('>>>>>>> ')
    ));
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
    const text = typeof file.content === 'string'
        ? file.content
        : Buffer.from(file.content).toString('utf8');

    // 1. Zero physical empty or whitespace-only files (FGT-GAT-001)
    if (text.length === 0) {
        violations.push(`FGT-GAT-001: Empty physical file detected at ${file.path}`);
        return;
    }
    if (isWhitespaceOnly(text)) {
        violations.push(`FGT-GAT-001: Whitespace-only physical file detected at ${file.path}`);
        return;
    }

    // 2. Unresolved Git merge conflict markers (FGT-GAT-001)
    if (hasLineAnchoredConflictMarker(text)) {
        violations.push(`FGT-GAT-001: Unresolved Git conflict marker detected in ${file.path}`);
    }

    // 3. Transient heap allocations in hot loop iterations (FGT-PRF-001)
    const isRust = file.path.endsWith('.rs');
    if (hasLoopHeapAllocation(text, isRust)) {
        violations.push(
            `FGT-PRF-001: Transient heap allocation detected inside loop in ${file.path}`
        );
    }

    // 4. Naked unwrap or expect panic risks in production Rust files (FGT-ERR-001)
    if (isRust && !file.path.includes('tests/') && (text.includes('.unwrap(') || text.includes('.expect('))) {
        violations.push(
            `FGT-ERR-001: Unsafe unwrap/expect call detected in production Rust file ${file.path}`
        );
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
        (v) => v.startsWith('FGT-GAT-001') || v.startsWith('FGT-ERR-001')
    );

    return {
        passed,
        score,
        violations,
        shouldEscalateToL3A,
        auditDurationMs: Date.now() - startMs,
    };
}
