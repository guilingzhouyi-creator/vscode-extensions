/**
 * Module: Static Analysis Engine — Simplification Line-Check Helpers
 * File Path: src/analyzers/simplify-linecheck.ts
 * Architecture Role: Extracted line-based heuristic rules for the simplify analyzer;
 *   lives in a separate file to keep the main analyzer under the large-file threshold
 *   and to keep each rule's cyclomatic complexity manageable
 * Dependencies & Triggers: Called from SimplifyAnalyzer.scanContent(); needs the
 *   shared Issue type, analyzer id constant, and severity level from core types
 * Responsibilities: Detect redundant `else` after terminating statements (SIM-ELSE-001);
 *   detect simplifiable boolean return patterns (SIM-BOOL-001); detect consecutive
 *   if-return guard-clause patterns at function start (SIM-GUARD-001)
 * Exit Semantics & Design Rationale: Pure functions that mutate the issues array
 *   in-place; every rule defaults to "on" but respects the per-rule opt-out flag.
 *   False negatives are preferred over false positives — patterns are only reported
 *   when the heuristic is highly confident.
 */
import { SEVERITY_INFO, type Severity, type Issue, type AgentActionType } from '../core/types';
import { ANALYZER_SIMPLIFY } from '../core/scoring/dimension-literals';
import { REGEX } from '../core/constants';
import { createLineIssue } from '../core/rules/diagnostic-catalog';
import {
    isCommentOrBlankLine,
    calculateIndentWidth,
    findMatchingBraceInLines,
    advancePastBlanksAndComments,
    findLastMeaningfulLine,
    countMeaningfulStatements,
} from '../core/ast/block-scope-utils';
import type { SimplifyOptions } from './simplify';

const DEFAULT_MAX_GUARD_NESTING = 3;
const MAX_HEADER_SEARCH_LINES = 5;
const DEFAULT_MIN_COMMENTED_CODE_LINES = 3;

const RULE_SIM_ELSE_001 = 'SIM-ELSE-001';
const RULE_SIM_BOOL_001 = 'SIM-BOOL-001';
const RULE_SIM_GUARD_001 = 'SIM-GUARD-001';
const RULE_SIM_COMC_001 = 'SIM-COMC-001';

const ACTION_SIMPLIFY_CONTROL_FLOW: AgentActionType = 'simplify_control_flow';
const ACTION_REPLACE_TOKEN: AgentActionType = 'replace_token';
const ACTION_CODE_SIM_003 = 'AR:SIM:003';
const ACTION_CODE_SIM_011 = 'AR:SIM:011';
const ACTION_CODE_SIM_012 = 'AR:SIM:012';
const ACTION_CODE_SIM_013 = 'AR:SIM:013';

const CHAR_SLASH = 47;
const CHAR_HASH = 35;
const CHAR_ASTERISK = 42;
const PREFIX_SLASH_SLASH = '//';
const CODE_SHAPED_RE =
    /^(?:def|class|function|fn|func|return|raise|throw|import|from|if|for|while|switch|try|except|catch|with|const|let|var|public|private|protected|async|await|yield|break|continue|else|elif|namespace|using|struct|enum|interface)\b/;

const PATTERNS = {
    braceElse: 'brace-if-terminating-else',
    pythonElse: 'python-if-terminating-else',
    ternaryBool: 'ternary-boolean-return',
    singleLineIfBool: 'single-line-if-boolean-return',
    blockIfNoElse: 'block-if-boolean-return-no-else',
    ifElseBlocks: 'if-else-boolean-return-blocks',
    pyIfElseBool: 'python-if-else-boolean-return',
    pyIfBoolNoElse: 'python-if-boolean-return-no-else',
} as const;

const PREFIX_HASH = '#';

