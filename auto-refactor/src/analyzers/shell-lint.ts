/**
 * Module: Static Analysis Engine — Shell / PowerShell Lint Rules
 * File Path: src/analyzers/shell-lint.ts
 * Architecture Role: Content-only (line-scan) lint analyzer for POSIX shell scripts
 *     (.sh, .bash, .zsh) and PowerShell scripts (.ps1, .psm1, .psd1).
 * Dependencies & Triggers: core types and shell-lint-rules; enabled when a config declares
 *     `analyzers.shell-lint`; runs on shell / PowerShell files during the engine's
 *     analyze/finalize pass.
 * Responsibilities: Detect unquoted variables (SH-QUOTE-001), missing shebang
 *     (SH-INIT-001), missing `set -euo pipefail` (SH-ERR-001), deprecated syntax
 *     (SH-DEPR-001), `cd` without error check (SH-CMD-001), `read` without `-r`
 *     (SH-READ-001), `$*` vs `$@` (SH-ARRAY-001), `echo -e` vs `printf`
 *     (SH-ECHO-001); and for PowerShell: alias usage (PS-ALIAS-001), unapproved
 *     function verbs (PS-VERB-001), missing CmdletBinding (PS-CMDLET-001),
 *     untyped parameters (PS-PARAM-001), missing ErrorActionPreference
 *     (PS-ERROR-001).
 * Exit Semantics & Design Rationale: Pure line scanner, never throws and returns
 *     [] for non-shell content. Heuristics are conservative — a missed finding is
 *     preferred over a false positive.
 */
import type { Analyzer, AnalyzerContext, Issue, AgentActionType } from '../core/types';
import { SEVERITY_WARNING, SEVERITY_INFO } from '../core/types';
import { REGEX } from '../core/constants';
import { createLineIssue } from '../core/rules/diagnostic-catalog';
import { maskSourceText, type SourceMaskConfig } from '../core/policy/source-mask';
import {
    isShellFile,
    isPowerShellFile,
    POWERSHELL_ALIASES,
    PS_APPROVED_VERBS_FOLDED,
    type ShellEmitter,
    type PowerShellScanState,
    type ShellLineScanContext,
    scanStrictErrorFlags,
    checkDeprecatedSyntax,
    checkShellConditionSyntax,
    checkUnquotedVariables,
    checkShellDocContract,
    checkPowerShellDocContract,
    checkShellLineEndings,
    checkShellStrictExitCapture,
    checkShellResourceCleanup,
    checkPowerShellResourceDisposal,
    checkShellDynamicSecurity,
    checkPowerShellDynamicSecurity,
    checkPowerShellSafety,
    checkShellSafety,
    RULE_SH_INIT_001,
    RULE_SH_ERR_001,
    RULE_SH_CMD_001,
    RULE_SH_READ_001,
    RULE_SH_ARRAY_001,
    RULE_SH_ECHO_001,
    RULE_PS_CMDLET_001,
    RULE_PS_PARAM_001,
    RULE_PS_ERROR_001,
    RULE_PS_VERB_001,
    RULE_PS_ALIAS_001,
} from './shell-lint-rules';

const ACTION_REPLACE_TOKEN: AgentActionType = 'replace_token';
const ACTION_CODE_SHL_ERR = 'AR:SHL:001';
const ACTION_CODE_SHL_QUOTE = 'AR:SHL:002';
const SNIPPET_SET_EUO_PIPEFAIL = 'set -euo pipefail';
const SNIPPET_QUOTED_VAR = '"$VAR"';

interface ActionableConfig {
    readonly action: AgentActionType;
    readonly code: string;
    readonly safeToAutomate: boolean;
    readonly templateSnippet: string;
}

function buildActionable(code: string, snippet: string, safeToAutomate: boolean): ActionableConfig {
    return {
        action: ACTION_REPLACE_TOKEN,
        code,
        safeToAutomate,
        templateSnippet: snippet,
    };
}

const SHELL_ACTIONABLE_MAP: Record<string, ActionableConfig> = {
    [RULE_SH_ERR_001]: buildActionable(ACTION_CODE_SHL_ERR, SNIPPET_SET_EUO_PIPEFAIL, true),
    'SH-QUOTE-001': buildActionable(ACTION_CODE_SHL_QUOTE, SNIPPET_QUOTED_VAR, false),
};

