/**
 * Module: Core Rules — Polyglot Language Modernization Rule Entries
 * File Path: src/core/rules/entries/analyzers-modern-languages.ts
 * Architecture Role: Modular rule catalog for TS/JS, Rust, Go, PowerShell,
 *   Python, Shell, and VSCode extension rules.
 * Dependencies & Triggers: ../types, dimensionLiterals; consumed by analyzers-modern facade.
 * Responsibilities: Export rule definitions for language modernizers within LOC budget (< 900 LOC).
 * Exit Semantics & Design Rationale: Immutable rule catalog array; zero runtime side-effects.
 */

import {
    defineRuleCompact,
    SEVERITY_INFO,
    SEVERITY_ERROR,
    LANGUAGE_TYPESCRIPT,
    LANGUAGE_JAVASCRIPT,
    LANGUAGE_RUST,
    LANGUAGE_GO,
    LANGUAGE_SHELL,
    LANGUAGE_POWERSHELL,
    LANGUAGE_PYTHON,
} from '../types';
import type { RuleDefinition } from '../types';

import {
    ANALYZER_TYPESCRIPT_MODERN,
    ANALYZER_RUST_MODERN,
    ANALYZER_VSCODE_EXTENSION,
} from '../../scoring/dimension-literals';

const ANALYZER_GO_MODERN = 'go-modern';
const ANALYZER_SHELL_LINT = 'shell-lint';
const ANALYZER_SIMPLIFY = 'simplify';
const ANALYZER_PYTHON_MODERN = 'python-modern';

const LANGUAGES_TS_FAMILY: readonly string[] = [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT];

/**
 * Polyglot language modernization rule definitions.
 */
