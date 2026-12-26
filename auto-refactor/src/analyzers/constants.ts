/**
 * Module: Static Analysis Engine — Inline Literal Extraction
 * File Path: src/analyzers/constants.ts
 * Architecture Role: Language-agnostic analyzer that turns the engine's single shared
 *   traversal into constant-extraction findings over numeric and string literals
 * Dependencies & Triggers: core types, NodeKind/NormalizedNode, LiteralRecord, locN,
 *   runStreaming, classifyLiteral, plus constants-literal-helper; triggered when the
 *   declarative `analyzers.constants` entry is enabled by CLI / CI / daemon scans
 * Responsibilities: Collect every literal once per file, skipping reused subtrees; rebuild
 *   full-file duplicate groups across warm scans; emit duplicate-literal, magic-number and
 *   hardcoded-string findings; honor magicNumberMin, hardcodedStringMinLength,
 *   duplicateLiteralThreshold, ignoreLiterals and classifyLiterals; skip trivial, const-bound and
 *   tolerated literals, plus the benign-vocabulary literals `classifyLiteral` marks reasonable;
 *   propose constant names, optionally classified semantically
 * Exit Semantics & Design Rationale: analyze() is the standalone contract and finalize() runs
 *   the literal detection stages; duplicate-literal is a full-file multiset, so it is rebuilt
 *   from reused plus fresh records instead of being reused wholesale, keeping warm scans
 *   byte-identical to a cold rescan.
 */
import type * as ts from 'typescript';
import type { Analyzer, AnalyzerContext, Issue } from '../core/types';
import { OxcAdapter } from '../core/ast/oxc-adapter';
import { createLineIssue } from '../core/rules/diagnostic-catalog';
import type { NormalizedNode } from '../core/ast/multilang';
import { NodeKind } from '../core/ast/multilang';
import type { LiteralRecord } from '../core/diff/incremental-state';
import { locN } from '../utils/normalized';
import { runStreaming } from '../core/ast/traverse';
import { classifyLiteral } from '../core/governance/semantic-literals';
import { maskedLinesOfPath } from '../core/policy/source-mask';
import { scanNearLiteralClusters } from '../core/intelligence/near-literal-cluster';
import {
    findUnregisteredRuleDrift,
    isTerminalStatusBadge,
} from '../core/governance/rule-catalog-ssot';
import { checkConstantLayoutAndScope } from '../core/governance/constant-layout-guard';
import { extractConstantEntities } from '../core/diff/constant-relocation-detector';
import { inspectConstantLibraryTopology } from '../core/architecture/constant-library-auditor';
import { detectConstantDrift } from '../core/architecture/constant-drift-guard';
import { arbitrateConstantOwnership } from '../core/architecture/constant-ownership-arbiter';
import { inferFineGrainedFileRole } from '../core/intelligence/file-role-inference';
import { countControlFlowBranches } from '../core/ast/block-scope-utils';
import {
    formatConstantDeclarationSuggestion,
    isConstantDefinitionFile,
} from '../core/intelligence/constant-identity';

import {
    ANALYZER_CONSTANTS,
    CODE_CONST_HARDCODED_STRING,
    CODE_CONST_MAGIC_NUMBER,
    CODE_CONST_NESTED_CONSTANT,
    SEVERITY_WARNING,
    REGEX,
} from '../core/constants';

import {
    TRIVIAL_NUMBERS,
    TEST_SUITE_BENIGN_TOKENS,
    AST_PARSER_BENIGN_TOKENS,
    SCHEMA_PROPERTY_TOKENS,
    WEB_AND_DOM_BENIGN_TOKENS,
    computePositionDelta,
    stripQuotes,
    resolveLiteralIssueData,
    resolveDuplicateThreshold,
    isDataOrConfigFile,
    isTestFile,
    isI18nFile,
    isScriptOrGateFile,
    extractEmbeddedTestLineRanges,
    isInsideEmbeddedTestZone,
    collectDuplicateGroups,
    buildDuplicateIssue,
} from './constants-literal-helper';
import { NUM_KIND, STR_KIND, suggestConstantName } from './suggested-name';
import { isContentlessName } from '../utils/placeholder-names';