const HASH_COMMENT_CHAR = '#';
const MAX_SCAN_LINES = 30;
const ALIAS_FOREACH = 'foreach';
const PARAM_ATTR_PREFIX = '[Parameter';
const EMPTY_LINE_PLACEHOLDER = '(empty)';

const FLAG_MISSING_ERREXIT = '-e (errexit)';
const FLAG_MISSING_NOUNSET = '-u (nounset)';
const FLAG_MISSING_PIPEFAIL = '-o pipefail';

const BUILTIN_PS_VALUES: ReadonlySet<string> = new Set(['true', 'false', 'null']);

const SHELL_SCAN_MESSAGES = {
    shebangMissing: 'Script is missing a shebang line (#!/bin/bash or #!/usr/bin/env bash).',
    shebangSuggestion:
        'Add `#!/usr/bin/env bash` (or `#!/bin/bash`) as the first line so the script runs with the correct interpreter.',
    cdUnchecked:
        '`cd` without error check: a failed cd will silently continue in the wrong directory.',
    cdSuggestion:
        'Use `cd foo || exit 1` or `cd foo && ...` so the script aborts when the directory is unreachable.',
    readWithoutR: '`read` without `-r` mangles backslashes in the input.',
    readSuggestion:
        'Use `read -r` to preserve backslashes in the input (almost always the intended behavior).',
    arrayDollarStar:
        '`$*` joins all arguments into one string; use `$@` to preserve individual arguments.',
    arraySuggestion:
        'Replace `$*` with `"$@"` so each positional parameter is preserved as a separate word.',
    echoVsPrintf: '`echo -e` / `echo -n` is not portable; use `printf` for complex output.',
    echoSuggestion:
        'Use `printf "%s\\n" "text"` instead of `echo -e` — printf is POSIX-standard and behaves consistently.',
    errorActionMissing:
        "Script does not set `$ErrorActionPreference = 'Stop'` — non-terminating errors will be silently ignored.",
    errorActionSuggestion:
        "Add `$ErrorActionPreference = 'Stop'` near the top of the script so non-terminating errors are treated as terminating.",
    strictErrorSuggestion:
        'Add `set -euo pipefail` near the top of the script to make errors and unset variables fail fast.',
    untypedParamSuggestion:
        'Add type annotations (e.g. `[string]$Name`) to parameters for self-documentation and input validation.',
    approvedVerbSuggestion:
        'Use an approved verb (e.g. Get, Set, New, Remove, Start, Stop, Invoke, ConvertTo, ConvertFrom). See `Get-Verb` for the full list.',
} as const;

const FOREACH_STATEMENT_RE = REGEX.SHELL.FOREACH_STATEMENT;
const HEREDOC_START_RE = REGEX.SHELL.HEREDOC_START;

/**
 * Shell / PowerShell lint analyzer.
 */
export class ShellLintAnalyzer implements Analyzer {
    name = 'shell-lint' as const;

    public resetState(): void {
        // Stateless shell lint analyzer - safe for pool reuse
    }

    /**
     * Streaming-path entry point: the engine invokes this once per file.
     */
    finalize(ctx: AnalyzerContext): Issue[] {
        return this.analyze(undefined, ctx);
    }

    analyze(_sourceFile: unknown, ctx: AnalyzerContext): Issue[] {
        const content = ctx.content || '';
        const file = ctx.filePath.replace(/\\/g, '/');
        if (content.length === 0) return [];

        const isShell = isShellFile(file, content);
        const isPS = isPowerShellFile(file);
        if (!isShell && !isPS) return [];

        const issues: Issue[] = [];
        const emit = this.createIssueEmitter(file, issues);

        if (isShell) {
            this.analyzeShell(content, file, emit);
        } else if (isPS) {
            this.analyzePowerShell(content, file, emit);
        }

        for (const iss of issues) {
            if (!iss.actionable && SHELL_ACTIONABLE_MAP[iss.rule]) {
                const mapped = SHELL_ACTIONABLE_MAP[iss.rule];
                iss.actionable = {
                    action: mapped.action,
                    code: mapped.code,
                    safeToAutomate: mapped.safeToAutomate,
                    templateSnippet: mapped.templateSnippet,
                };
            }
        }

        return issues;
    }

