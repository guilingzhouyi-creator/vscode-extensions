/**
 * Module: Static Analysis Engine — Governance & Code Quality Rules
 * File Path: src/analyzers/governance.ts
 * Architecture Role: Registry-driven, cross-language quality gate; converts accumulated rule
 *   violations into canonical, deduplicated Issue records inside the shared traversal
 * Dependencies & Triggers: core types, NormalizedNode, runStreaming, governance
 *   types/languageProfiles/registry, plus `OxcAdapter`; triggered when
 *   the declarative `analyzers.governance` entry is enabled by CLI / CI / daemon scans
 * Responsibilities: Resolve per-language capabilities and rule sets once per file; run
 *   pre-filtered node rules in `visit` and file rules once in `finalize`; map each violation
 *   to an Issue carrying category, risk, rationale and fixability metadata
 * Exit Semantics & Design Rationale: analyze() is the standalone contract, finalize() the
 *   multiplexed one; the analyzer has no error path of its own, returning [] when no rule
 *   applies, and registry lookups fall back to defaults so a partial rule set still yields a
 *   usable report. Rules stay in the registry, so one traversal serves every language.
 */
import type * as ts from 'typescript';
import type { Analyzer, AnalyzerContext, Issue, IssueLocation } from '../core/types';
import { NodeKind, type NormalizedNode } from '../core/ast/multilang';
import { runStreaming } from '../core/ast/traverse';
import type {
    GovernanceIssueDetail,
    GovernanceRule,
    GovernanceViolation,
    LanguageCapabilities,
    RuleEvaluationContext,
} from '../core/governance/types';
import { resolveLanguageProfile } from '../core/governance/language-profiles';
import { getMaskedSource } from '../core/policy/source-mask';
import { OxcAdapter } from '../core/ast/oxc-adapter';
import type { GovernanceRegistry } from '../core/governance/registry';
import { getDefaultGovernanceRegistry } from '../core/governance/registry';
import type { AgentActionablePayload } from '../core/types';
import { resolveRuleTaxonomy } from '../core/governance/standard-terminology';
import {
    CODE_NUM_PRECISION_LOSSY,
    CODE_GOV_PROSE_SANITIZATION,
    CODE_GOV_LOGIC_GUARD,
    CODE_GOV_FACADE_DECOUPLING,
} from '../core/constants/rule-codes';

/**
 * Modern Governance & Code Quality Analyzer for registry-driven cross-language gating.
 *
 * Evaluates source files across 8 core quality dimensions:
 * - standardization, file_structure, code_logic, type_system,
 * - exception_safety, debug_logging, performance, maintainability.
 *
 * Provides a generalized, cross-language modern quality gate for architecture and script audits.
 * Single-pass multiplexed traversal integration with zero duplicate walks.
 */
function matchesTextTrigger(rule: GovernanceRule, content: string): boolean {
    const trigger = rule.textTrigger;
    if (!trigger) return true;
    if (typeof trigger === 'string') {
        return content.includes(trigger);
    }
    for (let i = 0; i < trigger.length; i++) {
        if (content.includes(trigger[i])) return true;
    }
    return false;
}

function isGovernanceCandidate(node: NormalizedNode): boolean {
    return Boolean(
        node.functionLike || node.kind === NodeKind.Function || node.kind === NodeKind.Method,
    );
}

function pushViolations(
    target: GovernanceViolation[],
    result: GovernanceViolation[] | null | undefined,
): void {
    if (!result || result.length === 0) return;
    for (let i = 0; i < result.length; i++) {
        target.push(result[i]);
    }
}

function dispatchGovernanceRules(
    rules: GovernanceRule[] | undefined,
    evalCtx: RuleEvaluationContext,
    violations: GovernanceViolation[],
): void {
    if (!rules) return;
    for (let i = 0; i < rules.length; i++) {
        pushViolations(violations, rules[i].checkNode!(evalCtx));
    }
}

function resolveGovernanceLocation(
    violation: GovernanceViolation,
    filePath: string,
): IssueLocation {
    return {
        file: filePath,
        start: { line: violation.line, column: violation.column },
        end: {
            line: violation.endLine ?? violation.line,
            column: violation.endColumn ?? violation.column + 1,
        },
    };
}

