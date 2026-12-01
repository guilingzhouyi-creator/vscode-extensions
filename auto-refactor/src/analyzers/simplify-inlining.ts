/**
 * Module: Static Analysis Engine — Orphan Micro-Function Inlining Auditor
 * File Path: src/analyzers/simplify-inlining.ts
 * Architecture Role: Detects private, single-use micro-functions that have high semantic
 *   vector similarity with their sole caller and yield positive inlining utility (SIM-INL-001).
 * Dependencies & Triggers: Consumes TypeScript AST, token-entropy, and semantic-vector operators;
 *   invoked by SimplifyAnalyzer during TypeScript function structure audits.
 * Responsibilities: Identify non-exported micro-functions (ELOC <= 6, span <= 8), count file-local
 *   fan-in, extract caller-callee 3-gram feature vectors, evaluate algebraic inlining utility,
 *   and emit actionable SIM-INL-001 issues.
 * Exit Semantics & Design Rationale: Deterministic and non-throwing; preserves performance
 *   by early-filtering on function size and fan-in before computing vector distances.
 */

import * as ts from 'typescript';
import type { AnalyzerContext, Issue } from '../core/types';
import { SEVERITY_INFO } from '../core/types';
import { createLineIssue } from '../core/rules/diagnostic-catalog';
import { extractRawCodeTokens } from '../core/intelligence/token-entropy';
import {
    extractTokenTrigrams,
    extractTokenTrigramsInto,
    calculateTrigramCosineSimilarity,
    calculateInliningUtility,
} from '../core/intelligence/semantic-vector';
import type { SimplifyOptions } from './simplify';
import { isTestFilePath, isFixtureOrMockPath } from '../core/path';

const RULE_SIM_INL_001 = 'SIM-INL-001';
const CODE_AR_SIM_007 = 'AR:SIM:007';
const ACTION_COLLOCATE: import('../core/types').AgentActionType = 'replace_token';

const EXEMPT_NAMES = new Set<string>([
    'constructor',
    '_ready',
    '_process',
    '_physics_process',
    '_input',
    'activate',
    'deactivate',
    'dispose',
    'render',
    'visit',
    'leave',
    'finalize',
    'analyze',
    'toString',
    'toJSON',
    'valueOf',
]);

const MAX_ORPHAN_ELOC = 6;
const MAX_ORPHAN_LINE_SPAN = 8;
const MIN_INLINING_UTILITY = 0.7;
const MIN_COS_SIMILARITY = 0.25;
const MAX_SHARED_VARS = 10;
const IDENTIFIER_TOKEN_RE = /^[a-zA-Z_$][a-zA-Z0-9_$]*$/;

interface MicroCandidate {
    node: ts.FunctionDeclaration | ts.MethodDeclaration;
    name: string;
    startLine: number;
    endLine: number;
}

interface CachedCallerFeatures {
    readonly tokens: readonly string[];
    vec: Map<string, number> | null;
}

const MULTIPLE_CALL_SITES = Symbol('multiple-call-sites');
const SCRATCH_CANDIDATE_NAMES = new Set<string>();
const SCRATCH_CALL_INDEX = new Map<string, ts.Node | typeof MULTIPLE_CALL_SITES>();
const SCRATCH_CALLEE_IDENTS = new Set<string>();
const SCRATCH_CALLER_FEATURES = new Map<ts.Node, CachedCallerFeatures>();
const SCRATCH_CALLER_TRIGRAMS = new Map<string, number>();
const SCRATCH_CALLEE_TRIGRAMS = new Map<string, number>();

function isExportedNode(node: ts.Node): boolean {
    const modifiers = ts.canHaveModifiers(node) ? ts.getModifiers(node) : undefined;
    if (!modifiers) return false;
    return modifiers.some(
        (modifier: ts.ModifierLike) => modifier.kind === ts.SyntaxKind.ExportKeyword,
    );
}