function isAlgorithmContext(role: string, filePath: string): boolean {
    if (role === 'algorithm_computation') return true;
    return filePath.includes('/ast/') || filePath.includes('\\ast\\');
}

/**
 * Checks whether a file is exempt from inline constant and magic number extraction.
 *
 * @param role - Inferred architectural file role.
 * @param filePath - Path to file.
 * @returns True if file is test suite, fixture, or script infrastructure.
 */
function isExemptFromConstantScan(role: string, filePath: string): boolean {
    return (
        isTestFile(role, filePath) || role === 'gate_infrastructure' || isScriptOrGateFile(filePath)
    );
}

/** Canonical rule catalog location referenced by drift diagnostics. */
const RULE_CATALOG_REFERENCE = 'scripts/common/rule-catalog.json';

/**
 * Build the diagnostic message for a hardcoded string literal, preferring the most specific
 * finding: unregistered rule ID drift outranks a terminal status badge, which outranks the
 * generic extraction advice.
 *
 * @param fallbackMessage - Message produced by the literal classifier.
 * @param driftedRules - Unregistered rule IDs found inside the literal.
 * @param isBadge - Whether the literal is a terminal status badge.
 * @param inner - Literal text with surrounding quotes removed.
 * @returns The diagnostic message to attach to the issue.
 */
function resolveHardcodedStringMessage(
    fallbackMessage: string,
    driftedRules: readonly string[],
    isBadge: boolean,
    inner: string,
): string {
    if (driftedRules.length > 0) {
        return (
            `String literal contains unregistered rule ID \`${driftedRules.join(', ')}\`. ` +
            `Rule ID must be registered in ${RULE_CATALOG_REFERENCE}.`
        );
    }
    if (isBadge) {
        return `Terminal status badge \`${inner}\` should be centralized in constants module.`;
    }
    return fallbackMessage;
}

/**
 * Detect inline literals that should be promoted to named constants.
 */
export class ConstantsAnalyzer implements Analyzer {
    name = ANALYZER_CONSTANTS;
    readonly visitKinds = [NodeKind.NumericLiteral, NodeKind.StringLiteral] as const;

    private literals: LiteralRecord[] = [];
    private issues: Issue[] = [];

    public resetState(): void {
        this.literals = [];
        this.issues = [];
    }

    analyze(sourceFile: ts.SourceFile, ctx: AnalyzerContext): Issue[] {
        this.resetState();

        const adapter = new OxcAdapter();
        const content =
            sourceFile && typeof sourceFile.text === 'string' ? sourceFile.text : ctx.content || '';
        const ast = adapter.parse(content, ctx.filePath);
        return runStreaming(adapter, ast.root, [
            { analyzer: this, ctx: { ...ctx, sourceFile, root: ast.root, adapter } },
        ]);
    }

    visit(
        node: NormalizedNode,
        ctx: AnalyzerContext,
        parent: NormalizedNode | undefined,
        _grandparent: NormalizedNode | undefined,
        _depth: number,
        _className: string | null,
        _binding: string | null,
    ): void {
        if (node.kind === NodeKind.NumericLiteral || node.kind === NodeKind.StringLiteral) {
            const state = ctx.incremental;
            if (state && state.isReusedLiteral(node)) return;
            this.literals.push({
                value: node.text ?? '',
                numeric: node.kind === NodeKind.NumericLiteral,
                node,
                parent,
                isConstBound: !!node.isConstBound,
                tolerated: !!node.tolerated,
                line: node.start ? node.start.line : 0,
            });
        }
    }

