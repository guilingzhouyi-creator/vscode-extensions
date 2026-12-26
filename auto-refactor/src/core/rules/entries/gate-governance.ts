/**
 * Module: Core Engine — Rule Registry (gate governance entries)
 * File Path: src/core/rules/entries/gate-governance.ts
 * Architecture Role: Declarative rule metadata for repository gate architecture governance;
 *   concatenated into RULE_REGISTRY single source of truth.
 * Dependencies & Triggers: core rule types, defineRule(); consumed by ../registry.ts.
 * Responsibilities: Declare identity, severity, summary, remediation, and doc anchors for
 *   all 16 canonical GUARD-* rules:
 *   - GUARD-SYS-001: Missing gate system (no hooks and no CI);
 *   - GUARD-HOOK-001: Missing local left-shift Git hooks;
 *   - GUARD-ISO-001: Dual-tier isomorphism between local gates and remote CI;
 *   - GUARD-ROUTE-001: Hook runtime routing safety and degradation guard;
 *   - GUARD-MSG-001: Commit-msg engineering structure and anti-jargon guard;
 *   - GUARD-MSG-002: Commit-msg objective style and bidirectional bilingual term constraints;
 *   - GUARD-HYG-001: Physical hygiene guard (0-byte file and line ending enforcement);
 *   - GUARD-BUDGET-001: Gate performance tiering (fast staged pre-commit vs full pre-push);
 *   - GUARD-ERR-001: Strict error handling discipline in gate scripts;
 *   - GUARD-SSOT-001: Rule SSOT catalog synchronization;
 *   - GUARD-AST-001: Pre-commit AST staged slice complexity and nesting budget guard;
 *   - GUARD-FAC-001: Gate pipeline facade substantive bearing and vacuous forwarding elimination;
 *   - GUARD-PROC-001: PowerShell gate script non-interactive execution safety guard;
 *   - GUARD-FBK-001: Gate feedback vocabulary and closed four-state status closure guard.
 * Exit Semantics & Design Rationale: Pure metadata; zero runtime execution logic.
 */

import type { RuleDefinition } from '../types';
import {
    ALL_LANGUAGES,
    defineRule,
    RULE_FAMILY_GATE,
    SEVERITY_ERROR,
    SEVERITY_WARNING,
} from '../types';
import {
    ANALYZER_GATE_ARCHITECTURE,
    ANALYZER_SHELL_SAFETY,
} from '../../scoring/dimension-literals';

/**
 * Gate system architecture and engineering governance rule definitions.
 */