const LEADING_CLOSE_BRACE_RE = /^\s*\}\s*/;
const ELSE_START_RE = /^else\b/;
const PY_TERMINATING_RE = /^(?:return|raise|break|continue)\b/;
const PY_ELSE_ELIF_RE = /^(else|elif)\b/;
const TERNARY_BOOL_CAPTURE_RE = /return\s+(.+?)\?\s*(true|false)\s*:\s*(true|false)/;
const BLOCK_IF_OPEN_RE = /^if\s*\((.+)\)\s*\{\s*$/;
const PY_ELSE_COLON_RE = /^else\s*:/;
const PY_RETURN_BOOL_EXACT_RE = /^return\s+(True|False)\s*$/;
const GUARD_INLINE_RETURN_RE = /^if\s*\([^)]*\)\s*(?:return|throw)\b/;
const GUARD_BLOCK_IF_RE = /^if\s*\([^)]*\)\s*\{\s*$/;
const TERM_RETURN_THROW_RE = /^(?:return|throw)\b/;
const FN_HEADER_RE = /\b(?:function|fn|func)\s+[A-Za-z_]\w*/;
const PY_RETURN_OR_RAISE_RE = /^(?:return|raise)\b/;

const SIMPLIFY_ACTIONABLE_MAP: Record<
    string,
    { action: AgentActionType; code: string; safeToAutomate: boolean }
> = {
    [RULE_SIM_COMC_001]: {
        action: ACTION_REPLACE_TOKEN,
        code: ACTION_CODE_SIM_003,
        safeToAutomate: false,
    },
    [RULE_SIM_ELSE_001]: {
        action: ACTION_SIMPLIFY_CONTROL_FLOW,
        code: ACTION_CODE_SIM_011,
        safeToAutomate: false,
    },
    [RULE_SIM_BOOL_001]: {
        action: ACTION_SIMPLIFY_CONTROL_FLOW,
        code: ACTION_CODE_SIM_012,
        safeToAutomate: false,
    },
    [RULE_SIM_GUARD_001]: {
        action: ACTION_SIMPLIFY_CONTROL_FLOW,
        code: ACTION_CODE_SIM_013,
        safeToAutomate: false,
    },
};

/**
 * Specification contract defining a simplification defect occurrence,
 * including rule ID, target source span, descriptive explanation, and diagnostic payload.
 */
interface SimplifyIssueSpec {
    readonly rule: string;
    readonly file: string;
    readonly startLine: number;
    readonly endLine: number;
    readonly severity?: Severity;
    readonly message: string;
    readonly suggestion: string;
    readonly detail: Record<string, unknown>;
}

/**
 * Line-level inspection context aggregating source lines, normalized file path,
 * and target output issue collection.
 */
interface LineAuditContext {
    readonly lines: string[];
    readonly file: string;
    readonly issues: Issue[];
}

/**
 * Factory creating canonical Issue entities enriched with actionable refactoring metadata
 * and physical source coordinates.
 */
function makeIssue(spec: SimplifyIssueSpec): Issue {
    const mapped = SIMPLIFY_ACTIONABLE_MAP[spec.rule];
    const actionable = mapped
        ? {
              action: mapped.action,
              code: mapped.code,
              safeToAutomate: mapped.safeToAutomate,
          }
        : undefined;

    const issue = createLineIssue(ANALYZER_SIMPLIFY, spec.file, {
        lineIdx: Math.max(0, spec.startLine - 1),
        rule: spec.rule,
        severity: spec.severity ?? SEVERITY_INFO,
        message: spec.message,
        detail: spec.detail,
        suggestion: spec.suggestion,
    });
    issue.location = {
        file: spec.file,
        start: { line: spec.startLine, column: 1 },
        end: { line: spec.endLine, column: 1 },
    };
    if (actionable) {
        issue.actionable = actionable;
    }
    return issue;
}

function hasSubstr(text: string, token: string): boolean {
    return text.length >= token.length && text.indexOf(token) !== -1;
}

// ─── SIM-ELSE-001 ───────────────────────────────────────────────────────────

const ELSE_MSG =
    'Redundant `else` after terminating statement — the `if` block always returns/exits, so `else` can be flattened.';
const ELSE_SUGGESTION = 'Remove the `else` keyword and de-indent its body to reduce nesting.';

function resolveBraceElseLine(lines: string[], closeIdx: number): number {
    const closeLine = lines[closeIdx];
    if (
        hasSubstr(closeLine, 'else') &&
        ELSE_START_RE.test(closeLine.replace(LEADING_CLOSE_BRACE_RE, ''))
    ) {
        return closeIdx;
    }
    const nextIdx = advancePastBlanksAndComments(lines, closeIdx + 1);
    if (nextIdx >= lines.length || !REGEX.SYNTAX.ELSE_CLAUSE.test(lines[nextIdx])) {
        return -1;
    }
    return nextIdx;
}

/**
 * Scans brace-delimited languages (TypeScript, JavaScript, C#, etc.) to detect redundant
 * `else` blocks following guaranteed terminating branches (return, throw, break, continue).
 */
function auditRedundantElseBrace(lines: string[], file: string, issues: Issue[]): void {
    for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
        const line = lines[lineIndex];
        if (!hasSubstr(line, 'if') || !hasSubstr(line, '{') || !REGEX.SYNTAX.IF_OPEN.test(line)) {
            continue;
        }

        const closeIdx = findMatchingBraceInLines(lines, lineIndex);
        if (closeIdx === -1 || closeIdx <= lineIndex) continue;

        const elseLineIdx = resolveBraceElseLine(lines, closeIdx);
        if (elseLineIdx === -1) continue;

        const lastStmtIdx = findLastMeaningfulLine(lines, lineIndex + 1, closeIdx - 1);
        if (lastStmtIdx === -1 || !REGEX.SYNTAX.TERMINATING_STMT.test(lines[lastStmtIdx].trim())) {
            continue;
        }

        issues.push(
            makeIssue({
                rule: RULE_SIM_ELSE_001,
                file,
                startLine: lineIndex + 1,
                endLine: elseLineIdx + 1,
                message: ELSE_MSG,
                suggestion: ELSE_SUGGESTION,
                detail: { pattern: PATTERNS.braceElse },
            }),
        );
    }
}