    finalize(ctx: AnalyzerContext): Issue[] {
        const issues: Issue[] = [];
        this.reconcileIncrementalLiterals(ctx.incremental);
        const embeddedTestRanges = extractEmbeddedTestLineRanges(ctx.content);
        if (embeddedTestRanges.length > 0) {
            this.literals = this.literals.filter(
                (lit) => !isInsideEmbeddedTestZone(lit.line, embeddedTestRanges),
            );
        }
        this.issues = issues;

        // Duplicate literal detection: identify repeated literal groups, emit
        // duplicate findings, and collect nodes to suppress from individual checks.
        const duplicateNodes = new Set<NormalizedNode>();
        this.detectDuplicates(ctx, duplicateNodes, issues);

        // Individual literal scanning: detect unextracted magic numbers and
        // hardcoded strings (skipping duplicates).
        this.detectMagicNumbers(ctx, duplicateNodes, issues);
        this.detectHardcodedStrings(ctx, duplicateNodes, issues);

        // Extended constant governance: evaluate nested constants, layout, clusters, and topology.
        this.runExtendedGovernancePasses(ctx, issues);

        return issues;
    }

    private reconcileIncrementalLiterals(state: AnalyzerContext['incremental']): void {
        if (!state) return;
        const prevRecords = state.getPrevLiteralRecords();
        if (prevRecords.length > 0) {
            const reused: LiteralRecord[] = [];
            for (const rec of prevRecords) {
                if (state.isReusedLiteral(rec.node)) reused.push(rec);
            }
            this.literals = [...reused, ...this.literals].sort(computePositionDelta);
        }
        state.setLiteralRecords(this.literals);
    }

    private passNestedConstants(ctx: AnalyzerContext, issues: Issue[]): void {
        const flagNested = ctx.options?.flagNestedConstants !== false;
        if (!flagNested || !ctx.content) return;
        this.detectNestedConstants(ctx, issues);
    }

    private passLiteralClusters(ctx: AnalyzerContext, issues: Issue[]): void {
        const enabled = Boolean(
            ctx.options?.checkConstantClusters || ctx.options?.constantGovernance,
        );
        if (!enabled) return;
        issues.push(...scanNearLiteralClusters(this.literals, ctx.filePath));
    }

    private passConstantLayout(ctx: AnalyzerContext, issues: Issue[]): void {
        const enabled = Boolean(
            ctx.options?.checkConstantLayout || ctx.options?.constantGovernance,
        );
        if (!enabled || !ctx.content) return;
        issues.push(...checkConstantLayoutAndScope(ctx.content, ctx.filePath));
    }

    private arbitrateObservedOwnership(
        observed: Array<{ name: string; normalizedValue: string; filePath: string; line: number }>,
        issues: Issue[],
    ): void {
        for (const item of observed) {
            const { issue } = arbitrateConstantOwnership(
                item.name,
                item.normalizedValue,
                item.filePath,
                item.line,
                [item.filePath],
            );
            if (issue) issues.push(issue);
        }
    }

    private executeTopologyPass(ctx: AnalyzerContext, issues: Issue[]): void {
        if (!ctx.content) return;
        const entities = extractConstantEntities(ctx.content, ctx.filePath);
        const observed = entities.map((entity) => ({
            name: entity.identity.name,
            normalizedValue: entity.fingerprint?.normalizedValue ?? '',
            filePath: ctx.filePath,
            line: entity.identity.line ?? 1,
            isExported: entity.identity.isExported,
        }));
        issues.push(...inspectConstantLibraryTopology(observed, ctx.filePath));
        issues.push(...detectConstantDrift(observed));
        this.arbitrateObservedOwnership(observed, issues);
    }

    private passConstantTopology(ctx: AnalyzerContext, issues: Issue[]): void {
        const enabled = Boolean(
            ctx.options?.checkConstantTopology || ctx.options?.constantGovernance,
        );
        if (!enabled || !ctx.content) return;
        this.executeTopologyPass(ctx, issues);
    }

    private runExtendedGovernancePasses(ctx: AnalyzerContext, issues: Issue[]): void {
        this.passNestedConstants(ctx, issues);
        this.passLiteralClusters(ctx, issues);
        this.passConstantLayout(ctx, issues);
        this.passConstantTopology(ctx, issues);
    }