    private createIssueEmitter(file: string, issues: Issue[]): ShellEmitter {
        return (...args: Parameters<ShellEmitter>): void => {
            const [lineIdx, rule, message, severity, suggestion, detail] = args;
            const mapped = SHELL_ACTIONABLE_MAP[rule];
            const actionable = mapped
                ? {
                      action: mapped.action,
                      code: mapped.code,
                      safeToAutomate: mapped.safeToAutomate,
                      templateSnippet: mapped.templateSnippet,
                  }
                : undefined;
            const issue = createLineIssue(this.name, file, {
                lineIdx,
                rule,
                severity,
                message,
                detail,
                suggestion,
            });
            if (actionable) {
                issue.actionable = actionable;
            }
            issues.push(issue);
        };
    }

    /* =========================================================================
     * Shell rule implementation
     * ========================================================================= */

    private analyzeShell(content: string, file: string, emit: ShellEmitter): void {
        const { raw, masked } = maskSourceText(content, this.getShellMaskConfig());
        const lines = raw;
        const maskedLines = masked;

        // --- File-level checks ---
        checkShellLineEndings(content, emit);
        this.checkShebang(lines, file, emit);
        this.checkSetEuoPipefail(lines, maskedLines, emit);
        checkShellDocContract(lines, file, emit);
        checkShellResourceCleanup(lines, maskedLines, emit, file);

        const { hasE } = scanStrictErrorFlags(maskedLines);
        const hasTtyGuard = maskedLines.some((line) => REGEX.SHELL.SH_TTY_GUARD.test(line));

        let inHeredoc = false;
        let heredocDelimiter = '';

        // --- Line-level checks ---
        for (let i = 0; i < lines.length; i++) {
            const line = lines[i];
            const trimmed = line.trim();
            if (trimmed === '' || trimmed.startsWith(HASH_COMMENT_CHAR)) continue;

            if (inHeredoc) {
                if (trimmed === heredocDelimiter) {
                    inHeredoc = false;
                    heredocDelimiter = '';
                }
                continue;
            }

            const maskedLine = maskedLines[i];
            const maskedTrimmed = maskedLine.trim();
            const lineCtx = { raw: line, trimmed, maskedTrimmed, lineIndex: i };

            checkDeprecatedSyntax(lineCtx, emit);
            checkShellConditionSyntax(trimmed, maskedTrimmed, i, emit);
            this.checkCdWithoutCheck(trimmed, i, emit);
            this.checkReadWithoutR(trimmed, i, emit);
            this.checkArraySyntax(trimmed, i, emit);
            this.checkEchoPortability(trimmed, i, emit);
            checkUnquotedVariables(line, maskedTrimmed, i, emit);
            checkShellDynamicSecurity(trimmed, i, emit, maskedTrimmed);
            checkShellSafety(lineCtx, hasTtyGuard, emit);
            checkShellStrictExitCapture(trimmed, i, hasE, emit);

            if (!trimmed.includes('<<<')) {
                const heredocMatch = HEREDOC_START_RE.exec(trimmed);
                if (heredocMatch) {
                    inHeredoc = true;
                    heredocDelimiter = heredocMatch[1];
                }
            }
        }
    }

    private getShellMaskConfig(): SourceMaskConfig {
        return { lineComment: HASH_COMMENT_CHAR, quoteChars: '\'"' };
    }

    private checkShebang(lines: string[], _file: string, emit: ShellEmitter): void {
        if (lines.length === 0) return;
        const firstLine = lines[0].trim();
        if (!REGEX.SHELL.SHEBANG.test(firstLine)) {
            emit(
                0,
                RULE_SH_INIT_001,
                SHELL_SCAN_MESSAGES.shebangMissing,
                SEVERITY_WARNING,
                SHELL_SCAN_MESSAGES.shebangSuggestion,
                { line: firstLine || EMPTY_LINE_PLACEHOLDER },
            );
        }
    }