function findPythonIfBodyEnd(lines: string[], start: number, ifIndent: number): number {
    let lastStmtIdx = -1;
    let bodyLineIndex = start;
    while (bodyLineIndex < lines.length) {
        const trimmed = lines[bodyLineIndex].trim();
        if (trimmed === '' || trimmed.startsWith(PREFIX_HASH)) {
            bodyLineIndex++;
            continue;
        }
        if (calculateIndentWidth(lines[bodyLineIndex]) <= ifIndent) break;
        lastStmtIdx = bodyLineIndex;
        bodyLineIndex++;
    }
    return lastStmtIdx;
}

function findPythonTerminatingElse(lines: string[], lastStmtIdx: number, ifIndent: number): number {
    const lastStmt = lines[lastStmtIdx].trim();
    if (!PY_TERMINATING_RE.test(lastStmt)) return -1;
    const searchLineIndex = advancePastBlanksAndComments(lines, lastStmtIdx + 1);
    if (
        searchLineIndex >= lines.length ||
        calculateIndentWidth(lines[searchLineIndex]) !== ifIndent
    )
        return -1;
    return PY_ELSE_ELIF_RE.test(lines[searchLineIndex].trim()) ? searchLineIndex : -1;
}

/**
 * Scans Python source code using indentation heuristics to locate redundant `else` / `elif`
 * blocks following guaranteed terminating return or raise statements.
 */
function auditRedundantElsePython(lines: string[], file: string, issues: Issue[]): void {
    for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
        const ifMatch = REGEX.SYNTAX.PYTHON_IF_HEADER.exec(lines[lineIndex]);
        if (!ifMatch) continue;
        const ifIndent = ifMatch[1].length;

        const lastStmtIdx = findPythonIfBodyEnd(lines, lineIndex + 1, ifIndent);
        if (lastStmtIdx === -1) continue;

        const elseLineIndex = findPythonTerminatingElse(lines, lastStmtIdx, ifIndent);
        if (elseLineIndex === -1) continue;

        issues.push(
            makeIssue({
                rule: RULE_SIM_ELSE_001,
                file,
                startLine: lineIndex + 1,
                endLine: elseLineIndex + 1,
                message: ELSE_MSG,
                suggestion: ELSE_SUGGESTION,
                detail: { pattern: PATTERNS.pythonElse },
            }),
        );
    }
}

/**
 * Audits source code lines for redundant else blocks after terminating statements.
 *
 * @param lines - Source lines collection to inspect for terminating else constructs.
 * @param file - Target source file path.
 * @param opts - Simplification options governing redundant else rule activation.
 * @param issues - Output collector for emitted redundant else issues.
 */
export function auditRedundantElse(
    lines: string[],
    file: string,
    opts: SimplifyOptions,
    issues: Issue[],
): void {
    if (opts.checkRedundantElse === false) return;
    if (file.endsWith('.py')) {
        auditRedundantElsePython(lines, file, issues);
        return;
    }
    auditRedundantElseBrace(lines, file, issues);
}

// ─── SIM-BOOL-001 ───────────────────────────────────────────────────────────

const BOOL_MSG_IFELSE =
    'Boolean return can be simplified — return the condition directly instead of `if/else`.';
const BOOL_MSG_IF =
    'Boolean return can be simplified — return the condition directly instead of `if`.';
const BOOL_MSG_TERNARY =
    'Boolean return can be simplified — return the condition directly instead of ternary.';