    private detectMagicNumbers(
        ctx: AnalyzerContext,
        suppress: Set<NormalizedNode>,
        out: Issue[],
    ): void {
        const roleInference = inferFineGrainedFileRole(ctx.filePath, ctx.content?.slice(0, 500));
        if (isExemptFromConstantScan(roleInference.role, ctx.filePath)) return;
        if (ctx.filePath.includes('-styles.') || REGEX.LITERAL.STYLE_FILE_EXT.test(ctx.filePath))
            return;

        const isConstLib = isConstantDefinitionFile(ctx.filePath, ctx.content);
        const isDataOrConfig = isDataOrConfigFile(roleInference.role, ctx.filePath, ctx.content);
        const min = ctx.options.magicNumberMin;
        const classify = Boolean(ctx.options.classifyLiterals);
        const granular = Boolean(ctx.options.granularRules);

        for (const lit of this.literals) {
            if (
                this.shouldSkipMagicNumber(lit, min, suppress, {
                    isDataOrConfig,
                    isConstLib,
                    content: ctx.content,
                    lines: ctx.lines,
                })
            ) {
                continue;
            }
            const issue = this.buildMagicNumberIssue(lit, ctx, classify, granular);
            if (issue) out.push(issue);
        }
    }

    private shouldSkipMagicNumber(
        lit: LiteralRecord,
        min: number,
        suppress: Set<NormalizedNode>,
        scope: {
            isDataOrConfig?: boolean;
            isConstLib?: boolean;
            content?: string;
            lines?: readonly string[];
        } = {},
    ): boolean {
        if (!lit.numeric || lit.isConstBound || lit.tolerated) return true;
        if (suppress.has(lit.node)) return true;
        if (
            scope.isConstLib &&
            !this.isInComplexLogicFunction(lit.parent, scope.content, scope.lines)
        ) {
            return true;
        }
        if (scope.isDataOrConfig && !lit.parent?.functionLike) {
            return true;
        }
        const num = Number(lit.value);
        if (!isFinite(num) || TRIVIAL_NUMBERS.has(lit.value)) return true;
        return Math.abs(num) < min;
    }

    private isInComplexLogicFunction(
        parent: NormalizedNode | undefined,
        content?: string,
        ctxLines?: readonly string[],
    ): boolean {
        if (!parent || !parent.functionLike) return false;
        if (!parent.start || !parent.end) return false;
        const startIdx = Math.max(0, parent.start.line - 1);
        const endIdx = parent.end.line;
        if (ctxLines) {
            const clampedEnd = Math.min(ctxLines.length, endIdx);
            if (clampedEnd - startIdx > 20) return true;
            return (
                countControlFlowBranches(ctxLines.slice(startIdx, clampedEnd).join('\n'), 2) >= 2
            );
        }
        if (!content) return false;
        const lines = content.split(/\r?\n/).slice(startIdx, endIdx);
        if (lines.length > 20) return true;
        return countControlFlowBranches(lines.join('\n'), 2) >= 2;
    }

    private buildMagicNumberIssue(
        lit: LiteralRecord,
        ctx: AnalyzerContext,
        classify: boolean,
        granular: boolean,
    ): Issue | null {
        const classification = classify ? classifyLiteral(lit.value, true) : null;
        if (classification && classification.isReasonable) return null;

        const resolvedIssue = resolveLiteralIssueData({
            literalValue: lit.value,
            numeric: true,
            classification,
            granular,
            suggestedNameFallback: suggestConstantName(lit.value, NUM_KIND),
        });

        const startLine = lit.node.start?.line ?? 1;
        const issue = createLineIssue(ANALYZER_CONSTANTS, ctx.filePath, {
            lineIdx: Math.max(0, startLine - 1),
            rule: resolvedIssue.rule,
            severity: SEVERITY_WARNING,
            message: resolvedIssue.message,
            detail: resolvedIssue.detail,
            suggestion: formatConstantDeclarationSuggestion({
                filePath: ctx.filePath,
                name: resolvedIssue.suggested,
                literalValue: lit.value,
                isNumeric: true,
            }),
        });
        issue.location = locN(lit.node, ctx.filePath);
        const magicNameIsUsable = !isContentlessName(resolvedIssue.suggested);
        issue.actionable = {
            action: 'extract_constant',
            code: CODE_CONST_MAGIC_NUMBER,
            targetScope: 'module_top_level',
            targetSymbol: resolvedIssue.suggested,
            insertAnchor: { position: 'after_imports' },
            // The suggested name is only written when it names something: replacing a literal with
            // `EXTRACTED_NUMBER` would be a mechanical rewrite that hides the original value.
            ...(magicNameIsUsable
                ? {
                      patch: {
                          range: {
                              startLine: lit.node.start?.line ?? 1,
                              startCol: lit.node.start?.column ?? 1,
                              endLine: lit.node.end?.line ?? 1,
                              endCol: lit.node.end?.column ?? 1,
                          },
                          replacementText: resolvedIssue.suggested,
                      },
                  }
                : {}),
            safeToAutomate: magicNameIsUsable,
        };
        return issue;
    }

