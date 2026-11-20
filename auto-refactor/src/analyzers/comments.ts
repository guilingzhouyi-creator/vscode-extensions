/**
 * Module: Static Analysis Engine — Comment & Header Contract Rules
 * File Path: src/analyzers/comments.ts
 * Architecture Role: Self-referential contract analyzer; the executable enforcement of the
 *   six-field file header and public API documentation rules this repository mandates
 * Dependencies & Triggers: ../core/types plus SIX_FIELD_HEADERS_EN / SIX_FIELD_HEADERS_ZH and
 *   CommentMessages from ../core/messages; triggered when the declarative `analyzers.comments`
 *   entry is enabled by CLI / CI / daemon scans at the configured comment level
 * Responsibilities: Scan the first 30 lines for a header comment (CMT-HDR-001), all six header
 *   fields (CMT-HDR-002) and a declared path matching the physical path (CMT-HDR-003); require
 *   adjacent docs on public declarations in TS/JS, GDScript, Python, Rust and Go (CMT-DOC-001);
 *   reject symbol-name echo docs (CMT-DOC-002); require a concurrency note on async
 *   declarations in strict mode (CMT-CON-001); audit comment hygiene — encoding corruption
 *   (CMT-MOJI-001), over-wide comment/docstring lines (CMT-WID-001), mixed section separators
 *   (CMT-SEP-001) and file banners in small modules (CMT-BAN-001)
 * Exit Semantics & Design Rationale: Deterministic line scanner; returns [] at level `off` or
 *   for empty content and never throws. Missing docs are warnings in strict mode because legacy
 *   files must be ratcheted down, while a stale declared path stays error: broken navigation
 *   must fail loudly rather than be silently tolerated.
 */
import type {
    Analyzer,
    AnalyzerContext,
    Issue,
    CommentLevel,
    IssueEvidence,
    Severity,
} from '../core/types';
import { createLineIssue } from '../core/rules/diagnostic-catalog';
import { CommentMessages, SIX_FIELD_HEADERS_EN, SIX_FIELD_HEADERS_ZH } from '../core/messages';
import {
    auditCommentLanguage,
    auditCommentDensity,
    auditCommentSemanticDuty,
    type IssueFactory,
} from '../core/comments/comment-auditor';
import {
    auditTerminologyProse,
    hasDefaultTerminologyCandidate,
} from '../core/governance/terminology-engine';
import type { CommentLanguageKind } from '../core/comments/comment-types';
import { REGEX } from '../core/constants';
import { LINE_FLAG_BLANK, LINE_FLAG_HAS_NON_ASCII } from '../core/policy/source-mask';

interface CommentOptions {
    level?: CommentLevel;
    requireHeader?: boolean;
    strictSixFields?: boolean;
    requireConcurrencyNotice?: boolean;
    /**
     * Project-declared comment-directive tokens (e.g. an in-house `tool:ignore` marker).
     * Matched literally at the start of the comment body and exempt from the width rule,
     * exactly like the built-in tool directives; empty/absent keeps built-ins only.
     */
    directiveTokens?: string[];
    /** Whether project-level comment language consistency governance is enabled. */
    enableLanguageGovernance?: boolean;
    /** Target dominant language policy ('en' | 'zh-CN' | 'bilingual'). */
    targetDominantLanguage?: CommentLanguageKind;
    /** Whether effective comment density and water-logging checks are enabled. */
    enableDensityGovernance?: boolean;
    /** Whether semantic contract duty verification against code AST is enabled. */
    enableSemanticDutyCheck?: boolean;
}

const MAX_COMMENT_WIDTH = 100;

/**
 * Number of leading lines scanned when looking for the file-header comment (CMT-HDR-001/002/003).
 */
const HEADER_SCAN_LINES = 30;

/**
 * Maximum number of preceding comment lines retained as candidate docs for a public declaration
 * (CMT-DOC-001); older lines are shifted out.
 */
const MAX_RECENT_COMMENT_LINES = 8;

/**
 * Number of body lines scanned for a Python/GDScript docstring immediately after a declaration.
 */
const MAX_DOCSTRING_SCAN_LINES = 3;

const CARET_PREFIX_RE = /^\^/;
const MAX_DIRECTIVE_CACHE_SIZE = 64;
const DIRECTIVE_RE_CACHE = new Map<string, RegExp>();

/**
 * Compose the comment-directive matcher for a single analyze call.
 *
 * Declared tokens are matched as literals (regex metacharacters escaped) and anchored to the
 * start of the comment body, so a declared `tool:ignore` never matches `xtool:ignore`.
 *
 * @param extraTokens - Project-declared directive tokens; empty/undefined keeps built-ins only.
 * @returns Anchored case-insensitive matcher over built-ins plus declared tokens.
 */