    private checkSetEuoPipefail(_lines: string[], maskedLines: string[], emit: ShellEmitter): void {
        const { hasE, hasU, hasPipefail } = scanStrictErrorFlags(maskedLines);
        if (hasE && hasU && hasPipefail) return;

        const missing: string[] = [];
        if (!hasE) missing.push(FLAG_MISSING_ERREXIT);
        if (!hasU) missing.push(FLAG_MISSING_NOUNSET);
        if (!hasPipefail) missing.push(FLAG_MISSING_PIPEFAIL);

        emit(
            0,
            RULE_SH_ERR_001,
            `Script does not set strict error handling (missing: ${missing.join(', ')}).`,
            SEVERITY_INFO,
            SHELL_SCAN_MESSAGES.strictErrorSuggestion,
            { missing },
        );
    }

    private checkCdWithoutCheck(trimmed: string, lineIndex: number, emit: ShellEmitter): void {
        if (REGEX.SHELL.CD_WITHOUT_CHECK.test(trimmed)) {
            emit(
                lineIndex,
                RULE_SH_CMD_001,
                SHELL_SCAN_MESSAGES.cdUnchecked,
                SEVERITY_WARNING,
                SHELL_SCAN_MESSAGES.cdSuggestion,
                { line: trimmed },
            );
        }
    }

    private checkReadWithoutR(trimmed: string, lineIndex: number, emit: ShellEmitter): void {
        if (REGEX.SHELL.READ_CMD.test(trimmed) && !REGEX.SHELL.READ_HAS_R.test(trimmed)) {
            emit(
                lineIndex,
                RULE_SH_READ_001,
                SHELL_SCAN_MESSAGES.readWithoutR,
                SEVERITY_INFO,
                SHELL_SCAN_MESSAGES.readSuggestion,
                { line: trimmed },
            );
        }
    }

    private checkArraySyntax(trimmed: string, lineIndex: number, emit: ShellEmitter): void {
        if (REGEX.SHELL.DOLLAR_STAR.test(trimmed)) {
            emit(
                lineIndex,
                RULE_SH_ARRAY_001,
                SHELL_SCAN_MESSAGES.arrayDollarStar,
                SEVERITY_INFO,
                SHELL_SCAN_MESSAGES.arraySuggestion,
                { line: trimmed },
            );
        }
    }

    private checkEchoPortability(trimmed: string, lineIndex: number, emit: ShellEmitter): void {
        if (REGEX.SHELL.ECHO_FLAG.test(trimmed)) {
            emit(
                lineIndex,
                RULE_SH_ECHO_001,
                SHELL_SCAN_MESSAGES.echoVsPrintf,
                SEVERITY_INFO,
                SHELL_SCAN_MESSAGES.echoSuggestion,
                { line: trimmed },
            );
        }
    }

    /* =========================================================================
     * PowerShell rule implementation
     * ========================================================================= */

    private analyzePowerShell(content: string, file: string, emit: ShellEmitter): void {
        const { raw, masked } = maskSourceText(content, {
            lineComment: HASH_COMMENT_CHAR,
            blockComment: { open: '<#', close: '#>' },
            quoteChars: '\'"',
        });
        const lines = raw;
        const maskedLines = masked;

        this.checkErrorActionPreference(lines, emit);
        checkPowerShellDocContract(lines, file, emit);
        checkPowerShellResourceDisposal(lines, maskedLines, emit);

        const hasInteractiveGuard = maskedLines.some(
            (line) =>
                REGEX.SHELL.PS_INTERACTIVE_GUARD.test(line) ||
                REGEX.SHELL.PS_NON_INTERACTIVE_FLAG.test(line),
        );

        const state: PowerShellScanState = {
            inFunction: false,
            functionName: '',
            functionStartLine: -1,
            seenCmdletBinding: false,
            inParamBlock: false,
            paramBraceDepth: 0,
            hasUntypedParam: false,
        };

        for (let i = 0; i < lines.length; i++) {
            const line = lines[i];
            const trimmed = line.trim();
            const maskedTrimmed = maskedLines[i].trim();

            if (trimmed === '' || trimmed.startsWith(HASH_COMMENT_CHAR)) continue;

            const lineCtx = { raw: line, trimmed, maskedTrimmed, lineIndex: i };
            this.updatePowerShellFunctionState(state, lineCtx, emit);
            this.checkPowerShellAliases(trimmed, maskedTrimmed, i, emit);
            checkPowerShellDynamicSecurity(trimmed, i, emit);
            checkPowerShellSafety(lineCtx, hasInteractiveGuard, emit);
        }
    }