const BOOL_SUGGESTION = 'Replace with `return <condition>;` for cleaner code.';

/**
 * Records a SIM-BOOL-001 violation indicating that a conditional branch returns boolean literals
 * and can be reduced directly to the governing predicate.
 */
function emitBooleanIssue(
    context: LineAuditContext,
    span: readonly [number, number],
    message: string,
    pattern: string,
): void {
    context.issues.push(
        makeIssue({
            rule: RULE_SIM_BOOL_001,
            file: context.file,
            startLine: span[0],
            endLine: span[1],
            message,
            suggestion: BOOL_SUGGESTION,
            detail: { pattern },
        }),
    );
}

/**
 * Inspects source lines for ternary expressions returning literal booleans
 * (e.g. `return cond ? true : false`).
 */
function checkTernaryBoolReturnLine(
    context: LineAuditContext,
    line: string,
    lineIndex: number,
): void {
    if (!line.includes('?') || !REGEX.SYNTAX.TERNARY_BOOL_RETURN.test(line)) return;
    const match = line.match(TERNARY_BOOL_CAPTURE_RE);
    if (!match || match[2] === match[3]) return;
    emitBooleanIssue(
        context,
        [lineIndex + 1, lineIndex + 1],
        BOOL_MSG_TERNARY,
        PATTERNS.ternaryBool,
    );
}

function checkInlineBoolReturnLine(
    context: LineAuditContext,
    trimmed: string,
    lineIndex: number,
): boolean {
    const match = REGEX.SYNTAX.INLINE_IF_BOOL_RETURN.exec(trimmed);
    if (!match) return false;
    const ifBool = match[2] === 'true';
    const searchLineIndex = advancePastBlanksAndComments(context.lines, lineIndex + 1);
    if (searchLineIndex >= context.lines.length) return true;
    const nextBool = REGEX.SYNTAX.RETURN_BOOL.exec(context.lines[searchLineIndex].trim());
    if (!nextBool || ifBool === (nextBool[1] === 'true')) return true;

    emitBooleanIssue(
        context,
        [lineIndex + 1, searchLineIndex + 1],
        BOOL_MSG_IF,
        PATTERNS.singleLineIfBool,
    );
    return true;
}

function findElseBodyStart(lines: string[], closeIdx: number): number {
    const closeLine = lines[closeIdx];
    if (
        closeLine.includes('else') &&
        ELSE_START_RE.test(closeLine.replace(LEADING_CLOSE_BRACE_RE, ''))
    ) {
        return closeIdx;
    }
    const nextIdx = advancePastBlanksAndComments(lines, closeIdx + 1);
    return nextIdx < lines.length && REGEX.SYNTAX.ELSE_CLAUSE.test(lines[nextIdx]) ? nextIdx : -1;
}

interface BlockIfCheckSpec {
    readonly context: LineAuditContext;
    readonly lineIndex: number;
    readonly closeIdx: number;
    readonly ifBool: boolean;
}

function checkBlockIfNoElse(spec: BlockIfCheckSpec): void {
    const searchLineIndex = advancePastBlanksAndComments(spec.context.lines, spec.closeIdx + 1);
    if (searchLineIndex >= spec.context.lines.length) return;
    const nextBool = REGEX.SYNTAX.RETURN_BOOL.exec(spec.context.lines[searchLineIndex].trim());
    if (!nextBool || spec.ifBool === (nextBool[1] === 'true')) return;

    emitBooleanIssue(
        spec.context,
        [spec.lineIndex + 1, searchLineIndex + 1],
        BOOL_MSG_IF,
        PATTERNS.blockIfNoElse,
    );
}

interface BlockIfElseSpec {
    readonly context: LineAuditContext;
    readonly lineIndex: number;
    readonly elseBodyStart: number;
    readonly ifBool: boolean;
}

function checkBlockIfElse(spec: BlockIfElseSpec): void {
    const elseCloseIdx = findMatchingBraceInLines(spec.context.lines, spec.elseBodyStart);
    if (elseCloseIdx === -1) return;

    const elseLastIdx = findLastMeaningfulLine(
        spec.context.lines,
        spec.elseBodyStart + 1,
        elseCloseIdx - 1,
    );
    if (elseLastIdx === -1) return;
    const elseBoolMatch = REGEX.SYNTAX.RETURN_BOOL.exec(spec.context.lines[elseLastIdx].trim());
    if (!elseBoolMatch) return;
    const elseBool = elseBoolMatch[1] === 'true';
    if (spec.ifBool === elseBool) return;

    if (countMeaningfulStatements(spec.context.lines, spec.elseBodyStart + 1, elseCloseIdx) !== 1)
        return;

    emitBooleanIssue(
        spec.context,
        [spec.lineIndex + 1, elseCloseIdx + 1],
        BOOL_MSG_IFELSE,
        PATTERNS.ifElseBlocks,
    );
}