function findEnclosingFunction(node: ts.Node): ts.Node | null {
    let curr: ts.Node | undefined = node.parent;
    while (curr) {
        if (
            ts.isFunctionDeclaration(curr) ||
            ts.isMethodDeclaration(curr) ||
            ts.isArrowFunction(curr) ||
            ts.isFunctionExpression(curr) ||
            ts.isConstructorDeclaration(curr)
        ) {
            return curr;
        }
        curr = curr.parent;
    }
    return null;
}

function countEffectiveLines(text: string): number {
    let count = 0;
    let lineStart = 0;
    while (lineStart <= text.length) {
        const nlIdx = text.indexOf('\n', lineStart);
        const lineEnd = nlIdx === -1 ? text.length : nlIdx;
        const trimmed = text.slice(lineStart, lineEnd).trim();
        if (trimmed.length > 0 && !trimmed.startsWith('//') && !trimmed.startsWith('/*')) {
            count++;
        }
        if (nlIdx === -1) break;
        lineStart = nlIdx + 1;
    }
    return count;
}

function countSharedIdentifiers(
    calleeTokens: readonly string[],
    callerTokens: readonly string[],
    candName: string,
): number {
    SCRATCH_CALLEE_IDENTS.clear();
    try {
        for (let i = 0; i < calleeTokens.length; i++) {
            const token = calleeTokens[i];
            if (token !== candName && IDENTIFIER_TOKEN_RE.test(token)) {
                SCRATCH_CALLEE_IDENTS.add(token);
            }
        }
        if (SCRATCH_CALLEE_IDENTS.size === 0) {
            return 0;
        }
        let shared = 0;
        for (let i = 0; i < callerTokens.length; i++) {
            if (SCRATCH_CALLEE_IDENTS.has(callerTokens[i])) {
                shared++;
                if (shared >= MAX_SHARED_VARS) {
                    return MAX_SHARED_VARS;
                }
            }
        }
        return shared;
    } finally {
        SCRATCH_CALLEE_IDENTS.clear();
    }
}

function isEligibleTargetNode(
    node: ts.Node,
): (ts.FunctionDeclaration | ts.MethodDeclaration) | null {
    if (!ts.isFunctionDeclaration(node) && !ts.isMethodDeclaration(node)) {
        return null;
    }
    const name = node.name && ts.isIdentifier(node.name) ? node.name.text : null;
    if (!name || EXEMPT_NAMES.has(name) || isExportedNode(node)) {
        return null;
    }
    return node;
}

function isEligibleOrphanSpan(
    sourceFile: ts.SourceFile,
    node: ts.Node,
): { start: number; end: number } | null {
    const start = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
    const end = sourceFile.getLineAndCharacterOfPosition(node.getEnd()).line + 1;
    const span = end - start + 1;
    if (span > MAX_ORPHAN_LINE_SPAN || span < 2) {
        return null;
    }
    return { start, end };
}

function tryExtractMicroCandidate(node: ts.Node, sourceFile: ts.SourceFile): MicroCandidate | null {
    const fnNode = isEligibleTargetNode(node);
    if (!fnNode || !fnNode.name || !ts.isIdentifier(fnNode.name)) {
        return null;
    }
    const spanInfo = isEligibleOrphanSpan(sourceFile, fnNode);
    if (!spanInfo) {
        return null;
    }
    return {
        node: fnNode,
        name: fnNode.name.text,
        startLine: spanInfo.start,
        endLine: spanInfo.end,
    };
}

function collectMicroCandidates(sourceFile: ts.SourceFile): MicroCandidate[] {
    const candidates: MicroCandidate[] = [];
    const walk = (node: ts.Node): void => {
        const candidate = tryExtractMicroCandidate(node, sourceFile);
        if (candidate) {
            candidates.push(candidate);
        }
        ts.forEachChild(node, walk);
    };
    walk(sourceFile);
    return candidates;
}

function resolveNodeCallSite(node: ts.Identifier): ts.Node | null {
    const parentNode = node.parent;
    if (!parentNode) return null;
    if (ts.isCallExpression(parentNode) && parentNode.expression === node) {
        return parentNode;
    }
    return matchPropAccessCall(parentNode);
}