    private updatePowerShellFunctionState(
        state: PowerShellScanState,
        lineCtx: ShellLineScanContext,
        emit: ShellEmitter,
    ): void {
        this.checkPowerShellFunctionEntry(state, lineCtx.trimmed, lineCtx.lineIndex, emit);
        this.checkPowerShellParamBlock(state, lineCtx.trimmed, lineCtx.maskedTrimmed);

        if (state.inFunction && REGEX.SHELL.PS_CMDLET_BINDING.test(lineCtx.trimmed)) {
            state.seenCmdletBinding = true;
        }

        if (state.inFunction && /^\s*\}\s*$/.test(lineCtx.raw)) {
            this.finalizePowerShellFunction(state, emit);
        }
    }

    private checkPowerShellFunctionEntry(
        state: PowerShellScanState,
        trimmed: string,
        lineIdx: number,
        emit: ShellEmitter,
    ): void {
        const funcMatch = REGEX.SHELL.PS_FUNCTION.exec(trimmed);
        if (funcMatch && !state.inFunction) {
            state.inFunction = true;
            state.functionName = funcMatch[1];
            state.functionStartLine = lineIdx;
            state.seenCmdletBinding = false;
            state.hasUntypedParam = false;
            this.checkApprovedVerb(state.functionName, lineIdx, emit);
        }
    }

    private checkPowerShellParamBlock(
        state: PowerShellScanState,
        trimmed: string,
        maskedTrimmed: string,
    ): void {
        if (state.inFunction && REGEX.SHELL.PS_PARAM_BLOCK.test(trimmed)) {
            state.inParamBlock = true;
            state.paramBraceDepth = 0;
        }
        if (!state.inParamBlock) return;

        state.paramBraceDepth = updateParamParenDepth(trimmed, state.paramBraceDepth);
        if (isUntypedParamCandidate(trimmed, maskedTrimmed)) {
            state.hasUntypedParam = true;
        }
        if (state.paramBraceDepth <= 0) {
            state.inParamBlock = false;
        }
    }

    private finalizePowerShellFunction(state: PowerShellScanState, emit: ShellEmitter): void {
        if (!state.seenCmdletBinding && state.functionName !== '') {
            if (/^[A-Z]/.test(state.functionName)) {
                emit(
                    state.functionStartLine,
                    RULE_PS_CMDLET_001,
                    `Function \`${state.functionName}\` is missing \`[CmdletBinding()]\` — common parameters (-Verbose, -WhatIf, etc.) will not work.`,
                    SEVERITY_INFO,
                    `Add \`[CmdletBinding()]\` before the \`param()\` block of \`${state.functionName}\` to enable common parameters and pipeline support.`,
                    { function: state.functionName },
                );
            }
        }

        if (state.hasUntypedParam) {
            emit(
                state.functionStartLine,
                RULE_PS_PARAM_001,
                `Function \`${state.functionName}\` has parameters without explicit type annotations.`,
                SEVERITY_INFO,
                SHELL_SCAN_MESSAGES.untypedParamSuggestion,
                { function: state.functionName },
            );
        }

        state.inFunction = false;
        state.functionName = '';
        state.functionStartLine = -1;
        state.hasUntypedParam = false;
    }

    private checkErrorActionPreference(lines: string[], emit: ShellEmitter): void {
        let found = false;
        let maxScan = Math.min(lines.length, MAX_SCAN_LINES);
        let inParamBlock = false;
        let paramDepth = 0;
        for (let i = 0; i < maxScan; i++) {
            const trimmed = lines[i].trim();
            if (trimmed === '' || trimmed.startsWith(HASH_COMMENT_CHAR)) continue;
            if (!inParamBlock && /^param\s*\(/i.test(trimmed)) {
                inParamBlock = true;
            }
            if (inParamBlock) {
                paramDepth = updateParamParenDepth(trimmed, paramDepth);
                maxScan = Math.min(lines.length, i + 1 + MAX_SCAN_LINES);
                if (paramDepth <= 0) {
                    inParamBlock = false;
                }
                continue;
            }
            if (REGEX.SHELL.PS_ERROR_ACTION.test(trimmed)) {
                found = true;
                break;
            }
        }
        if (!found) {
            emit(
                0,
                RULE_PS_ERROR_001,
                SHELL_SCAN_MESSAGES.errorActionMissing,
                SEVERITY_INFO,
                SHELL_SCAN_MESSAGES.errorActionSuggestion,
                {},
            );
        }
    }

    private checkApprovedVerb(functionName: string, lineIndex: number, emit: ShellEmitter): void {
        const dashIdx = functionName.indexOf('-');
        const verb = dashIdx > 0 ? functionName.slice(0, dashIdx) : functionName;
        // PowerShell verbs are case-insensitive (`convertto`, `ConvertTo` and `CONVERTTO` are the
        // same verb), but the approved-verb set is stored with its canonical camel case. Comparing
        // a lower-cased verb against that set reported every compound verb as unapproved:
        // `ConvertTo` became `Convertto`, which the set does not contain. Folding both sides is the
        // only form that is correct for single-word (`Get`) and compound (`ConvertTo`) verbs alike.
        const verbFolded = verb.toLowerCase();

        if (dashIdx > 0 && !PS_APPROVED_VERBS_FOLDED.has(verbFolded)) {
            emit(
                lineIndex,
                RULE_PS_VERB_001,
                `Function \`${functionName}\` uses verb \`${verb}\` which is not in the PowerShell approved verb list.`,
                SEVERITY_WARNING,
                SHELL_SCAN_MESSAGES.approvedVerbSuggestion,
                { function: functionName, verb },
            );
        }
    }

    private checkPowerShellAliases(
        trimmed: string,
        maskedTrimmed: string,
        lineIndex: number,
        emit: ShellEmitter,
    ): void {
        if (maskedTrimmed === '') return;

        const aliasMatches = maskedTrimmed.matchAll(/(?:^|[\s;|&])([a-z][a-z0-9]*)(?=\s+)/gi);

        for (const match of aliasMatches) {
            const alias = match[1].toLowerCase();
            // Skip PowerShell hashtable keys or property assignments (`key = value`).
            const afterAliasIdx = (match.index ?? 0) + match[0].length;
            if (/^\s*=/.test(maskedTrimmed.slice(afterAliasIdx))) {
                continue;
            }
            // In PowerShell, `foreach ($var in $col)` is a language statement keyword,
            // not a pipeline alias for `ForEach-Object`.
            const isForeachStatement =
                alias === ALIAS_FOREACH && FOREACH_STATEMENT_RE.test(trimmed);
            if (isForeachStatement) {
                continue;
            }
            const canonical = POWERSHELL_ALIASES[alias];
            if (canonical) {
                emit(
                    lineIndex,
                    RULE_PS_ALIAS_001,
                    `Alias \`${alias}\` should be written as \`${canonical}\` for readability.`,
                    SEVERITY_INFO,
                    `Use the full cmdlet name \`${canonical}\` instead of the alias \`${alias}\` — it is more self-documenting and works everywhere.`,
                    { alias, canonical, line: trimmed },
                );
                break;
            }
        }
    }
}