function checkBlockBoolReturnLine(
    context: LineAuditContext,
    trimmed: string,
    lineIndex: number,
): void {
    if (!BLOCK_IF_OPEN_RE.test(trimmed)) return;

    const closeIdx = findMatchingBraceInLines(context.lines, lineIndex);
    if (closeIdx === -1) return;

    const lastStmtIdx = findLastMeaningfulLine(context.lines, lineIndex + 1, closeIdx - 1);
    if (lastStmtIdx === -1) return;
    const ifBoolMatch = REGEX.SYNTAX.RETURN_BOOL.exec(context.lines[lastStmtIdx].trim());
    if (!ifBoolMatch) return;
    const ifBool = ifBoolMatch[1] === 'true';

    if (countMeaningfulStatements(context.lines, lineIndex + 1, closeIdx) !== 1) return;

    const elseBodyStart = findElseBodyStart(context.lines, closeIdx);
    if (elseBodyStart === -1) {
        checkBlockIfNoElse({ context, lineIndex, closeIdx, ifBool });
    } else {
        checkBlockIfElse({ context, lineIndex, elseBodyStart, ifBool });
    }
}

function auditBraceBoolReturnSinglePass(context: LineAuditContext): void {
    const lines = context.lines;
    for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
        const line = lines[lineIndex];
        if (hasSubstr(line, '?')) {
            checkTernaryBoolReturnLine(context, line, lineIndex);
        }
        if (!hasSubstr(line, 'if')) continue;
        const trimmed = line.trim();
        if (
            hasSubstr(trimmed, 'return') &&
            checkInlineBoolReturnLine(context, trimmed, lineIndex)
        ) {
            continue;
        }
        if (hasSubstr(trimmed, '{')) {
            checkBlockBoolReturnLine(context, trimmed, lineIndex);
        }
    }
}

function findPythonBlockEnd(lines: string[], start: number, ifIndent: number): number {
    let searchIndex = start;
    while (searchIndex < lines.length) {
        const trimmed = lines[searchIndex].trim();
        if (trimmed === '' || trimmed.startsWith(PREFIX_HASH)) {
            searchIndex++;
            continue;
        }
        if (calculateIndentWidth(lines[searchIndex]) <= ifIndent) break;
        searchIndex++;
    }
    return searchIndex;
}

interface PythonBoolCheckSpec {
    readonly context: LineAuditContext;
    readonly lineIndex: number;
    readonly blockEndIndex: number;
    readonly ifIndent: number;
    readonly ifBool: boolean;
}

function auditPyBoolWithElse(spec: PythonBoolCheckSpec): void {
    const searchLineIndex = advancePastBlanksAndComments(
        spec.context.lines,
        spec.blockEndIndex + 1,
    );
    if (
        searchLineIndex >= spec.context.lines.length ||
        calculateIndentWidth(spec.context.lines[searchLineIndex]) <= spec.ifIndent
    )
        return;
    const elseBoolMatch = REGEX.PYTHON.RETURN_BOOL.exec(spec.context.lines[searchLineIndex].trim());
    if (!elseBoolMatch || spec.ifBool === (elseBoolMatch[1] === 'True')) return;

    emitBooleanIssue(
        spec.context,
        [spec.lineIndex + 1, spec.blockEndIndex + 1],
        BOOL_MSG_IFELSE,
        PATTERNS.pyIfElseBool,
    );
}

interface PyNoElseSpec {
    readonly context: LineAuditContext;
    readonly lineIndex: number;
    readonly blockEndIndex: number;
    readonly afterTrimmed: string;
    readonly ifBool: boolean;
}

function auditPyBoolNoElse(spec: PyNoElseSpec): void {
    const afterBool = REGEX.PYTHON.RETURN_BOOL.exec(spec.afterTrimmed);
    if (!afterBool || spec.ifBool === (afterBool[1] === 'True')) return;

    emitBooleanIssue(
        spec.context,
        [spec.lineIndex + 1, spec.blockEndIndex + 1],
        BOOL_MSG_IF,
        PATTERNS.pyIfBoolNoElse,
    );
}