function buildDirectiveRe(extraTokens?: string[]): RegExp {
    if (!extraTokens || extraTokens.length === 0) return REGEX.COMMENT.GENERIC_DIRECTIVE;
    const tokens: string[] = [];
    for (let i = 0; i < extraTokens.length; i++) {
        const trimmed = String(extraTokens[i]).trim();
        if (trimmed) tokens.push(trimmed);
    }
    if (tokens.length === 0) return REGEX.COMMENT.GENERIC_DIRECTIVE;

    const cacheKey = tokens.join('\u0000');
    let cached = DIRECTIVE_RE_CACHE.get(cacheKey);
    if (!cached) {
        const literals = tokens.map((token) => REGEX.escape(token));
        const generic = REGEX.COMMENT.GENERIC_DIRECTIVE.source.replace(CARET_PREFIX_RE, '');
        cached = new RegExp(`^(?:${generic}|${literals.join('|')})`, 'i');
        if (DIRECTIVE_RE_CACHE.size >= MAX_DIRECTIVE_CACHE_SIZE) {
            const firstKey = DIRECTIVE_RE_CACHE.keys().next().value;
            if (firstKey !== undefined) {
                DIRECTIVE_RE_CACHE.delete(firstKey);
            }
        }
        DIRECTIVE_RE_CACHE.set(cacheKey, cached);
    }
    return cached;
}

/** File-level banners are only tolerated in substantial modules. */
const BANNER_LINE_LIMIT = 150;

/** Canonical comment levels to eliminate repetitive string literals across scanner methods. */
const AUDIT_LEVEL = Object.freeze({
    OFF: 'off' as const,
    BASIC: 'basic' as const,
    STANDARD: 'standard' as const,
    STRICT: 'strict' as const,
});
const PREFIX_RES = 'res://';
const SEVERITY_INFO: Severity = 'info';
const SEVERITY_WARNING: Severity = 'warning';
const SEVERITY_ERROR: Severity = 'error';

/** Precompiled pattern of test and fixture path segments used for path exemption checks. */
const EXEMPT_TERMINOLOGY_PATH_RE = REGEX.COMMENT.EXEMPT_TERMINOLOGY_PATH;

/** Character codes for high-throughput zero-allocation char inspections. */
const CHAR_CODE_LF = 10;
const CHAR_CODE_CR = 13;
const CHAR_CODE_BACKTICK = 96; /* '`' */
const CHAR_CODE_BACKSLASH = 92; /* '\\' */

/** Double-quote character used to track a Python triple-quoted docstring block. */
const DOUBLE_QUOTE = '"';

/** Single-quote character used to track a Python triple-quoted docstring block. */
const SINGLE_QUOTE = "'";

/**
 * Frozen singleton of comment prefix markers to eliminate transient allocations in
 * extractCommentBody.
 */