    private detectHardcodedStrings(
        ctx: AnalyzerContext,
        suppress: Set<NormalizedNode>,
        out: Issue[],
    ): void {
        if (isConstantDefinitionFile(ctx.filePath, ctx.content)) return;

        const roleInference = inferFineGrainedFileRole(ctx.filePath, ctx.content?.slice(0, 500));
        if (isExemptFromConstantScan(roleInference.role, ctx.filePath)) return;
        if (isI18nFile(roleInference.role, ctx.filePath)) return;

        const isDataOrConfig = isDataOrConfigFile(roleInference.role, ctx.filePath, ctx.content);
        const isAlgorithm = isAlgorithmContext(roleInference.role, ctx.filePath);

        const minLen = ctx.options.hardcodedStringMinLength;
        const ignoreSet = new Set<string>(ctx.options.ignoreLiterals || []);
        const classify = Boolean(ctx.options.classifyLiterals);
        const granular = Boolean(ctx.options.granularRules);

        for (const lit of this.literals) {
            if (
                this.shouldSkipHardcodedString(lit, minLen, ignoreSet, {
                    suppress,
                    isTest: false,
                    isDataOrConfig,
                    isAlgorithm,
                })
            ) {
                continue;
            }

            const issue = this.buildHardcodedStringIssue(lit, ctx, classify, granular);
            if (issue) out.push(issue);
        }
    }

    private isDiagnosticOrLogMessage(lit: LiteralRecord): boolean {
        const text = lit.value;
        const inner = stripQuotes(text);
        const drifted = findUnregisteredRuleDrift(inner);
        if (drifted.length > 0) return false;
        if (isTerminalStatusBadge(inner)) return false;
        if (inner.startsWith('[') && inner.includes(']')) return true;
        if (REGEX.SYNTAX.DIAGNOSTIC_LOG_PREFIX.test(inner)) return true;
        const parentText = lit.parent?.text?.toLowerCase();
        return Boolean(
            parentText &&
            (REGEX.SYNTAX.DIAGNOSTIC_CALL_PARENT.test(parentText) ||
                REGEX.SYNTAX.DIAGNOSTIC_SINK_PARENT.test(parentText)),
        );
    }