function resolveGovernanceDetail(
    violation: GovernanceViolation,
    rule: GovernanceRule | undefined,
    targetLanguage: string,
): GovernanceIssueDetail {
    const category = rule?.category || 'standardization';
    const risk = rule?.risk || 'medium';
    const rationale = rule?.rationale || '';
    const isFixable = rule?.isFixable ?? false;
    const fixable = violation.fixable !== undefined ? violation.fixable : isFixable;

    return {
        category,
        risk,
        rationale,
        fixable,
        targetLanguage,
        ruleId: violation.ruleId,
        suggestedPatch: violation.suggestedPatch,
        ...violation.customDetail,
    };
}

function buildGovernanceIssue(
    issueId: string,
    analyzerName: string,
    violation: GovernanceViolation,
    rule: GovernanceRule | undefined,
    loc: IssueLocation,
    detail: GovernanceIssueDetail,
    actionable?: AgentActionablePayload,
): Issue {
    const severity = rule?.severity || 'warning';
    const issue: Issue = {
        id: issueId,
        analyzer: analyzerName,
        rule: violation.ruleId,
        severity,
        message: violation.message,
        location: loc,
        detail,
        suggestion: violation.suggestion,
    };
    if (actionable) {
        issue.actionable = actionable;
    }
    if (violation.evidence) {
        issue.evidence = violation.evidence;
    }
    return issue;
}

const SHARED_OXC_ADAPTER = new OxcAdapter();

/**
 * Static governance analyzer enforcing architectural boundaries,
 * language profiles, and safety rules.
 */
export class GovernanceAnalyzer implements Analyzer {
    name = 'governance' as const;
    readonly visitFunctionLikeOnly = true;
    readonly visitKinds = [NodeKind.Function, NodeKind.Method] as const;
    readonly skipOtherPlaceholder = true;

    private registry: GovernanceRegistry;
    private violations: GovernanceViolation[] = [];
    private capabilities!: LanguageCapabilities;
    private lines: string[] = [];
    private maskedLines: string[] = [];
    private hasCheckedFile = false;
    private nodeRules: GovernanceRule[] = [];
    private fileRules: GovernanceRule[] = [];
    private reusableEvalCtx: RuleEvaluationContext | null = null;
    /** Node-level rules grouped by target NodeKind for dispatch optimization. */
    private nodeRulesByKind: Map<string, GovernanceRule[]> = new Map();
    private cachedLangId = '';
    private cachedOptionsRules: unknown = undefined;
    private cachedNodeRules: GovernanceRule[] = [];
    private cachedFileRules: GovernanceRule[] = [];
    private cachedNodeRulesByKind: Map<string, GovernanceRule[]> = new Map();
    private cachedWildcardOnly = false;
    private useDirectWildcardNodeDispatch = false;

    constructor(registry?: GovernanceRegistry) {
        this.registry = registry || getDefaultGovernanceRegistry();
    }

    public resetState(): void {
        this.violations = [];
        this.capabilities = undefined as any;
        this.lines = [];
        this.maskedLines = [];
        this.hasCheckedFile = false;
        this.nodeRules = [];
        this.fileRules = [];
        this.reusableEvalCtx = null;
        this.nodeRulesByKind = this.cachedNodeRulesByKind;
        this.useDirectWildcardNodeDispatch = false;
    }

    private resolveCachedLanguageRules(
        languageId: string,
        options: Record<string, any> | undefined,
    ): void {
        const optRules = options?.rules;
        if (this.cachedLangId === languageId && this.cachedOptionsRules === optRules) return;
        const rules = this.registry.getRulesForLanguage(languageId, options);
        const nodeRules: GovernanceRule[] = [];
        const fileRules: GovernanceRule[] = [];
        for (let i = 0; i < rules.length; i++) {
            const rule = rules[i];
            if (typeof rule.checkNode === 'function') nodeRules.push(rule);
            if (typeof rule.checkFile === 'function') fileRules.push(rule);
        }
        this.cachedLangId = languageId;
        this.cachedOptionsRules = optRules;
        this.cachedNodeRules = nodeRules;
        this.cachedFileRules = fileRules;
        this.cachedNodeRulesByKind = this.registry.groupNodeRulesByKind(nodeRules);
        this.cachedWildcardOnly =
            this.cachedNodeRulesByKind.size === 1 && this.cachedNodeRulesByKind.has('*');
    }