/**
 * Determines whether a PowerShell parameter declaration line represents an untyped parameter.
 * Excludes attributes, typed parameters, and PowerShell built-in literals.
 *
 * @param trimmed - Line text trimmed of outer whitespace.
 * @param maskedTrimmed - Masked line content to safely test variable presence.
 * @returns True if the candidate is an untyped variable parameter.
 */
function isUntypedParamCandidate(trimmed: string, maskedTrimmed: string): boolean {
    if (trimmed.startsWith(PARAM_ATTR_PREFIX) || REGEX.SHELL.PS_PARAM_WITH_TYPE.test(trimmed)) {
        return false;
    }
    const match = REGEX.SHELL.PS_PARAM_SIMPLE.exec(trimmed);
    if (!match) return false;
    const varName = match[1].toLowerCase();
    if (BUILTIN_PS_VALUES.has(varName)) {
        return false;
    }
    return /\$[A-Za-z]/.test(maskedTrimmed);
}

/**
 * Updates parenthesis nesting depth across a trimmed line of PowerShell parameter block.
 *
 * @param trimmed - Line content to inspect for parentheses.
 * @param currentDepth - Existing depth before processing the line.
 * @returns Updated parenthesis depth.
 */
function updateParamParenDepth(trimmed: string, currentDepth: number): number {
    let depth = currentDepth;
    for (const charToken of trimmed) {
        if (charToken === '(') depth++;
        else if (charToken === ')') depth--;
    }
    return depth;
}