function indexSingleCandidateCallSite(
    sourceFile: ts.SourceFile,
    targetName: string,
): ts.Node | null {
    let matched: ts.Node | null = null;
    let multiple = false;
    const walk = (node: ts.Node): void => {
        if (multiple) return;
        if (ts.isIdentifier(node) && node.text === targetName) {
            const callSite = resolveNodeCallSite(node);
            if (callSite) {
                if (matched === null) {
                    matched = callSite;
                } else {
                    multiple = true;
                    return;
                }
            }
        }
        ts.forEachChild(node, walk);
    };
    walk(sourceFile);
    return multiple ? null : matched;
}

function indexCandidateCallSites(
    sourceFile: ts.SourceFile,
    candidates: readonly MicroCandidate[],
): void {
    SCRATCH_CANDIDATE_NAMES.clear();
    SCRATCH_CALL_INDEX.clear();
    for (let i = 0; i < candidates.length; i++) {
        SCRATCH_CANDIDATE_NAMES.add(candidates[i].name);
    }
    const walk = (node: ts.Node): void => {
        if (ts.isIdentifier(node) && SCRATCH_CANDIDATE_NAMES.has(node.text)) {
            const callSite = resolveNodeCallSite(node);
            if (callSite) {
                const name = node.text;
                const existing = SCRATCH_CALL_INDEX.get(name);
                if (existing === undefined) {
                    SCRATCH_CALL_INDEX.set(name, callSite);
                } else if (existing !== MULTIPLE_CALL_SITES) {
                    SCRATCH_CALL_INDEX.set(name, MULTIPLE_CALL_SITES);
                }
            }
        }
        ts.forEachChild(node, walk);
    };
    walk(sourceFile);
}

function matchPropAccessCall(parentNode: ts.Node): ts.Node | null {
    if (!ts.isPropertyAccessExpression(parentNode)) return null;
    const grandParent = parentNode.parent;
    return grandParent && ts.isCallExpression(grandParent) && grandParent.expression === parentNode
        ? grandParent
        : null;
}

function isTestOrFixturePath(filePath: string): boolean {
    return isTestFilePath(filePath) || isFixtureOrMockPath(filePath) || filePath.endsWith('.d.ts');
}

function getCallerEntry(
    callerNode: ts.Node,
    sourceFile: ts.SourceFile,
    callerCache: Map<ts.Node, CachedCallerFeatures> | null,
): CachedCallerFeatures {
    if (callerCache) {
        const cached = callerCache.get(callerNode);
        if (cached !== undefined) {
            return cached;
        }
    }
    const tokens = extractRawCodeTokens(callerNode.getText(sourceFile));
    const entry: CachedCallerFeatures = { tokens, vec: null };
    if (callerCache) {
        callerCache.set(callerNode, entry);
    }
    return entry;
}

function getCallerTrigramMap(entry: CachedCallerFeatures): Map<string, number> {
    if (entry.vec !== null) {
        return entry.vec;
    }
    const vec = extractTokenTrigrams(entry.tokens);
    entry.vec = vec;
    return vec;
}