function auditPythonBoolReturn(context: LineAuditContext): void {
    for (let lineIndex = 0; lineIndex < context.lines.length; lineIndex++) {
        const raw = context.lines[lineIndex];
        if (!hasSubstr(raw, 'if')) continue;
        const trimmed = raw.trim();
        if (!REGEX.PYTHON.IF_STMT.test(trimmed)) continue;

        const ifIndent = calculateIndentWidth(raw);
        const bodyLineIndex = advancePastBlanksAndComments(context.lines, lineIndex + 1);
        if (
            bodyLineIndex >= context.lines.length ||
            calculateIndentWidth(context.lines[bodyLineIndex]) <= ifIndent
        )
            continue;

        const bodyTrimmed = context.lines[bodyLineIndex].trim();
        const boolMatch = REGEX.PYTHON.RETURN_BOOL.exec(bodyTrimmed);
        if (!boolMatch) continue;
        const ifBool = boolMatch[1] === 'True';

        const blockEndIndex = findPythonBlockEnd(context.lines, bodyLineIndex + 1, ifIndent);
        if (
            blockEndIndex >= context.lines.length ||
            calculateIndentWidth(context.lines[blockEndIndex]) !== ifIndent
        )
            continue;

        const afterTrimmed = context.lines[blockEndIndex].trim();
        if (PY_ELSE_COLON_RE.test(afterTrimmed)) {
            auditPyBoolWithElse({ context, lineIndex, blockEndIndex, ifIndent, ifBool });
        } else if (PY_RETURN_BOOL_EXACT_RE.test(afterTrimmed)) {
            auditPyBoolNoElse({ context, lineIndex, blockEndIndex, afterTrimmed, ifBool });
        }
    }
}

/**
 * Audits source code lines for verbose boolean return patterns that can be simplified.
 *
 * @param lines - Source text decomposed into discrete lines for inspection.
 * @param file - Relative path of the target code artifact.
 * @param opts - Configuration options governing boolean return checks.
 * @param issues - Mutable collection accumulating detected issues.
 */
export function auditBooleanReturn(
    lines: string[],
    file: string,
    opts: SimplifyOptions,
    issues: Issue[],
): void {
    if (opts.checkBooleanReturn === false) return;
    const context: LineAuditContext = { lines, file, issues };
    if (file.endsWith('.py')) {
        auditPythonBoolReturn(context);
        return;
    }
    auditBraceBoolReturnSinglePass(context);
}

// ─── SIM-GUARD-001 ──────────────────────────────────────────────────────────

const GUARD_SUGGESTION = 'Invert the condition and return early to reduce nesting depth.';

function emitGuardClauseIssue(
    issues: Issue[],
    spec: { file: string; startLine: number; endLine: number; count: number; threshold: number },
): void {
    issues.push(
        makeIssue({
            rule: RULE_SIM_GUARD_001,
            file: spec.file,
            startLine: spec.startLine,
            endLine: spec.endLine,
            message: `Deep conditional nesting at function start — ${spec.count} consecutive if-return patterns. Consider using guard clauses with early returns.`,
            suggestion: GUARD_SUGGESTION,
            detail: { count: spec.count, threshold: spec.threshold },
        }),
    );
}

function resolveGuardIfSpan(lines: string[], lineIndex: number): number {
    const raw = lines[lineIndex];
    if (!hasSubstr(raw, 'if')) return -1;
    const trimmed = raw.trim();
    if (GUARD_INLINE_RETURN_RE.test(trimmed)) return lineIndex;
    if (GUARD_BLOCK_IF_RE.test(trimmed)) {
        const closeIdx = findMatchingBraceInLines(lines, lineIndex);
        if (closeIdx === -1) return -1;
        const stmts = countMeaningfulStatements(lines, lineIndex + 1, closeIdx);
        if (stmts !== 1) return -1;
        const lastIdx = findLastMeaningfulLine(lines, lineIndex + 1, closeIdx - 1);
        if (lastIdx === -1) return -1;
        if (TERM_RETURN_THROW_RE.test(lines[lastIdx].trim())) {
            return closeIdx;
        }
    }
    return -1;
}

function findFunctionOpeningBrace(lines: string[], start: number): number {
    const limit = Math.min(lines.length, start + MAX_HEADER_SEARCH_LINES);
    for (let braceIdx = start; braceIdx < limit; braceIdx++) {
        if (hasSubstr(lines[braceIdx], '{')) return braceIdx;
    }
    return -1;
}