export const GATE_GOVERNANCE_RULES: readonly RuleDefinition[] = [
    defineRule({
        id: 'GUARD-SYS-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Repository completely lacks a gate defense system (no Git hooks and no CI pipeline detected).',
        remediation:
            'Scaffold a standardized 2-tier gate system with pre-commit, commit-msg, pre-push hooks and CI workflow.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-sys-001',
    }),
    defineRule({
        id: 'GUARD-HOOK-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_WARNING,
        summary:
            'Repository lacks local left-shift Git hooks; all defect feedback relies solely on remote CI.',
        remediation:
            'Install local Git hooks (.githooks or .husky) to catch hygiene and regression defects prior to git commit.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-hook-001',
    }),
    defineRule({
        id: 'GUARD-ISO-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Dual-tier gate boundary is not isomorphic; remote CI checks are not mirrored in local hooks.',
        remediation:
            'Ensure local gate scripts mirror CI pipeline checks to achieve dual-tier isomorphism.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-iso-001',
    }),
    defineRule({
        id: 'GUARD-ROUTE-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Git hook router invokes fragile shell or Windows PS 5.1 directly without cross-platform safety fallback.',
        remediation:
            'Route hooks via cross-platform pwsh with bash fallback; avoid fragile /bin/sh or Windows PowerShell 5.1.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-route-001',
    }),
    defineRule({
        id: 'GUARD-MSG-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Gate system lacks structured commit-msg validation for Conventional Commits and anti-jargon hygiene.',
        remediation:
            'Implement structured commit-msg gate enforcing conventional commits and structured sections.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-msg-001',
    }),
    defineRule({
        id: 'GUARD-HYG-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Pre-commit gate does not enforce physical hygiene: lacks zero-byte empty file detection.',
        remediation:
            'Add physical hygiene gate to pre-commit to block 0-byte empty files and CRLF line endings.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-hyg-001',
    }),
    defineRule({
        id: 'GUARD-BUDGET-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_WARNING,
        summary:
            'Pre-commit gate runs unconstrained whole-repo test suites without staged-file filtering, risking budget overrun.',
        remediation:
            'Tier gate performance: keep pre-commit under 2s on staged files; defer full regressions to pre-push.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-budget-001',
    }),
    defineRule({
        id: 'GUARD-ERR-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Gate script lacks strict error termination flags, risking silent failures and false-positive gate passes.',
        remediation:
            "Enforce strict error flags (set -euo pipefail or $ErrorActionPreference = 'Stop') in all gate scripts.",
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-err-001',
    }),
    defineRule({
        id: 'GUARD-BASE-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Quality baseline ratchet guard: the multidimensional self-audit (volume budget, reverse layer coupling, standardization balance) must not regress below its frozen baseline.',
        remediation:
            'Restore the dimension that regressed, or record an approved baseline update with a documented rationale.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-base-001',
    }),
    defineRule({
        id: 'GUARD-SSOT-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Gate system lacks single-source-of-truth rule catalog verification, risking rule drift.',
        remediation: 'Synchronize gate rule validation with a centralized single-source catalog.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-ssot-001',
    }),
    defineRule({
        id: 'GUARD-MSG-002',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Commit-msg gate does not enforce bidirectional bilingual style terms constraints (commit-msg-forbidden-terms.json unwired).',
        remediation:
            'Integrate commit-msg-forbidden-terms.json into commit-msg-gate to audit objective factual language.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-msg-002',
    }),
    defineRule({
        id: 'GUARD-AST-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Pre-commit gate lacks AST staged slice complexity and nesting budget check (CC <= 15, Depth <= 4).',
        remediation:
            'Configure validate-staged-slice guard in pre-commit hook to reject commits exceeding AST complexity budgets.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-ast-001',
    }),
    defineRule({
        id: 'GUARD-FAC-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Gate pipeline lacks static validation for facade substantive bearing (ELOC >= 15) and vacuous forwarding elimination.',
        remediation:
            'Incorporate validate-facade-discipline in gate pipelines to ensure facades satisfy substantive bearing budgets.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-fac-001',
    }),
    defineRule({
        id: 'GUARD-PROC-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'PowerShell gate script uses interactive prompts without output redirection guard.',
        remediation:
            'Guard PowerShell interactive prompts with [Environment]::UserInteractive -and -not [Console]::IsOutputRedirected.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-proc-001',
    }),
    defineRule({
        id: 'GUARD-MSG-003',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary: 'Monorepo commit message gate lacks [Project] section or whitelist verification.',
        remediation:
            'Enforce [Project] header verification in commit-msg gate for multi-project repositories.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-msg-003',
    }),
    defineRule({
        id: 'GUARD-PAIR-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_WARNING,
        summary:
            'Dual-platform gate scripts are not paired; missing corresponding .sh or .ps1 gate implementation.',
        remediation:
            'Provide isomorphic dual-platform gate script implementations across scripts/sh and scripts/ps1.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#gate-pair-001',
    }),
    defineRule({
        id: 'GUARD-DESTR-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_SHELL_SAFETY,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Recursive delete operand is a filesystem root, an ancestor directory, a home or profile directory, or an expression derived from one through assignments or loop aliases.',
        remediation:
            'Delete a path the source names literally or builds from a directory the script created, and refuse the operation when the resolved path is a root, a home directory, or empty.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#guard-destr-001',
    }),
    defineRule({
        id: 'GUARD-FBK-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_GATE_ARCHITECTURE,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'Gate feedback vocabulary guard: operator-facing feedback must carry semantic step identifiers and a closed four-state status vocabulary, never positional labels or status synonyms.',
        remediation:
            'Replace positional labels (Gate 3, Rule 5.1, Stage 1:) with registered semantic step identifiers from gate-step-registry.json, and replace bracketed status synonyms with PASS, BLOCK, SKIP, or WARN.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#guard-fbk-001',
    }),
    defineRule({
        id: 'GUARD-VAR-001',
        family: RULE_FAMILY_GATE,
        analyzer: ANALYZER_SHELL_SAFETY,
        canonical: true,
        languages: ALL_LANGUAGES,
        defaultSeverity: SEVERITY_ERROR,
        summary:
            'PowerShell binding writes a read-only automatic variable, so the write throws and the name keeps its previous value.',
        remediation:
            'Rename the binding so it no longer collides with the read-only automatic variable.',
        docsAnchor: 'docs/04-analyzers-and-rules/01-builtin-rules.md#guard-var-001',
    }),
];