const COMMENT_MARKERS: readonly string[] = Object.freeze(['//', '/*', '*/', '#', '*']);
const RUST_COMMENT_MARKERS: readonly string[] = Object.freeze(['//', '/*', '*/', '*']);
const URL_OR_INLINE_CODE_RE = REGEX.COMMENT.URL_OR_INLINE_CODE;
const HEADER_COMMENT_PREFIX_RE = REGEX.COMMENT.HEADER_PREFIX;
const BACKSLASH_RE = /\\/g;
const CODING_HEADER_RE = /^#\s*-\*-\s*coding/i;
const DECLARED_PATH_RE = /(?:文件路径|File Path):\s*([^\r\n]+)/i;
const DOC_MARKER_STRIP_RE = /[\/*#"]/g;
const CONCURRENCY_NOTE_RE =
    /(并发|thread|async|await|reentrant|idempotent|锁|race|单线程|lock|mutex|atomic|sync)/i;

const CHAR_CODE_BOX_HORIZONTAL = 9472; /* '─' */
const CHAR_CODE_BOX_DOUBLE = 9552; /* '═' */
const CHAR_CODE_HYPHEN = 45; /* '-' */
const CHAR_CODE_EQUALS = 61; /* '=' */

function normalizeSlashes(filePath: string): string {
    return filePath.indexOf('\\') >= 0 ? filePath.replace(BACKSLASH_RE, '/') : filePath;
}

const HEADER_DEPENDENCY_TRIGGER_ZH = '依赖与触发';
const HEADER_EXIT_DESIGN_ZH = '退出语义与设计依据';

const SIX_FIELD_ALIASES_ZH: Readonly<Record<string, readonly string[]>> = Object.freeze({
    [HEADER_DEPENDENCY_TRIGGER_ZH]: Object.freeze(['依赖与触发', '跨域依赖', '依赖和触发']),
    [HEADER_EXIT_DESIGN_ZH]: Object.freeze([
        '退出语义与设计依据',
        '设计依据',
        '退出语义与设计权衡',
        '退出语义与架构依据',
    ]),
});

const SIX_FIELD_PATTERNS: ReadonlyArray<{
    readonly en: string;
    readonly zh: string;
    readonly regex: RegExp;
}> = Object.freeze(
    SIX_FIELD_HEADERS_EN.map((headerEn, i) => {
        const headerZh = SIX_FIELD_HEADERS_ZH[i];
        const esc = (str: string) => REGEX.escape(str);
        const aliases = SIX_FIELD_ALIASES_ZH[headerZh] || [headerZh];
        const allZh = aliases.map(esc).join('|');
        return Object.freeze({
            en: headerEn,
            zh: headerZh,
            regex: new RegExp(`${esc(headerEn)}|${allZh}`),
        });
    }),
);

/**
 * State and context passed through comment audit routines.
 */
interface FileAuditState {
    file: string;
    level: CommentLevel;
    opts: CommentOptions;
    ctx: AnalyzerContext;
    issues: Issue[];
}

interface LineScanContext {
    line: string;
    trimmed: string;
    lineIdx: number;
    lineCount: number;
    directiveRe: RegExp;
    shortLines: number[];
    longLines: number[];
    shouldCheckTerminology: boolean;
}

interface PublicApiLineParams {
    lines: readonly string[];
    trimmed: string;
    lineIdx: number;
    recentCommentLines: Array<{ line: number; text: string }>;
    hadBlankLineSinceComment: boolean;
}

interface SymbolDocInfo {
    foundDoc: boolean;
    docText: string;
    commentLine: number;
}

interface DocQualityParams {
    symbol: string;
    docInfo: SymbolDocInfo;
    trimmed: string;
    lineIdx: number;
}

interface IssueDescriptor {
    rule: string;
    message: string;
    severity: Severity;
    detail: Record<string, unknown>;
    suggestion?: string;
    evidence?: IssueEvidence;
}

/**
 * Self-referential analyzer that enforces this repository's comment and header contract.
 *
 * It scans a file's first 30 lines for the six-field header, then walks every line to
 * require adjacent documentation on public/exported symbols across TS/JS, GDScript,
 * Python, Rust and Go. In standard/strict mode it also rejects symbol-name echo docs,
 * and in strict mode it requires an explicit concurrency note on `async` declarations.
 *
 * Contract: produces canonical `Issue` records for CMT-HDR-001/002/003, CMT-DOC-001/002
 * and CMT-CON-001. Inputs are the raw file `content`, `filePath`, and `options`
 * (`level`, `strictSixFields`, `directiveTokens`), with `config.commentLevel` as the level
 * fallback.
 * Output is an empty array when the effective level is `off`, when `content` is empty,
 * or when the file satisfies every enabled rule; otherwise issues use 1-based lines.
 * Edge cases: a `File Path` that disagrees with the physical path is an error, while
 * missing header fields and missing docs are warnings in strict mode so legacy files can
 * be ratcheted down; shebang lines are ignored and do not count as header comments.
 * Failure semantics: deterministic line scan that never throws, including for languages
 * it only partially understands.
 */
function isExemptCommentTerminologyPath(filePath: string): boolean {
    return EXEMPT_TERMINOLOGY_PATH_RE.test(normalizeSlashes(filePath));
}

function shouldRunSubAudit(
    override: boolean | undefined,
    level: CommentLevel,
    strictOnly = false,
): boolean {
    if (override !== undefined) return override;
    if (strictOnly) return level === AUDIT_LEVEL.STRICT;
    return level === AUDIT_LEVEL.STANDARD || level === AUDIT_LEVEL.STRICT;
}

function hasBacktickToggle(line: string): boolean {
    return line.indexOf('`') !== -1 && countUnescapedBackticks(line) % 2 === 1;
}

interface SinglePassState {
    inTemplateLiteral: boolean;
    inTriple: typeof DOUBLE_QUOTE | typeof SINGLE_QUOTE | null;
    readonly isRust: boolean;
    readonly lineFlags: AnalyzerContext['lineFlags'];
    readonly recentCommentLines: Array<{ line: number; text: string }>;
    readonly lineState: { hadBlankLineSinceComment: boolean };
    readonly publicApiParams: PublicApiLineParams;
    readonly lineScanCtx: LineScanContext;
    readonly state: FileAuditState;
    readonly hygieneState: FileAuditState;
}

/**
 * Self-referential analyzer enforcing comment, header, and public API documentation contracts.
 */
export class CommentAnalyzer implements Analyzer {
    name = 'comments' as const;

    public resetState(): void {
        // Stateless line analyzer - safe for pool reuse
    }

    private runPostPassSubAudits(
        content: string,
        opts: CommentOptions,
        level: CommentLevel,
        ctx: AnalyzerContext,
        issues: Issue[],
    ): void {
        const issueFactory: IssueFactory = (...args) =>
            this.createIssue(args[0], args[1], {
                rule: args[2],
                message: args[3],
                severity: args[4],
                detail: args[5] || {},
                suggestion: args[6],
            });

        if (shouldRunSubAudit(opts.enableLanguageGovernance, level)) {
            auditCommentLanguage(content, opts, ctx, issues, issueFactory);
        }
        if (shouldRunSubAudit(opts.enableDensityGovernance, level)) {
            auditCommentDensity(content, ctx, issues, issueFactory);
        }
        if (shouldRunSubAudit(opts.enableSemanticDutyCheck, level, true)) {
            auditCommentSemanticDuty(content, ctx, issues, issueFactory);
        }
    }

    analyze(
        sourceFile: import('typescript').SourceFile | undefined,
        ctx: AnalyzerContext,
    ): Issue[] {
        void sourceFile;
        const opts = (ctx.options || {}) as CommentOptions;
        const level: CommentLevel = opts.level || ctx.config.commentLevel || AUDIT_LEVEL.STANDARD;

        if (level === AUDIT_LEVEL.OFF) {
            return [];
        }

        const content = ctx.content || '';
        const len = content.length;
        if (len === 0) return [];

        const issues: Issue[] = [];
        const file = normalizeSlashes(ctx.filePath);
        // Markdown carries no source-comment contract: documentation prose is audited by the
        // dedicated `docs` analyzer, so header/doc rules must not fire on .md files.
        if (file.endsWith('.md')) return [];

        const lines = ctx.lines ?? content.split('\n');
        const state: FileAuditState = { file, level, opts, ctx, issues };

        this.auditFileHeader(content, len, state);
        this.auditLinesSinglePass(lines, content, state);
        this.runPostPassSubAudits(content, opts, level, ctx, issues);

        return issues;
    }

    /**
     * Audit public API doc contracts and language-agnostic comment hygiene in a single line pass,
     * preserving emission order (public API issues, then hygiene issues, then separator issues).
     */
    private normalizeSinglePassLine(
        rawLine: string,
        flags: number | undefined,
    ): { line: string; trimmed: string } {
        const line =
            rawLine.length > 0 && rawLine.charCodeAt(rawLine.length - 1) === CHAR_CODE_CR
                ? rawLine.slice(0, -1)
                : rawLine;
        const trimmed = flags !== undefined && (flags & LINE_FLAG_BLANK) !== 0 ? '' : line.trim();
        return { line, trimmed };
    }

    private processSinglePassLine(rawLine: string, lineIdx: number, pass: SinglePassState): void {
        const flags = pass.lineFlags ? pass.lineFlags[lineIdx] : undefined;
        const { line, trimmed } = this.normalizeSinglePassLine(rawLine, flags);

        const isCode = this.collectRecentComments(
            trimmed,
            lineIdx,
            pass.recentCommentLines,
            pass.lineState,
        );
        const wasInTemplate = pass.inTemplateLiteral;
        if (hasBacktickToggle(line)) {
            pass.inTemplateLiteral = !pass.inTemplateLiteral;
        }
        if (isCode && !wasInTemplate) {
            pass.publicApiParams.trimmed = trimmed;
            pass.publicApiParams.lineIdx = lineIdx;
            pass.publicApiParams.hadBlankLineSinceComment = pass.lineState.hadBlankLineSinceComment;
            this.processPublicApiLine(pass.publicApiParams, pass.state);
            pass.recentCommentLines.length = 0;
            pass.lineState.hadBlankLineSinceComment = false;
        }

        if (flags === undefined || (flags & LINE_FLAG_HAS_NON_ASCII) !== 0) {
            this.checkMojibake(line, lineIdx, pass.hygieneState);
        }

        const insideTriple = pass.inTriple !== null;
        pass.inTriple = this.stepTripleQuoteState(trimmed, line, pass.inTriple);

        if (!this.isCommentLine(trimmed, insideTriple, pass.isRust)) {
            return;
        }

        pass.lineScanCtx.line = line;
        pass.lineScanCtx.trimmed = trimmed;
        pass.lineScanCtx.lineIdx = lineIdx;
        this.scanCommentLine(pass.lineScanCtx, pass.hygieneState, pass.isRust);
    }

    private auditLinesSinglePass(
        lines: readonly string[],
        content: string,
        state: FileAuditState,
    ): void {
        const lineCount = lines.length;
        const directiveRe = buildDirectiveRe(state.opts.directiveTokens);
        const shouldCheckTerminology =
            !isExemptCommentTerminologyPath(state.file) && hasDefaultTerminologyCandidate(content);
        const shortLines: number[] = [];
        const longLines: number[] = [];
        const hygieneIssues: Issue[] = [];
        const recentCommentLines: Array<{ line: number; text: string }> = [];
        const lineState = { hadBlankLineSinceComment: false };

        const pass: SinglePassState = {
            inTemplateLiteral: false,
            inTriple: null,
            isRust: state.file.endsWith('.rs'),
            lineFlags: state.ctx.lineFlags,
            recentCommentLines,
            lineState,
            publicApiParams: {
                lines,
                trimmed: '',
                lineIdx: 0,
                recentCommentLines,
                hadBlankLineSinceComment: false,
            },
            lineScanCtx: {
                line: '',
                trimmed: '',
                lineIdx: 0,
                lineCount,
                directiveRe,
                shortLines,
                longLines,
                shouldCheckTerminology,
            },
            state,
            hygieneState: {
                file: state.file,
                level: state.level,
                opts: state.opts,
                ctx: state.ctx,
                issues: hygieneIssues,
            },
        };

        for (let lineIdx = 0; lineIdx < lineCount; lineIdx++) {
            this.processSinglePassLine(lines[lineIdx], lineIdx, pass);
        }

        if (hygieneIssues.length > 0) {
            state.issues.push(...hygieneIssues);
        }
        this.auditSeparators(shortLines, longLines, state);
    }

    private checkMojibake(line: string, lineIdx: number, state: FileAuditState): void {
        if (!REGEX.COMMENT.MOJIBAKE.test(line)) return;
        const desc = CommentMessages.MOJIBAKE(state.file);
        state.issues.push(
            this.createIssue(state.ctx, lineIdx, {
                rule: 'CMT-MOJI-001',
                message: desc.message,
                severity: SEVERITY_ERROR,
                detail: { file: state.file },
                suggestion: desc.suggestion,
            }),
        );
    }

    private stepTripleQuoteState(
        trimmed: string,
        line: string,
        inTriple: typeof DOUBLE_QUOTE | typeof SINGLE_QUOTE | null,
    ): typeof DOUBLE_QUOTE | typeof SINGLE_QUOTE | null {
        if (inTriple) {
            const delim = inTriple === DOUBLE_QUOTE ? '"""' : "'''";
            return line.includes(delim) ? null : inTriple;
        }
        if (trimmed.startsWith('"""')) {
            const first = line.indexOf('"""');
            return line.indexOf('"""', first + 3) === -1 ? DOUBLE_QUOTE : null;
        }
        if (trimmed.startsWith("'''")) {
            const first = line.indexOf("'''");
            return line.indexOf("'''", first + 3) === -1 ? SINGLE_QUOTE : null;
        }
        return null;
    }

    private isCommentLine(trimmed: string, insideTriple: boolean, isRust = false): boolean {
        if (trimmed.startsWith('#[') || trimmed.startsWith('#![')) {
            return false;
        }
        if (isRust && trimmed.startsWith('#')) {
            return false;
        }
        return (
            insideTriple ||
            trimmed.startsWith('//') ||
            trimmed.startsWith('#') ||
            trimmed.startsWith('/*') ||
            trimmed.startsWith('*') ||
            trimmed.startsWith('"""') ||
            trimmed.startsWith("'''")
        );
    }

    private scanCommentLine(
        lineCtx: LineScanContext,
        state: FileAuditState,
        isRust: boolean,
    ): void {
        if (state.level === AUDIT_LEVEL.BASIC) return;
        const body = this.extractCommentBody(lineCtx.trimmed, isRust);
        this.checkCommentWidth(lineCtx, body, state);
        this.recordSeparatorLine(body, lineCtx.lineIdx + 1, lineCtx.shortLines, lineCtx.longLines);
        this.auditBannerSmallFile(lineCtx, body, state);
        if (lineCtx.shouldCheckTerminology) {
            this.checkProseTerminology(body, lineCtx.lineIdx, state);
        }
    }

    private checkCommentWidth(lineCtx: LineScanContext, body: string, state: FileAuditState): void {
        const isExempt =
            lineCtx.line.length <= MAX_COMMENT_WIDTH ||
            lineCtx.directiveRe.test(body) ||
            URL_OR_INLINE_CODE_RE.test(body);
        if (isExempt) {
            return;
        }
        const desc = CommentMessages.COMMENT_WIDTH(lineCtx.line.length, MAX_COMMENT_WIDTH);
        state.issues.push(
            this.createIssue(state.ctx, lineCtx.lineIdx, {
                rule: 'CMT-WID-001',
                message: desc.message,
                severity: SEVERITY_WARNING,
                detail: { file: state.file, width: lineCtx.line.length, limit: MAX_COMMENT_WIDTH },
                suggestion: desc.suggestion,
            }),
        );
    }

    private recordSeparatorLine(
        body: string,
        lineNo: number,
        shortLines: number[],
        longLines: number[],
    ): void {
        if (body.length < 2) return;
        const firstChar = body.charCodeAt(0);
        if (
            firstChar !== CHAR_CODE_BOX_HORIZONTAL &&
            firstChar !== CHAR_CODE_BOX_DOUBLE &&
            firstChar !== CHAR_CODE_HYPHEN &&
            firstChar !== CHAR_CODE_EQUALS
        ) {
            return;
        }
        if (REGEX.COMMENT.BARE_SEPARATOR.test(body)) return;
        if (REGEX.COMMENT.SHORT_SEPARATOR.test(body)) shortLines.push(lineNo);
        else if (REGEX.COMMENT.LONG_SEPARATOR.test(body)) longLines.push(lineNo);
    }

    private auditBannerSmallFile(
        lineCtx: LineScanContext,
        body: string,
        state: FileAuditState,
    ): void {
        if (lineCtx.lineCount >= BANNER_LINE_LIMIT || !body.startsWith('═')) return;
        const desc = CommentMessages.BANNER_SMALL_FILE(lineCtx.lineCount, BANNER_LINE_LIMIT);
        state.issues.push(
            this.createIssue(state.ctx, lineCtx.lineIdx, {
                rule: 'CMT-BAN-001',
                message: desc.message,
                severity: SEVERITY_WARNING,
                detail: {
                    file: state.file,
                    lineCount: lineCtx.lineCount,
                    limit: BANNER_LINE_LIMIT,
                },
                suggestion: desc.suggestion,
            }),
        );
    }

    private checkProseTerminology(body: string, lineIdx: number, state: FileAuditState): void {
        if (!hasDefaultTerminologyCandidate(body)) {
            return;
        }
        for (const finding of auditTerminologyProse(body)) {
            const desc = CommentMessages.BANNED_TERMINOLOGY(finding.term, finding.message);
            state.issues.push(
                this.createIssue(state.ctx, lineIdx, {
                    rule: 'CMT-TRM-001',
                    message: desc.message,
                    severity: SEVERITY_WARNING,
                    detail: {
                        file: state.file,
                        term: finding.term,
                        category: finding.category,
                        line: lineIdx + 1,
                    },
                    suggestion: desc.suggestion,
                }),
            );
        }
    }

    private auditSeparators(
        shortLines: number[],
        longLines: number[],
        state: FileAuditState,
    ): void {
        if (shortLines.length === 0 || longLines.length === 0) return;
        const desc = CommentMessages.MIXED_SEPARATORS(shortLines.length, longLines.length);
        const first = Math.min(shortLines[0], longLines[0]);
        state.issues.push(
            this.createIssue(state.ctx, first - 1, {
                rule: 'CMT-SEP-001',
                message: desc.message,
                severity: SEVERITY_WARNING,
                detail: { file: state.file, short: shortLines.length, long: longLines.length },
                suggestion: desc.suggestion,
            }),
        );
    }

    /**
     * Strip a leading comment marker from a trimmed line and return the annotation body.
     *
     * @param trimmed - Line content with surrounding whitespace removed.
     * @returns The text that follows the comment marker (`//`, `#`, `/*`, `*`), or the input
     *     unchanged when no marker is present (e.g. Python docstring bodies).
     */
    private extractCommentBody(trimmed: string, isRust = false): string {
        const markers = isRust ? RUST_COMMENT_MARKERS : COMMENT_MARKERS;
        for (const marker of markers) {
            if (trimmed.startsWith(marker)) return trimmed.slice(marker.length).trim();
        }
        return trimmed;
    }

    private auditFileHeader(content: string, len: number, state: FileAuditState): void {
        const isRust = state.file.endsWith('.rs');
        const { headerText, hasAnyHeaderComment, headerStartLine, firstCodeLine } =
            this.extractHeaderText(content, len, isRust);

        if (!hasAnyHeaderComment) {
            const desc = CommentMessages.MISSING_FILE_HEADER(state.file);
            state.issues.push(
                this.createIssue(state.ctx, 0, {
                    rule: 'CMT-HDR-001',
                    message: desc.message,
                    severity: state.level === AUDIT_LEVEL.STRICT ? SEVERITY_WARNING : SEVERITY_INFO,
                    detail: { file: state.file, level: state.level },
                    suggestion: desc.suggestion,
                }),
            );
            return;
        }

        if (firstCodeLine > 0 && headerStartLine > firstCodeLine) {
            const desc = CommentMessages.INVERTED_FILE_HEADER(firstCodeLine, headerStartLine);
            state.issues.push(
                this.createIssue(state.ctx, headerStartLine - 1, {
                    rule: 'CMT-HDR-004',
                    message: desc.message,
                    severity: SEVERITY_WARNING,
                    detail: { file: state.file, firstCodeLine, headerStartLine },
                    suggestion: desc.suggestion,
                }),
            );
        }

        if (state.level === AUDIT_LEVEL.STRICT || state.opts.strictSixFields) {
            this.auditSixFields(headerText, state);
            this.auditDeclaredPath(headerText, state);
        }
    }

    private extractHeaderText(
        content: string,
        len: number,
        isRust = false,
    ): {
        headerText: string;
        hasAnyHeaderComment: boolean;
        headerStartLine: number;
        firstCodeLine: number;
    } {
        let headerLinesCount = 0;
        let lineStart = 0;
        let headerCursor = 0;
        let hasAnyHeaderComment = false;
        let headerStartLine = 0;
        let firstCodeLine = 0;

        const inspectLine = (start: number, end: number, lineNo: number): void => {
            const lineEnd = this.trimCarriageReturn(content, start, end);
            const trimmed = content.slice(start, lineEnd).trim();
            if (
                !trimmed ||
                trimmed.startsWith('#!') ||
                (isRust && trimmed.startsWith('#')) ||
                CODING_HEADER_RE.test(trimmed)
            ) {
                return;
            }
            if (this.isHeaderCommentLine(trimmed, isRust)) {
                if (headerStartLine === 0) headerStartLine = lineNo;
                hasAnyHeaderComment = true;
            } else if (firstCodeLine === 0 && headerStartLine === 0) {
                firstCodeLine = lineNo;
            }
        };

        for (let i = 0; i < len && headerLinesCount < HEADER_SCAN_LINES; i++) {
            if (content.charCodeAt(i) === CHAR_CODE_LF) {
                inspectLine(lineStart, i, headerLinesCount + 1);
                headerLinesCount++;
                headerCursor = i + 1;
                lineStart = i + 1;
            }
        }

        if (headerLinesCount < HEADER_SCAN_LINES && lineStart < len) {
            inspectLine(lineStart, len, headerLinesCount + 1);
            headerCursor = len;
        }

        return {
            headerText: content.slice(0, headerCursor),
            hasAnyHeaderComment,
            headerStartLine,
            firstCodeLine,
        };
    }

    private trimCarriageReturn(content: string, start: number, end: number): number {
        if (end > start && content.charCodeAt(end - 1) === CHAR_CODE_CR) {
            return end - 1;
        }
        return end;
    }

    private checkHeaderSlice(content: string, start: number, end: number, isRust = false): boolean {
        const lineEnd = this.trimCarriageReturn(content, start, end);
        return this.isHeaderCommentLine(content.slice(start, lineEnd).trim(), isRust);
    }

    private isHeaderCommentLine(trimmed: string, isRust = false): boolean {
        if (trimmed.startsWith('#!') || trimmed.startsWith('#[')) {
            return false;
        }
        if (isRust && trimmed.startsWith('#')) {
            return false;
        }
        return HEADER_COMMENT_PREFIX_RE.test(trimmed);
    }

    private auditSixFields(headerText: string, state: FileAuditState): void {
        for (let i = 0; i < SIX_FIELD_PATTERNS.length; i++) {
            const field = SIX_FIELD_PATTERNS[i];
            if (field.regex.test(headerText)) continue;
            const desc = CommentMessages.MISSING_HEADER_FIELD(`${field.en} / ${field.zh}`);
            state.issues.push(
                this.createIssue(state.ctx, 0, {
                    rule: 'CMT-HDR-002',
                    message: desc.message,
                    severity: SEVERITY_WARNING,
                    detail: { file: state.file, missingField: `${field.en} (${field.zh})` },
                    suggestion: desc.suggestion,
                }),
            );
        }
    }

    private auditDeclaredPath(headerText: string, state: FileAuditState): void {
        const pathMatch = headerText.match(DECLARED_PATH_RE);
        if (!pathMatch) return;

        const declaredPath = normalizeSlashes(pathMatch[1].trim());
        const normalizedDeclared = declaredPath.startsWith(PREFIX_RES)
            ? declaredPath.slice(PREFIX_RES.length)
            : declaredPath;
        if (
            state.file.endsWith(declaredPath) ||
            declaredPath.endsWith(state.file) ||
            state.file.endsWith(normalizedDeclared) ||
            normalizedDeclared.endsWith(state.file)
        ) {
            return;
        }

        const desc = CommentMessages.HEADER_PATH_MISMATCH(declaredPath, state.file);
        state.issues.push(
            this.createIssue(state.ctx, 0, {
                rule: 'CMT-HDR-003',
                message: desc.message,
                severity: SEVERITY_ERROR,
                detail: { declaredPath, physicalPath: state.file },
                suggestion: desc.suggestion,
            }),
        );
    }

    private collectRecentComments(
        trimmed: string,
        lineIdx: number,
        recentCommentLines: Array<{ line: number; text: string }>,
        lineState: { hadBlankLineSinceComment: boolean },
    ): boolean {
        if (trimmed === '') {
            lineState.hadBlankLineSinceComment = true;
            return false;
        }
        if (trimmed.startsWith('@')) {
            return false;
        }
        const isCommentStart =
            trimmed.startsWith('//') ||
            trimmed.startsWith('/*') ||
            trimmed.startsWith('*') ||
            (trimmed.startsWith('#') && !trimmed.startsWith('#!')) ||
            trimmed.startsWith('"""');
        if (isCommentStart) {
            if (lineState.hadBlankLineSinceComment) {
                recentCommentLines.length = 0;
                lineState.hadBlankLineSinceComment = false;
            }
            recentCommentLines.push({ line: lineIdx, text: trimmed });
            if (recentCommentLines.length > MAX_RECENT_COMMENT_LINES) {
                recentCommentLines.shift();
            }
            return false;
        }
        return true;
    }

    private processPublicApiLine(params: PublicApiLineParams, state: FileAuditState): void {
        const firstChar = params.trimmed.charCodeAt(0);
        if (
            firstChar !== 101 && // 'e'
            firstChar !== 99 && // 'c'
            firstChar !== 115 && // 's'
            firstChar !== 102 && // 'f'
            firstChar !== 100 && // 'd'
            firstChar !== 112 // 'p'
        ) {
            return;
        }
        const match = params.trimmed.match(REGEX.COMMENT.POLYGLOT_EXPORT);
        if (!match) return;

        const symbol = match[1];
        if (symbol.startsWith('_')) return;

        const docInfo = this.resolveSymbolDoc(params, state.file);

        if (!docInfo.foundDoc) {
            this.emitMissingDoc(symbol, params.lineIdx, state);
            return;
        }

        const qualityParams: DocQualityParams = {
            symbol,
            docInfo,
            trimmed: params.trimmed,
            lineIdx: params.lineIdx,
        };
        this.auditDocQuality(qualityParams, state);
    }

    private resolveSymbolDoc(params: PublicApiLineParams, file: string): SymbolDocInfo {
        if (!params.hadBlankLineSinceComment && params.recentCommentLines.length > 0) {
            return {
                foundDoc: true,
                commentLine: params.recentCommentLines[0].line,
                docText: params.recentCommentLines.map((comment) => comment.text).join('\n'),
            };
        }

        if (
            (file.endsWith('.py') || file.endsWith('.gd')) &&
            params.lineIdx + 1 < params.lines.length
        ) {
            return this.scanInlineDocstring(params.lines, params.lineIdx);
        }

        return { foundDoc: false, docText: '', commentLine: params.lineIdx };
    }

    private scanInlineDocstring(lines: readonly string[], lineIdx: number): SymbolDocInfo {
        const total = lines.length;
        for (let scanLines = 0; scanLines < MAX_DOCSTRING_SCAN_LINES; scanLines++) {
            const targetIdx = lineIdx + 1 + scanLines;
            if (targetIdx >= total) break;
            const rawLine = lines[targetIdx].trim();
            if (rawLine === '') {
                continue;
            }
            if (
                rawLine.startsWith('"""') ||
                rawLine.startsWith("'''") ||
                rawLine.startsWith('##')
            ) {
                return {
                    foundDoc: true,
                    docText: rawLine,
                    commentLine: targetIdx,
                };
            }
            break;
        }
        return { foundDoc: false, docText: '', commentLine: lineIdx };
    }

    private emitMissingDoc(symbol: string, lineIdx: number, state: FileAuditState): void {
        const desc = CommentMessages.MISSING_PUBLIC_DOC(symbol);
        state.issues.push(
            this.createIssue(state.ctx, lineIdx, {
                rule: 'CMT-DOC-001',
                message: desc.message,
                severity: state.level === AUDIT_LEVEL.STRICT ? SEVERITY_WARNING : SEVERITY_INFO,
                detail: { symbol, line: lineIdx + 1 },
                suggestion: desc.suggestion,
            }),
        );
    }

    private auditDocQuality(params: DocQualityParams, state: FileAuditState): void {
        if (state.level !== AUDIT_LEVEL.STANDARD && state.level !== AUDIT_LEVEL.STRICT) return;

        const cleanDoc = params.docInfo.docText
            .replace(DOC_MARKER_STRIP_RE, '')
            .trim()
            .toLowerCase();
        if (cleanDoc === params.symbol.toLowerCase()) {
            const desc = CommentMessages.TRIVIAL_COMMENT(params.symbol);
            state.issues.push(
                this.createIssue(state.ctx, params.docInfo.commentLine, {
                    rule: 'CMT-DOC-002',
                    message: desc.message,
                    severity: SEVERITY_WARNING,
                    detail: { symbol: params.symbol },
                    suggestion: desc.suggestion,
                }),
            );
        }

        if (state.level === AUDIT_LEVEL.STRICT) {
            this.auditAsyncConcurrency(params, state);
        }
    }

    private auditAsyncConcurrency(params: DocQualityParams, state: FileAuditState): void {
        const isAsync =
            !REGEX.COMMENT.TYPE_ONLY_DECLARATION.test(params.trimmed) &&
            REGEX.COMMENT.ASYNC_DECLARATION.test(params.trimmed);
        if (!isAsync) return;

        const hasConcurrency = CONCURRENCY_NOTE_RE.test(params.docInfo.docText);
        if (!hasConcurrency) {
            const desc = CommentMessages.MISSING_CONCURRENCY_NOTE(params.symbol);
            state.issues.push(
                this.createIssue(state.ctx, params.lineIdx, {
                    rule: 'CMT-CON-001',
                    message: desc.message,
                    severity: SEVERITY_INFO,
                    detail: { symbol: params.symbol },
                    suggestion: desc.suggestion,
                }),
            );
        }
    }

    finalize(ctx: AnalyzerContext): Issue[] {
        return this.analyze(undefined, ctx);
    }

    private createIssue(ctx: AnalyzerContext, lineIdx: number, descriptor: IssueDescriptor): Issue {
        const issue = createLineIssue(this.name, ctx.filePath, {
            lineIdx,
            rule: descriptor.rule,
            severity: descriptor.severity,
            message: descriptor.message,
            detail: descriptor.detail,
            suggestion: descriptor.suggestion,
        });
        if (descriptor.evidence) {
            issue.evidence = descriptor.evidence;
        }
        return issue;
    }
}

/**
 * Count unescaped backtick characters in a source line without heap allocation.
 *
 * @param line - Line text to inspect.
 * @returns Number of unescaped backtick characters found.
 */
function countUnescapedBackticks(line: string): number {
    let count = 0;
    const len = line.length;
    for (let i = 0; i < len; i++) {
        if (line.charCodeAt(i) === CHAR_CODE_BACKTICK) {
            if (i === 0 || line.charCodeAt(i - 1) !== CHAR_CODE_BACKSLASH) {
                count++;
            }
        }
    }
    return count;
}