function countConsecutiveGuardClauses(
    lines: string[],
    start: number,
): { count: number; firstIfLine: number } {
    let count = 0;
    let firstIfLine = -1;
    let currentLineIndex = start;
    while (currentLineIndex < lines.length) {
        const trimmedLine = lines[currentLineIndex].trim();
        if (isCommentOrBlankLine(trimmedLine)) {
            currentLineIndex++;
            continue;
        }
        const guardEnd = resolveGuardIfSpan(lines, currentLineIndex);
        if (guardEnd !== -1) {
            if (firstIfLine === -1) firstIfLine = currentLineIndex;
            count++;
            currentLineIndex = guardEnd + 1;
            continue;
        }
        break;
    }
    return { count, firstIfLine };
}

function auditGuardClausePatternsBrace(
    lines: string[],
    file: string,
    threshold: number,
    issues: Issue[],
): void {
    for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
        const raw = lines[lineIndex];
        if (!hasSubstr(raw, 'function') && !hasSubstr(raw, 'fn') && !hasSubstr(raw, 'func')) {
            continue;
        }
        const trimmed = raw.trim();
        if (!FN_HEADER_RE.test(trimmed) || trimmed.endsWith(';')) {
            continue;
        }

        const braceIdx = findFunctionOpeningBrace(lines, lineIndex);
        if (braceIdx === -1) continue;

        const { count, firstIfLine } = countConsecutiveGuardClauses(lines, braceIdx + 1);

        if (count >= threshold) {
            emitGuardClauseIssue(issues, {
                file,
                startLine: braceIdx + 1,
                endLine: firstIfLine + count + 1,
                count,
                threshold,
            });
        }
    }
}

function advancePastPythonDocstrings(lines: string[], startIndex: number): number {
    let lineIndex = startIndex;
    while (lineIndex < lines.length) {
        const trimmed = lines[lineIndex].trim();
        if (trimmed === '' || trimmed.startsWith(PREFIX_HASH)) {
            lineIndex++;
            continue;
        }
        if (trimmed.startsWith('"""') || trimmed.startsWith("'''")) {
            const marker = trimmed.startsWith('"""') ? '"""' : "'''";
            if (trimmed.split(marker).length - 1 < 2) {
                lineIndex++;
                while (lineIndex < lines.length && !hasSubstr(lines[lineIndex], marker))
                    lineIndex++;
                lineIndex++;
            } else {
                lineIndex++;
            }
            continue;
        }
        break;
    }
    return lineIndex;
}

function resolvePythonGuardIfEnd(lines: string[], lineIndex: number, ifIndent: number): number {
    const bodyIdx = advancePastBlanksAndComments(lines, lineIndex + 1);
    if (bodyIdx >= lines.length) return -1;
    if (calculateIndentWidth(lines[bodyIdx]) <= ifIndent) return -1;
    if (!PY_RETURN_OR_RAISE_RE.test(lines[bodyIdx].trim())) return -1;

    let nextIdx = bodyIdx + 1;
    while (
        nextIdx < lines.length &&
        (lines[nextIdx].trim() === '' || lines[nextIdx].trim().startsWith(PREFIX_HASH))
    ) {
        nextIdx++;
    }
    if (nextIdx < lines.length && calculateIndentWidth(lines[nextIdx]) > ifIndent) return -1;
    return nextIdx;
}

function countPythonGuardClauses(
    lines: string[],
    startIdx: number,
    funcIndent: number,
): { count: number; firstIfLine: number } {
    let count = 0;
    let firstIfLine = -1;
    let currentLineIndex = startIdx;

    while (currentLineIndex < lines.length) {
        const trimmedLine = lines[currentLineIndex].trim();
        if (trimmedLine === '' || trimmedLine.startsWith(PREFIX_HASH)) {
            currentLineIndex++;
            continue;
        }
        if (calculateIndentWidth(lines[currentLineIndex]) <= funcIndent) break;

        const ifMatch = REGEX.SYNTAX.PYTHON_IF_HEADER.exec(lines[currentLineIndex]);
        if (!ifMatch) break;
        const ifIndent = ifMatch[1].length;

        const nextIdx = resolvePythonGuardIfEnd(lines, currentLineIndex, ifIndent);
        if (nextIdx === -1) break;

        if (firstIfLine === -1) firstIfLine = currentLineIndex;
        count++;
        currentLineIndex = nextIdx;
    }

    return { count, firstIfLine };
}