    private filterTriggeredNodeRules(content: string): void {
        const base = this.cachedNodeRules;
        const filtered: GovernanceRule[] = [];
        for (let i = 0; i < base.length; i++) {
            if (matchesTextTrigger(base[i], content)) filtered.push(base[i]);
        }
        if (filtered.length === base.length) {
            this.nodeRules = base;
            this.nodeRulesByKind = this.cachedNodeRulesByKind;
            this.useDirectWildcardNodeDispatch = this.cachedWildcardOnly;
            return;
        }
        this.nodeRules = filtered;
        this.nodeRulesByKind =
            filtered.length > 0
                ? this.registry.groupNodeRulesByKind(filtered)
                : this.cachedNodeRulesByKind;
        this.useDirectWildcardNodeDispatch = false;
    }

    private ensureInitialized(ctx: AnalyzerContext): void {
        if (this.capabilities) return;
        this.capabilities = resolveLanguageProfile(ctx.filePath, ctx.adapter?.id);
        if (ctx.lines && ctx.maskedLines) {
            this.lines = ctx.lines as string[];
            this.maskedLines = ctx.maskedLines as string[];
        } else if (ctx.content) {
            const ms = getMaskedSource(ctx.content, this.capabilities.languageId);
            this.lines = ms.raw;
            this.maskedLines = ms.masked;
        } else {
            this.lines = [];
            this.maskedLines = [];
        }
        this.resolveCachedLanguageRules(this.capabilities.languageId, ctx.options);
        this.fileRules = this.cachedFileRules;
        if (ctx.content) {
            this.filterTriggeredNodeRules(ctx.content);
        } else {
            this.nodeRules = this.cachedNodeRules;
            this.nodeRulesByKind = this.cachedNodeRulesByKind;
            this.useDirectWildcardNodeDispatch = this.cachedWildcardOnly;
        }

        this.reusableEvalCtx = {
            node: undefined as unknown as NormalizedNode,
            ctx,
            parent: undefined,
            grandparent: undefined,
            depth: 0,
            className: null,
            binding: null,
            capabilities: this.capabilities,
            filePath: ctx.filePath,
            content: ctx.content,
            lines: this.lines,
            masked: this.maskedLines,
        };
    }

    analyze(sourceFile: ts.SourceFile, ctx: AnalyzerContext): Issue[] {
        this.resetState();
        this.ensureInitialized(ctx);

        const adapter = SHARED_OXC_ADAPTER;
        if (this.nodeRules.length === 0) {
            return this.finalize({ ...ctx, sourceFile, adapter });
        }

        const content =
            sourceFile && typeof sourceFile.text === 'string' ? sourceFile.text : ctx.content || '';
        const root = ctx.root ?? adapter.parse(content, ctx.filePath).root;

        return runStreaming(adapter, root, [
            { analyzer: this, ctx: { ...ctx, sourceFile, root, adapter } },
        ]);
    }

    visit(
        node: NormalizedNode,
        ctx: AnalyzerContext,
        parent: NormalizedNode | undefined,
        grandparent: NormalizedNode | undefined,
        depth: number,
        className: string | null,
        binding: string | null,
    ): void {
        if (!this.capabilities) this.ensureInitialized(ctx);
        if (this.nodeRules.length === 0 || !isGovernanceCandidate(node)) return;

        const evalCtx = this.reusableEvalCtx!;
        evalCtx.node = node;
        evalCtx.ctx = ctx;
        evalCtx.parent = parent;
        evalCtx.grandparent = grandparent;
        evalCtx.depth = depth;
        evalCtx.className = className;
        evalCtx.binding = binding;

        if (this.useDirectWildcardNodeDispatch) {
            dispatchGovernanceRules(this.nodeRules, evalCtx, this.violations);
            return;
        }
        dispatchGovernanceRules(this.nodeRulesByKind.get(node.kind), evalCtx, this.violations);
        dispatchGovernanceRules(this.nodeRulesByKind.get('*'), evalCtx, this.violations);
    }