    private isHardcodedContextAllowed(
        lower: string,
        isTest: boolean,
        isDataOrConfig: boolean,
        isAlgorithm = false,
    ): boolean {
        if (isTest && TEST_SUITE_BENIGN_TOKENS.has(lower)) return true;
        if (isDataOrConfig && SCHEMA_PROPERTY_TOKENS.has(lower)) return true;
        if (isAlgorithm && AST_PARSER_BENIGN_TOKENS.has(lower)) return true;
        if (WEB_AND_DOM_BENIGN_TOKENS.has(lower)) return true;
        return /^(?:#[a-zA-Z0-9_-]+|\.[a-zA-Z0-9_-]+)$/.test(lower);
    }

    private isToleratedLiteralNode(
        lit: LiteralRecord,
        suppress: Set<NormalizedNode>,
        isDataOrConfig: boolean,
    ): boolean {
        if (lit.numeric || lit.isConstBound || lit.tolerated || suppress.has(lit.node)) return true;
        if (isDataOrConfig && !lit.parent?.functionLike) return true;
        return this.isDiagnosticOrLogMessage(lit);
    }

    private shouldSkipHardcodedString(
        lit: LiteralRecord,
        minLen: number,
        ignoreSet: Set<string>,
        scope: {
            suppress: Set<NormalizedNode>;
            isTest?: boolean;
            isDataOrConfig?: boolean;
            isAlgorithm?: boolean;
        },
    ): boolean {
        if (this.isToleratedLiteralNode(lit, scope.suppress, Boolean(scope.isDataOrConfig)))
            return true;
        const text = lit.value;
        const inner = stripQuotes(text);
        if (inner.length < minLen || inner.trim().length === 0) return true;
        const lower = inner.toLowerCase();
        if (
            this.isHardcodedContextAllowed(
                lower,
                Boolean(scope.isTest),
                Boolean(scope.isDataOrConfig),
                Boolean(scope.isAlgorithm),
            )
        )
            return true;
        const classification = classifyLiteral(text, false);
        if (classification.isReasonable) return true;
        return ignoreSet.has(text) || ignoreSet.has(inner);
    }

    private buildLiteralReplacementPatch(
        node: NormalizedNode,
        suggestedName: string,
        isUsable: boolean,
    ): {
        patch?: {
            range: { startLine: number; startCol: number; endLine: number; endCol: number };
            replacementText: string;
        };
    } {
        if (!isUsable) return {};
        return {
            patch: {
                range: {
                    startLine: node.start?.line ?? 1,
                    startCol: node.start?.column ?? 1,
                    endLine: node.end?.line ?? 1,
                    endCol: node.end?.column ?? 1,
                },
                replacementText: suggestedName,
            },
        };
    }

    private buildHardcodedStringIssue(
        lit: LiteralRecord,
        ctx: AnalyzerContext,
        classify: boolean,
        granular: boolean,
    ): Issue | null {
        const text = lit.value;
        const inner = stripQuotes(text);
        const classification = classify ? classifyLiteral(text, false) : null;
        if (classification?.isReasonable) return null;

        const resolvedIssue = resolveLiteralIssueData({
            literalValue: text,
            numeric: false,
            classification,
            granular,
            suggestedNameFallback: suggestConstantName(inner, STR_KIND),
        });

        const driftedRules = findUnregisteredRuleDrift(inner);
        const isBadge = isTerminalStatusBadge(inner);
        const message = resolveHardcodedStringMessage(
            resolvedIssue.message,
            driftedRules,
            isBadge,
            inner,
        );

        const startLine = lit.node.start?.line ?? 1;
        const issue = createLineIssue(ANALYZER_CONSTANTS, ctx.filePath, {
            lineIdx: Math.max(0, startLine - 1),
            rule: resolvedIssue.rule,
            severity: SEVERITY_WARNING,
            message,
            detail: {
                ...resolvedIssue.detail,
                ...(driftedRules.length > 0 ? { driftedRules } : {}),
                ...(isBadge ? { terminalBadge: inner } : {}),
            },
            suggestion: formatConstantDeclarationSuggestion({
                filePath: ctx.filePath,
                name: resolvedIssue.suggested,
                literalValue: text,
                isNumeric: false,
            }),
        });
        issue.location = locN(lit.node, ctx.filePath);
        const stringNameIsUsable = !isContentlessName(resolvedIssue.suggested);
        issue.actionable = {
            action: 'extract_constant',
            code: CODE_CONST_HARDCODED_STRING,
            targetScope: 'module_top_level',
            targetSymbol: resolvedIssue.suggested,
            insertAnchor: { position: 'after_imports' },
            // Same rule as magic numbers: a patch may only exist when the target name means
            // something. `const EXTRACTED_STRING = '/'` would be worse than the inline literal.
            ...this.buildLiteralReplacementPatch(
                lit.node,
                resolvedIssue.suggested,
                stringNameIsUsable,
            ),
            safeToAutomate: stringNameIsUsable,
        };
        return issue;
    }

    private emitDuplicateIssues(
        ctx: AnalyzerContext,
        groups: Map<string, LiteralRecord[]>,
        threshold: number,
        suppress: Set<NormalizedNode>,
    ): void {
        for (const [, arr] of groups) {
            this.processDuplicateGroup(ctx, arr, threshold, suppress);
        }
    }

    private processDuplicateGroup(
        ctx: AnalyzerContext,
        arr: LiteralRecord[],
        threshold: number,
        suppress: Set<NormalizedNode>,
    ): void {
        if (arr.length < threshold) return;
        for (const item of arr) suppress.add(item.node);

        const first = arr[0];
        if (!first) return;
        const valText = first.value.trim();
        if (!first.numeric && valText.length === 0) return;

        const kind = first.numeric ? NUM_KIND : STR_KIND;
        const suggested = suggestConstantName(first.value, kind);
        this.issues.push(buildDuplicateIssue(ctx, arr, suggested));
    }

    private detectDuplicates(
        ctx: AnalyzerContext,
        suppress: Set<NormalizedNode>,
        _out: Issue[],
    ): void {
        const isConstLib = isConstantDefinitionFile(ctx.filePath, ctx.content);
        const roleInference = inferFineGrainedFileRole(ctx.filePath, ctx.content?.slice(0, 500));
        const isTest = isTestFile(roleInference.role, ctx.filePath);
        const isI18n = isI18nFile(roleInference.role, ctx.filePath);
        if (isTest || isI18n) return;

        const isDataOrConfig = isDataOrConfigFile(roleInference.role, ctx.filePath, ctx.content);
        const isAlgorithm = isAlgorithmContext(roleInference.role, ctx.filePath);
        const threshold = resolveDuplicateThreshold(
            ctx.options.duplicateLiteralThreshold ?? 4,
            isTest,
            isDataOrConfig,
            isConstLib,
        );

        const ignoreSet = new Set<string>(ctx.options.ignoreLiterals || []);
        const classify = Boolean(ctx.options.classifyLiterals);
        const groups = collectDuplicateGroups(this.literals, {
            magicNumberMin: ctx.options.magicNumberMin,
            ignoreSet,
            classify,
            domain: {
                isTest,
                isDataOrConfig,
                isAlgorithm,
                isConstantFile: isConstLib,
                isScriptOrGate: isScriptOrGateFile(ctx.filePath),
            },
        });

        this.emitDuplicateIssues(ctx, groups, threshold, suppress);
    }

    private detectNestedConstants(ctx: AnalyzerContext, _out: Issue[]): void {
        const lines = ctx.lines ?? ctx.content.split(/\r?\n/);
        const masked = ctx.maskedLines ?? maskedLinesOfPath(ctx.filePath, ctx.content);

        for (let i = 0; i < lines.length; i++) {
            const trimmed = (masked[i] ?? '').trim();
            if (!trimmed || trimmed.startsWith('*')) continue;
            this.checkConstantAlias(lines[i], trimmed, i + 1, ctx);
        }
    }

    private checkConstantAlias(
        line: string,
        trimmed: string,
        lineNum: number,
        ctx: AnalyzerContext,
    ): void {
        const aliasMatch = trimmed.match(REGEX.SYNTAX.CONSTANT_ALIAS);
        if (!aliasMatch) return;

        const [, aliasName, targetName] = aliasMatch;
        if (aliasName === targetName) return;

        const issue = createLineIssue(ANALYZER_CONSTANTS, ctx.filePath, {
            lineIdx: Math.max(0, lineNum - 1),
            rule: 'nested-constant',
            severity: SEVERITY_WARNING,
            message:
                `Redundant constant alias: '${aliasName}' directly references '${targetName}'. ` +
                `Avoid constant nesting and indirection; use '${targetName}' directly.`,
            detail: {
                pattern: 'alias',
                alias: aliasName,
                target: targetName,
            },
            suggestion: `Remove '${aliasName}' and reference '${targetName}' directly at call sites.`,
        });
        issue.location.end.column = line.length;
        issue.actionable = {
            action: 'replace_token',
            code: CODE_CONST_NESTED_CONSTANT,
            targetSymbol: targetName,
            safeToAutomate: false,
        };
        this.issues.push(issue);
    }
}