function auditGuardClausePatternsPython(
    lines: string[],
    file: string,
    threshold: number,
    issues: Issue[],
): void {
    for (let lineIndex = 0; lineIndex < lines.length; lineIndex++) {
        const line = lines[lineIndex];
        if (!hasSubstr(line, 'def') || !REGEX.SYNTAX.PYTHON_DEF.test(line)) continue;
        const funcIndent = line.length - line.trimStart().length;

        const startIdx = advancePastPythonDocstrings(lines, lineIndex + 1);
        const { count, firstIfLine } = countPythonGuardClauses(lines, startIdx, funcIndent);

        if (count >= threshold) {
            emitGuardClauseIssue(issues, {
                file,
                startLine: lineIndex + 1,
                endLine: firstIfLine + count + 1,
                count,
                threshold,
            });
        }
    }
}

/**
 * Audits excessive nesting patterns that can be flattened with early guard clauses.
 *
 * @param lines - Source code lines evaluated for guard-clause nesting opportunities.
 * @param file - Target repository file path being inspected.
 * @param opts - Options tuning the guard-clause detection threshold.
 * @param issues - Output issue sink receiving detected guard-clause violations.
 */
export function auditGuardClausePatterns(
    lines: string[],
    file: string,
    opts: SimplifyOptions,
    issues: Issue[],
): void {
    if (opts.checkGuardClausePatterns === false) return;
    const threshold = opts.maxGuardClausePatternNesting ?? DEFAULT_MAX_GUARD_NESTING;
    const isPython = file.endsWith('.py');
    const dispatchAudit = isPython ? auditGuardClausePatternsPython : auditGuardClausePatternsBrace;
    dispatchAudit(lines, file, threshold, issues);
}

// ─── SIM-COMC-001 ───────────────────────────────────────────────────────────

function isCodeShapedCommentLine(trimmed: string): boolean {
    const firstChar = trimmed.length > 0 ? trimmed.charCodeAt(0) : 0;
    let markerLen = 0;
    if (firstChar === CHAR_SLASH && trimmed.startsWith(PREFIX_SLASH_SLASH)) {
        markerLen = 2;
    } else if (firstChar === CHAR_HASH || firstChar === CHAR_ASTERISK) {
        markerLen = 1;
    }
    if (markerLen === 0) return false;
    const body = trimmed.slice(markerLen).trim();
    if (body.length === 0) return false;
    return CODE_SHAPED_RE.test(body) || REGEX.SYNTAX.CODE_ASSIGN_LINE.test(body);
}

function emitCommentedOutCodeIssue(spec: {
    lines: string[];
    file: string;
    start: number;
    endIndex: number;
    streak: number;
    severity: Severity;
    issues: Issue[];
}): void {
    spec.issues.push(
        makeIssue({
            rule: RULE_SIM_COMC_001,
            file: spec.file,
            startLine: spec.start + 1,
            endLine: spec.endIndex,
            severity: spec.severity,
            message: `Suspected commented-out code: ${spec.streak} consecutive code-shaped comment lines.`,
            detail: { lines: spec.streak, first: spec.lines[spec.start].trim() },
            suggestion: 'Delete the block (history lives in git) or restore it to real code.',
        }),
    );
}

/**
 * Flag blocks of consecutive code-shaped comment lines.
 *
 * @param lines - File content split into physical lines.
 * @param file - Normalized file path.
 * @param opts - Analyzer options (`commentedCodeMinLines`).
 * @param severity - Severity level for emitted findings.
 * @param issues - Accumulator for emitted issues.
 */
export function detectCommentedOutCode(
    lines: string[],
    file: string,
    opts: SimplifyOptions,
    severity: Severity,
    issues: Issue[],
): void {
    const min = opts.commentedCodeMinLines ?? DEFAULT_MIN_COMMENTED_CODE_LINES;
    let streak = 0;
    let start = 0;
    for (let i = 0; i < lines.length; i++) {
        if (isCodeShapedCommentLine(lines[i].trim())) {
            if (streak === 0) start = i;
            streak++;
            continue;
        }
        if (streak >= min) {
            emitCommentedOutCodeIssue({
                lines,
                file,
                start,
                endIndex: i,
                streak,
                severity,
                issues,
            });
        }
        streak = 0;
    }
    if (streak >= min) {
        emitCommentedOutCodeIssue({
            lines,
            file,
            start,
            endIndex: lines.length,
            streak,
            severity,
            issues,
        });
    }
}