    private runFileRules(ctx: AnalyzerContext): void {
        if (this.hasCheckedFile) return;
        this.hasCheckedFile = true;
        if (this.fileRules.length === 0) return;

        const evalCtx = this.reusableEvalCtx!;
        evalCtx.node = ctx.root;
        evalCtx.ctx = ctx;
        evalCtx.parent = undefined;
        evalCtx.grandparent = undefined;
        evalCtx.depth = 0;
        evalCtx.className = null;
        evalCtx.binding = null;

        const content = ctx.content || '';
        for (let i = 0; i < this.fileRules.length; i++) {
            const rule = this.fileRules[i];
            if (content && !matchesTextTrigger(rule, content)) continue;
            pushViolations(this.violations, rule.checkFile!(evalCtx));
        }
    }

    private deriveGovernanceActionable(
        violation: GovernanceViolation,
        _loc: IssueLocation,
    ): AgentActionablePayload | undefined {
        if (violation.actionable) {
            return violation.actionable;
        }

        const taxonomy = resolveRuleTaxonomy(violation.ruleId);
        if (violation.ruleId === 'NUM-PREC-001') {
            return {
                action: 'align_numeric_precision',
                code: CODE_NUM_PRECISION_LOSSY,
                taxonomy,
                safeToAutomate: true,
                templateSnippet: 'Math.round(val * 100) / 100 + 0',
                targetArguments: {
                    matchedExpression: violation.customDetail?.matchedExpression,
                    standardPrecision: 0.01,
                },
            };
        }
        if (violation.ruleId === 'GOV-SAN-002') {
            return {
                action: 'sanitize_prose_terminology',
                code: CODE_GOV_PROSE_SANITIZATION,
                taxonomy,
                safeToAutomate: false,
                templateSnippet: 'State verifiable technical scope and bounds.',
                targetArguments: {
                    forbiddenTerm: violation.customDetail?.term,
                    category: violation.customDetail?.category,
                },
            };
        }
        if (violation.ruleId === 'GOV-LOG-001') {
            return {
                action: 'apply_guard_clause',
                code: CODE_GOV_LOGIC_GUARD,
                taxonomy,
                safeToAutomate: true,
                templateSnippet: 'if (!condition) return defaultValue;',
                targetArguments: {
                    maxNesting: violation.customDetail?.maxNesting,
                    threshold: violation.customDetail?.threshold,
                },
            };
        }
        if (violation.ruleId === 'GOV-LOG-002' || violation.ruleId === 'ARCH-FAC-001') {
            return {
                action: 'decouple_facade',
                code: CODE_GOV_FACADE_DECOUPLING,
                taxonomy,
                safeToAutomate: false,
                templateSnippet: 'Inline export target or add substantive contract logic.',
            };
        }
        if (violation.suggestedPatch) {
            return {
                action: 'replace_token',
                code: `AR:GOV:${violation.ruleId.replace(/[^A-Za-z0-9]/g, '_')}`,
                taxonomy,
                safeToAutomate: Boolean(violation.fixable),
                templateSnippet: violation.suggestedPatch,
            };
        }
        return undefined;
    }

    private recordViolationIssue(
        violation: GovernanceViolation,
        ctx: AnalyzerContext,
        seenIds: Set<string>,
        issues: Issue[],
    ): void {
        const issueId = `governance:${violation.ruleId}:${ctx.filePath}:${violation.line}`;
        if (seenIds.has(issueId)) return;
        seenIds.add(issueId);

        const rule = this.registry.get(violation.ruleId);
        const loc = resolveGovernanceLocation(violation, ctx.filePath);
        const detail = resolveGovernanceDetail(violation, rule, this.capabilities.languageId);
        const actionable = this.deriveGovernanceActionable(violation, loc);
        issues.push(
            buildGovernanceIssue(issueId, this.name, violation, rule, loc, detail, actionable),
        );
    }

    finalize(ctx: AnalyzerContext): Issue[] {
        // Source-code governance (naming, headers, type rules) does not apply to documentation
        // prose: markdown is audited by the dedicated `docs` analyzer instead.
        if (ctx.filePath.endsWith('.md')) return [];
        this.ensureInitialized(ctx);
        this.runFileRules(ctx);
        if (this.violations.length === 0) return [];

        // Convert accumulated violations to canonical Issue records carrying category, risk,
        // rationale and fixability metadata.
        const issues: Issue[] = [];
        const seenIds = new Set<string>();

        for (let i = 0; i < this.violations.length; i++) {
            this.recordViolationIssue(this.violations[i], ctx, seenIds, issues);
        }

        return issues;
    }
}