export const ANALYZER_MODERN_LANGUAGE_RULES: readonly RuleDefinition[] = [
    defineRuleCompact({
        id: 'GOM-CTX-001',
        analyzer: ANALYZER_GO_MODERN,
        languages: [LANGUAGE_GO],
        summary: 'context.Context is not the first parameter of the function.',
        remediation:
            'Move ctx context.Context to the first parameter position according to Go conventions.',
    }),
    defineRuleCompact({
        id: 'GOM-ERR-001',
        analyzer: ANALYZER_GO_MODERN,
        languages: [LANGUAGE_GO],
        summary: 'Error return value silently discarded with blank identifier (_).',
        remediation: 'Explicitly check error or document ignore rationale.',
    }),
    defineRuleCompact({
        id: 'GOM-STYLE-001',
        analyzer: ANALYZER_GO_MODERN,
        languages: [LANGUAGE_GO],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Method receiver naming does not adhere to Go conventions.',
        remediation: 'Use a short 1-2 letter identifier consistent with the type name.',
    }),
    defineRuleCompact({
        id: 'GOM-STYLE-002',
        analyzer: ANALYZER_GO_MODERN,
        languages: [LANGUAGE_GO],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Error variable is not prefixed with err.',
        remediation: 'Rename error variable to begin with err (e.g., errFoo).',
    }),
    defineRuleCompact({
        id: 'GOM-STYLE-003',
        analyzer: ANALYZER_GO_MODERN,
        languages: [LANGUAGE_GO],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Exported package comment or package name does not conform to Go conventions.',
        remediation: 'Add standard package doc comment or correct package naming.',
    }),

    defineRuleCompact({
        id: 'PS-ALIAS-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'PowerShell script uses deprecated command alias.',
        remediation: 'Replace alias with the canonical full Cmdlet name.',
    }),
    defineRuleCompact({
        id: 'PS-CMDLET-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Function name does not conform to standard Verb-Noun naming convention.',
        remediation: 'Refactor function name using approved PowerShell verbs and nouns.',
    }),
    defineRuleCompact({
        id: 'PS-DOC-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        summary: 'PowerShell script or function lacks standard documentation comment header.',
        remediation:
            'Add standard comment-based help block (<# .SYNOPSIS ... #>) or metadata header.',
    }),
    defineRuleCompact({
        id: 'PS-ERROR-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        summary: 'Empty catch block or unhandled error detected in PowerShell script.',
        remediation: 'Add error logging and explicit handling to catch block.',
    }),
    defineRuleCompact({
        id: 'PS-PARAM-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Param block lacks [CmdletBinding()] or parameters lack explicit types.',
        remediation: 'Add [CmdletBinding()] and strongly type all parameters.',
    }),
    defineRuleCompact({
        id: 'PS-SAFE-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Interactive input cmdlet used without non-interactive terminal guard.',
        remediation:
            'Guard interactive input with [Environment]::UserInteractive or support -Force.',
    }),
    defineRuleCompact({
        id: 'PS-SEC-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Dynamic Invoke-Expression (iex) with variable input risks code injection.',
        remediation: 'Use the call operator (& $cmd @params) or direct function invocation.',
    }),
    defineRuleCompact({
        id: 'PS-TRAP-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        summary: 'Critical system handle created without try-finally resource disposal.',
        remediation: 'Wrap handle usage in try-finally block to guarantee resource release.',
    }),
    defineRuleCompact({
        id: 'PS-VERB-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_POWERSHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Unapproved PowerShell verb used in function name.',
        remediation: 'Use an approved standard verb listed by Get-Verb.',
    }),
    defineRuleCompact({
        id: 'PYM-SHADOW-001',
        analyzer: ANALYZER_PYTHON_MODERN,
        languages: [LANGUAGE_PYTHON],
        summary: 'Variable or parameter shadows a Python core built-in identifier.',
        remediation:
            'Rename variable to avoid namespace collisions with built-in functions or types.',
    }),
    defineRuleCompact({
        id: 'RSM-CAST-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Naked numeric as cast can cause silent truncation or wrapping.',
        remediation: 'Use TryFrom/try_into() or From/from() to prevent silent numeric overflow.',
    }),
    defineRuleCompact({
        id: 'RSM-CLONE-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'clone() result is used solely for comparison or length check.',
        remediation: 'Borrow for comparison rather than creating an expensive duplicate.',
    }),
    defineRuleCompact({
        id: 'RSM-ELSE-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Single-branch early exit in if-let should migrate to let-else.',
        remediation: 'Migrate if let ... else { return/break; } to let-else syntax (Rust 1.65+).',
    }),
    defineRuleCompact({
        id: 'RSM-EXP-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Naked expect() call in production code risks unclassified panic.',
        remediation: 'Propagate with ? or classify error using context() or map_err().',
    }),
    defineRuleCompact({
        id: 'RSM-EXTERN-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Obsolete extern crate declaration detected.',
        remediation:
            'Remove extern crate (deprecated since Rust 2018 edition) and use dependencies directly.',
    }),
    defineRuleCompact({
        id: 'RSM-FIND-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Manual for loop search with early return detected.',
        remediation: 'Use idiomatic iterator methods such as find(), any(), or position().',
    }),
    defineRuleCompact({
        id: 'RSM-FORMAT-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Format macro uses positional argument {}.',
        remediation: 'Use inline variable capture "{value}" for compile-time verified formatting.',
    }),
    defineRuleCompact({
        id: 'RSM-LOCK-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'std::sync lock guard held across .await in async function.',
        remediation:
            'Avoid holding synchronous lock guards across await; use tokio::sync::Mutex or narrow scope.',
    }),
    defineRuleCompact({
        id: 'RSM-MACRO-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Deprecated #[macro_use] textual macro import detected.',
        remediation:
            'Explicitly import macros via use statements to maintain provenance traceability.',
    }),
    defineRuleCompact({
        id: 'RSM-PNC-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Production code contains naked crash macro (panic!, todo!, unimplemented!, unreachable!).',
        remediation: 'Return a strongly-typed Result error instead of crashing the process.',
    }),
    defineRuleCompact({
        id: 'RSM-SAF-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Unsafe block or function lacks preceding // SAFETY: invariant proof comment.',
        remediation:
            'Document validity, pointer bounds, and lifetime invariants with a // SAFETY: comment.',
    }),
    defineRuleCompact({
        id: 'RSM-STR-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Function signature accepts &String parameter.',
        remediation:
            'Use &str (or impl AsRef<str>) for idiomatic flexibility without forcing heap allocation.',
    }),
    defineRuleCompact({
        id: 'RSM-TRY-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Deprecated try! macro detected in Rust codebase.',
        remediation: 'Migrate to the standard ? operator.',
    }),
    defineRuleCompact({
        id: 'RSM-UNWRAP-001',
        analyzer: ANALYZER_RUST_MODERN,
        languages: [LANGUAGE_RUST],
        summary: 'Naked unwrap() called on fallible Result or Option.',
        remediation: 'Propagate errors via ? or use expect("reason") documenting invariants.',
    }),
    defineRuleCompact({
        id: 'SH-ARRAY-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Using $* instead of "$@" breaks argument word splitting.',
        remediation: 'Use "$@" to preserve positional argument boundaries.',
    }),
    defineRuleCompact({
        id: 'SH-CMD-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Deprecated backtick command substitution syntax detected.',
        remediation: 'Migrate to modern standard $(...) command substitution.',
    }),
    defineRuleCompact({
        id: 'SH-COND-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        summary:
            'Bash script uses fragile single bracket syntax [ ... ] with compound conditions or regex.',
        remediation:
            'Use standard [[ ... ]] syntax for bash scripts or strictly POSIX-compliant test constructs.',
    }),
    defineRuleCompact({
        id: 'SH-DEPR-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Using single bracket [ or legacy test syntax in Bash scripts.',
        remediation: 'Migrate to modern [[ ... ]] test construct in Bash scripts.',
    }),
    defineRuleCompact({
        id: 'SH-DOC-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        summary: 'Shell script lacks standard module documentation contract header.',
        remediation:
            'Add standard module header (# Module:, # Description:, # Usage:) near script start.',
    }),
    defineRuleCompact({
        id: 'SH-ECHO-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Non-portable echo -e or echo -n flag used.',
        remediation: 'Migrate to POSIX-standard printf command for deterministic output.',
    }),
    defineRuleCompact({
        id: 'SH-EOL-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Shell script contains CRLF line endings; execution fails on POSIX platforms.',
        remediation: 'Convert line endings from CRLF to LF using dos2unix or editor setting.',
    }),
    defineRuleCompact({
        id: 'SH-ERR-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        summary: 'Critical command execution lacks exit code validation.',
        remediation: 'Enforce exit code checks using || exit or set -e.',
    }),
    defineRuleCompact({
        id: 'SH-EXIT-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        summary: 'Command expected to return non-zero exit codes executed bare under set -e.',
        remediation:
            'Capture exit status explicitly: STATUS=0; cmd || STATUS=$? or wrap in if statement.',
    }),
    defineRuleCompact({
        id: 'SH-INIT-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        summary: 'Shell script header does not declare strict mode (set -euo pipefail).',
        remediation: 'Add set -euo pipefail at script start to harden robustness.',
    }),
    defineRuleCompact({
        id: 'SH-QUOTE-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        summary: 'Unquoted parameter expansion risks unexpected word splitting and globbing.',
        remediation: 'Quote variable expansions using "$var".',
    }),
    defineRuleCompact({
        id: 'SH-READ-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_INFO,
        summary: 'read command lacks -r flag, allowing backslashes to be mangled.',
        remediation: 'Use read -r to read raw input text safely.',
    }),
    defineRuleCompact({
        id: 'SH-SAFE-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Interactive read command lacks timeout or TTY detection guard.',
        remediation:
            'Add a timeout flag (read -t 10) or verify terminal interactivity ([[ -t 0 ]]).',
    }),
    defineRuleCompact({
        id: 'SH-SEC-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Dynamic eval execution with variable expansion risks command injection.',
        remediation: 'Use array invocation ("${CMD[@]}") or direct dispatch instead of eval.',
    }),
    defineRuleCompact({
        id: 'SH-TRAP-001',
        analyzer: ANALYZER_SHELL_LINT,
        languages: [LANGUAGE_SHELL],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Temporary resource created without registering EXIT cleanup trap.',
        remediation: 'Register a cleanup trap immediately after creating temporary resources.',
    }),
    defineRuleCompact({
        id: 'SIM-BOOL-001',
        analyzer: ANALYZER_SIMPLIFY,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Redundant explicit comparison against boolean literal.',
        remediation: 'Simplify to direct condition evaluation or boolean negation.',
    }),
    defineRuleCompact({
        id: 'SIM-ELSE-001',
        analyzer: ANALYZER_SIMPLIFY,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Redundant else branch after early termination statement (return, throw, break).',
        remediation: 'Remove redundant else and unindent the following code block.',
    }),
    defineRuleCompact({
        id: 'SIM-GUARD-001',
        analyzer: ANALYZER_SIMPLIFY,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        defaultSeverity: SEVERITY_INFO,
        summary: 'Inverted precondition check causes excessive nested indentation.',
        remediation: 'Invert condition and extract early return guard clause.',
    }),
    defineRuleCompact({
        id: 'TSM-ANY-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Explicit any disables type checking for this expression.',
        remediation: 'Replace with unknown with type narrowing, or specific generic/union types.',
    }),
    defineRuleCompact({
        id: 'TSM-ARGS-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Legacy arguments object detected.',
        remediation:
            'Use rest parameters (...args) which are statically typed and supported by compilers.',
    }),
    defineRuleCompact({
        id: 'TSM-CTOR-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Invoking Array/Object/String/Number/Boolean wrapper constructors with new.',
        remediation: 'Use object/array literals or primitive type-casting functions without new.',
    }),
    defineRuleCompact({
        id: 'TSM-DISP-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'VS Code event listener or Disposable not registered in subscriptions container.',
        remediation:
            'Register disposable via context.subscriptions.push(...) or lifecycle container to prevent memory leaks.',
    }),
    defineRuleCompact({
        id: 'TSM-INCLUDES-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Using indexOf comparison with -1 or 0 to test collection membership.',
        remediation: 'Use includes(value) for improved readability and intent.',
    }),
    defineRuleCompact({
        id: 'TSM-REPLACE-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'String.prototype.replace() with string pattern only replaces the first match.',
        remediation: 'Use replaceAll() when replacing all occurrences is intended.',
    }),
    defineRuleCompact({
        id: 'TSM-REQUIRE-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'CommonJS require() call mixed inside ECMAScript module (ESM).',
        remediation: 'Migrate to ES import statements to maintain a single module system.',
    }),
    defineRuleCompact({
        id: 'TSM-SPREAD-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Using Object.assign({}, ...) for shallow object copying.',
        remediation: 'Use object spread syntax ({ ...source }) instead.',
    }),
    defineRuleCompact({
        id: 'TSM-SUBSTR-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Deprecated String.prototype.substr() method detected.',
        remediation: 'Migrate to slice(start, start + length).',
    }),
    defineRuleCompact({
        id: 'TSM-TYPE-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Named import used exclusively in type positions.',
        remediation: 'Use import type { ... } so bindings are erased at compile-time.',
    }),
    defineRuleCompact({
        id: 'TSM-VAR-001',
        analyzer: ANALYZER_TYPESCRIPT_MODERN,
        languages: LANGUAGES_TS_FAMILY,
        summary: 'Legacy var declaration detected (function scoped with hoisting side-effects).',
        remediation: 'Use const by default, or let when re-assignment is required.',
    }),
    defineRuleCompact({
        id: 'VSC-I18N-001',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        summary: 'User-visible notification message hardcodes string literal without localization.',
        remediation: 'Wrap message with vscode.l10n.t(...) or bilingual dictionary constant.',
    }),
    defineRuleCompact({
        id: 'VSC-MEM-001',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'VS Code Disposable resource created without being pushed to context.subscriptions.',
        remediation:
            'Register with context.subscriptions.push(...) or track within composite Disposable.',
    }),
    defineRuleCompact({
        id: 'VSC-PERF-001',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        summary: 'Synchronous file I/O executed on Extension Host main thread blocks editor UI.',
        remediation: 'Migrate to fs.promises or vscode.workspace.fs asynchronous I/O APIs.',
    }),
    defineRuleCompact({
        id: 'VSC-PERF-002',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        summary:
            'Webview CSS transition directly animates geometry layout property triggering browser reflow.',
        remediation:
            'Replace geometry layout transition (width/height/top/left) with transform or opacity.',
    }),
    defineRuleCompact({
        id: 'VSC-UI-001',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        summary:
            'Webview collection list rendering lacks bounded density or folding controls (>5 items).',
        remediation:
            'Implement bounded threshold folding or pagination controls for Webview dynamic collections.',
    }),
    defineRuleCompact({
        id: 'VSC-UI-002',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Webview UI contains hardcoded monochrome colors instead of theme CSS variables.',
        remediation:
            'Replace hardcoded hex colors with VS Code CSS theme variables (var(--vscode-*)).',
    }),
    defineRuleCompact({
        id: 'VSC-UI-003',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        summary: 'Webview interactive form control lacks accessible label binding (WCAG 4.1.2).',
        remediation: 'Add aria-label, aria-labelledby, or bind with <label for="...">.',
    }),
    defineRuleCompact({
        id: 'VSC-UI-004',
        analyzer: ANALYZER_VSCODE_EXTENSION,
        languages: [LANGUAGE_TYPESCRIPT, LANGUAGE_JAVASCRIPT],
        summary:
            'Webview interactive state style changes must not dynamically modify border width triggering layout jitter.',
        remediation:
            'Use box-shadow: inset 0 0 0 <width> <color> or static transparent borders for hover/active states.',
    }),
];