function evaluateCandidateInlining(
    cand: MicroCandidate,
    sourceFile: ts.SourceFile,
    filePath: string,
    callSite: ts.Node | null,
    callerCache: Map<ts.Node, CachedCallerFeatures> | null,
): Issue | null {
    if (!callSite) return null;

    const callerNode = findEnclosingFunction(callSite);
    if (!callerNode || callerNode === cand.node) return null;

    const calleeText = cand.node.getText(sourceFile);
    const childEloc = countEffectiveLines(calleeText);
    if (childEloc > MAX_ORPHAN_ELOC || childEloc < 1) return null;

    const childParamCount = cand.node.parameters ? cand.node.parameters.length : 0;
    if (
        (1 - childEloc / 8) * ((MAX_SHARED_VARS + 1) / (childParamCount + 1)) <
        MIN_INLINING_UTILITY
    ) {
        return null;
    }

    const calleeTokens = extractRawCodeTokens(calleeText);
    if (calleeTokens.length < 3) return null;

    const callerEntry = getCallerEntry(callerNode, sourceFile, callerCache);
    const callerTokens = callerEntry.tokens;
    if (callerTokens.length < 5) return null;

    const vecA = callerCache
        ? getCallerTrigramMap(callerEntry)
        : extractTokenTrigramsInto(callerTokens, SCRATCH_CALLER_TRIGRAMS);
    const vecB = extractTokenTrigramsInto(calleeTokens, SCRATCH_CALLEE_TRIGRAMS);
    const cosSim = calculateTrigramCosineSimilarity(vecA, vecB);
    if (cosSim < MIN_COS_SIMILARITY) return null;

    const sharedVars = countSharedIdentifiers(calleeTokens, callerTokens, cand.name);
    const inliningUtility = calculateInliningUtility({
        cosSim,
        childEloc,
        sharedScopeVarsCount: sharedVars,
        childParamCount,
    });

    if (inliningUtility < MIN_INLINING_UTILITY) return null;

    const issue = createLineIssue('simplify', filePath, {
        lineIdx: Math.max(0, cand.startLine - 1),
        rule: RULE_SIM_INL_001,
        severity: SEVERITY_INFO,
        message: `Single-use orphan function "${cand.name}" has high vector similarity (${cosSim.toFixed(2)}) with caller; inlining utility (${inliningUtility.toFixed(2)}) exceeds threshold (${MIN_INLINING_UTILITY.toFixed(2)}).`,
        detail: {
            function: cand.name,
            fanIn: 1,
            childEloc,
            cosSim,
            inliningUtility,
        },
        suggestion:
            'Collocate or inline single-use micro-fragments into caller to improve spatial locality.',
    });
    issue.location = {
        file: filePath,
        start: { line: cand.startLine, column: 1 },
        end: { line: cand.endLine, column: 1 },
    };
    issue.actionable = {
        action: ACTION_COLLOCATE,
        code: CODE_AR_SIM_007,
        safeToAutomate: false,
        targetSymbol: cand.name,
        templateSnippet:
            '// Inline micro-fragment directly into caller to preserve spatial locality',
    };
    return issue;
}

/**
 * Audits a TypeScript source file for single-use orphan micro-functions (SIM-INL-001).
 *
 * @param sourceFile - Materialized TypeScript SourceFile.
 * @param ctx - Active analyzer context.
 * @param _opts - Simplify analyzer options.
 * @param issues - Output issues collection.
 */
export function auditOrphanInlining(
    sourceFile: ts.SourceFile,
    ctx: AnalyzerContext,
    _opts: SimplifyOptions,
    issues: Issue[],
): void {
    const filePath = ctx.filePath.replace(/\\/g, '/');
    if (isTestOrFixturePath(filePath)) {
        return;
    }

    const candidates = collectMicroCandidates(sourceFile);
    if (candidates.length === 0) return;

    if (candidates.length === 1) {
        const cand = candidates[0];
        try {
            const issue = evaluateCandidateInlining(
                cand,
                sourceFile,
                filePath,
                indexSingleCandidateCallSite(sourceFile, cand.name),
                null,
            );
            if (issue) {
                issues.push(issue);
            }
        } finally {
            SCRATCH_CALLER_TRIGRAMS.clear();
            SCRATCH_CALLEE_TRIGRAMS.clear();
        }
        return;
    }

    try {
        indexCandidateCallSites(sourceFile, candidates);
        SCRATCH_CALLER_FEATURES.clear();
        for (let cIdx = 0; cIdx < candidates.length; cIdx++) {
            const cand = candidates[cIdx];
            const indexedSite = SCRATCH_CALL_INDEX.get(cand.name);
            const callSite =
                indexedSite && indexedSite !== MULTIPLE_CALL_SITES ? indexedSite : null;
            const issue = evaluateCandidateInlining(
                cand,
                sourceFile,
                filePath,
                callSite,
                SCRATCH_CALLER_FEATURES,
            );
            if (issue) {
                issues.push(issue);
            }
        }
    } finally {
        SCRATCH_CANDIDATE_NAMES.clear();
        SCRATCH_CALL_INDEX.clear();
        SCRATCH_CALLER_FEATURES.clear();
        SCRATCH_CALLEE_TRIGRAMS.clear();
    }
}
