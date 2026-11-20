/**
 * Module: Static Analysis — Built-in Analyzer Suite (Naming Governance & Scope Hygiene)
 * File Path: src/analyzers/naming.ts
 * Architecture Role: Polyglot naming analyzer implementing the Analyzer contract;
 *   verifies file, directory, global constant, mutable top-level state, type, member,
 *   and variable naming conventions.
 * Dependencies & Triggers: Node `path`, TypeScript AST types, and `ANALYZER_NAMING`;
 *   triggered by engine analyze passes when naming is enabled or invoked standalone.
 * Responsibilities: Enforce NAM-FIL-001 (file conventions & anti-jargon), NAM-DIR-001
 *   (directory naming), NAM-GLB-001 (UPPER_SNAKE_CASE module constants), NAM-GLB-002
 *   (prohibit mutable module let/var), NAM-TYP-001 (PascalCase types & classes),
 *   NAM-MBR-001 (camelCase members & methods), NAM-VAG-001 (vague identifier blacklist),
 *   NAM-SGL-001 (scope-aware single letter guard), and NAM-COL-001 (collection semantics).
 * Exit Semantics & Design Rationale: Always returns Issue[] and never throws; options
 *   allow fine-grained toggling. AST-driven for TS and line-driven for other languages.
 */
import * as path from 'path';
import * as ts from 'typescript';
import type { Analyzer, AnalyzerContext, Issue, Severity } from '../core/types';
import { SEVERITY_WARNING } from '../core/types';
import { createLineIssue } from '../core/rules/diagnostic-catalog';
import { ANALYZER_NAMING } from '../core/scoring/dimension-literals';
import {
    NamingDecouplingAuditor,
    type SymbolDeclarationKind,
    type SymbolEntry,
} from '../core/architecture/naming-decoupling-auditor';
import { auditPythonSourceHelper } from './naming-python-helper';
import { auditPolyglotSource } from './naming-polyglot-helper';
import {
    auditFileAndDirectoryPaths,
    hasTransientJargon,
    APPROVED_ACTION_VERBS,
} from './naming-path-helper';
import {
    NamingMessages,
    ALLOWED_SHORT_NAMES,
    APPROVED_DOMAIN_ABBREVIATIONS,
    MAX_VARIABLE_NAME_LENGTH,
    MAX_FUNCTION_NAME_LENGTH,
    auditFunctionName,
    auditVariableName,
    auditMemberName,
    type NamingActionablePayload,
    type NamingDiagnosticRecord,
    type SymbolIndexLike,
} from './naming-candidate-helper';
import {
    DEFAULT_VAGUE_BLACKLIST,
    DEFAULT_SINGLE_LETTER_ALLOWED,
    checkTopLevelConstantHelper,
    checkCallExpressionJargonHelper,
    checkSymbolJargonHelper,
    checkIdentifierVaguenessHelper,
    checkSingleLetterHelper,
    checkCollectionNamingHelper,
    auditDecouplingClustersHelper,
    isSimpleArrowFunction,
    type AstNamingContext,
} from './naming-ast-helper';

export {
    NamingMessages,
    ALLOWED_SHORT_NAMES,
    APPROVED_DOMAIN_ABBREVIATIONS,
    MAX_VARIABLE_NAME_LENGTH,
    MAX_FUNCTION_NAME_LENGTH,
    APPROVED_ACTION_VERBS,
};

/**
 * Tunable options for NamingAnalyzer.
 */
export interface NamingOptions {
    checkFiles?: boolean;
    checkDirectories?: boolean;
    checkGlobals?: boolean;
    checkTypes?: boolean;
    checkMembers?: boolean;
    checkVagueNames?: boolean;
    checkSingleLetters?: boolean;
    checkCollections?: boolean;
    checkJargon?: boolean;
    checkDecoupling?: boolean;
    checkLengths?: boolean;
    checkAbbreviations?: boolean;
    minFileLength?: number;
    maxFileLength?: number;
    minFileWords?: number;
    maxFileWords?: number;
    minFunctionLength?: number;
    maxFunctionLength?: number;
    minFunctionWords?: number;
    maxFunctionWords?: number;
    enforceVerbNounContract?: boolean;
    enforceMorphemeCheck?: boolean;
    allowedShortFiles?: string[];
    allowedShortNames?: string[];
    allowedAbbreviations?: string[];
    vagueBlacklist?: string[];
    singleLetterAllowed?: string[];
}

/**
 * Structured diagnostic payload for formatting naming issues.
 */
export interface NamingFindingInput {
    readonly line: number;
    readonly column?: number;
    readonly rule: string;
    readonly message: string;
    readonly severity?: Severity;
    readonly detail?: Record<string, unknown>;
    readonly suggestion?: string;
    readonly actionable?: NamingActionablePayload;
}

/** Scope context for variable audits. */
export interface VariableScope {
    readonly isTopLevel: boolean;
    readonly inLoop: boolean;
    readonly isConst?: boolean;
}

/** Target description for variable naming checks. */
export interface VariableTarget {
    readonly name: string;
    readonly decl: ts.Node;
    readonly pos: ts.LineAndCharacter;
    readonly isTopLevel?: boolean;
}

const JS_TS_EXTS = new Set(['.ts', '.tsx', '.js', '.jsx', '.mjs', '.cjs']);

const CATALOG_PATH_RE = /(?:literals|constants|dictionar(?:y|ies)|tokens|rule-?table)/i;
const BACKSLASH_RE = /\\/g;
const PASCAL_CASE_RE = /^[A-Z][a-zA-Z0-9]*$/;
const MEMBER_CAMEL_RE = /^[_]?[a-z][a-zA-Z0-9]*$/;
const MEMBER_UPPER_RE = /^[A-Z0-9_]+$/;

const KIND_CONSTANT: SymbolDeclarationKind = 'constant';
const KIND_VARIABLE: SymbolDeclarationKind = 'variable';
const KIND_TYPE: SymbolDeclarationKind = 'type';
const KIND_METHOD: SymbolDeclarationKind = 'method';
const KIND_FUNCTION: SymbolDeclarationKind = 'function';

const CLUSTER_ELIGIBLE_KINDS: ReadonlySet<SymbolDeclarationKind> = new Set<SymbolDeclarationKind>([
    'type',
    'class',
    'interface',
    'function',
    'constant',
]);

const MAX_STATEMENT_PREVIEW_LENGTH = 40;
const MIN_DECOUPLING_SYMBOLS_COUNT = 4;
const MIN_DECOUPLING_VARIABLE_LEN = 32;
const MIN_DECOUPLING_CONSTANT_LEN = 42;
const MIN_DECOUPLING_CONSTANT_SEGS = 6;
const MIN_DECOUPLING_TYPE_LEN = 35;
const MIN_DECOUPLING_TYPE_SEGS = 5;
const MIN_DECOUPLING_FUNC_LEN = 50;
const MIN_DECOUPLING_FUNC_SEGS = 8;

function normalizeSlashes(filePath: string): string {
    return filePath.indexOf('\\') >= 0 ? filePath.replace(BACKSLASH_RE, '/') : filePath;
}

/**
 * Lazily resolves and caches the 0-based line and column position of a TypeScript AST node.
 */
class LazyNodePos implements ts.LineAndCharacter {
    private cached: ts.LineAndCharacter | undefined;

    constructor(
        private readonly node: ts.Node,
        private readonly sourceFile: ts.SourceFile,
    ) {}

    private resolve(): ts.LineAndCharacter {
        if (this.cached === undefined) {
            this.cached = this.sourceFile.getLineAndCharacterOfPosition(
                this.node.getStart(this.sourceFile),
            );
        }
        return this.cached;
    }

    get line(): number {
        return this.resolve().line;
    }

    get character(): number {
        return this.resolve().character;
    }
}

interface AstNamingRunContext extends AstNamingContext {
    readonly symbolIndex?: SymbolIndexLike;
    readonly emitIssue: (diagnostic: NamingDiagnosticRecord) => void;
    readonly checkDecoupling: boolean;
}

function isAsciiLowerOrDigit(ch: number): boolean {
    return (ch >= 97 && ch <= 122) || (ch >= 48 && ch <= 57);
}

function isSegmentBoundaryAt(name: string, index: number, len: number): boolean {
    const ch = name.charCodeAt(index);
    if (ch === 95 || ch === 45) return true;
    if (ch >= 65 && ch <= 90) {
        const prev = name.charCodeAt(index - 1);
        const next = index + 1 < len ? name.charCodeAt(index + 1) : 0;
        return isAsciiLowerOrDigit(prev) || (next >= 97 && next <= 122);
    }
    return !isAsciiLowerOrDigit(ch);
}

function upperBoundIdentifierSegments(name: string): number {
    const len = name.length;
    if (len === 0) return 0;
    let count = 1;
    for (let i = 1; i < len; i++) {
        if (isSegmentBoundaryAt(name, i, len)) count++;
    }
    return count;
}

const DECOUPLING_BOUNDS_BY_KIND: Readonly<
    Record<string, { readonly minLen: number; readonly minSegs: number }>
> = {
    [KIND_CONSTANT]: {
        minLen: MIN_DECOUPLING_CONSTANT_LEN,
        minSegs: MIN_DECOUPLING_CONSTANT_SEGS,
    },
    [KIND_TYPE]: { minLen: MIN_DECOUPLING_TYPE_LEN, minSegs: MIN_DECOUPLING_TYPE_SEGS },
    class: { minLen: MIN_DECOUPLING_TYPE_LEN, minSegs: MIN_DECOUPLING_TYPE_SEGS },
    interface: { minLen: MIN_DECOUPLING_TYPE_LEN, minSegs: MIN_DECOUPLING_TYPE_SEGS },
    [KIND_FUNCTION]: { minLen: MIN_DECOUPLING_FUNC_LEN, minSegs: MIN_DECOUPLING_FUNC_SEGS },
    [KIND_METHOD]: { minLen: MIN_DECOUPLING_FUNC_LEN, minSegs: MIN_DECOUPLING_FUNC_SEGS },
};

const AST_NAMING_OPTION_KEYS: ReadonlyArray<keyof NamingOptions> = [
    'checkGlobals',
    'checkTypes',
    'checkMembers',
    'checkVagueNames',
    'checkSingleLetters',
    'checkCollections',
    'checkJargon',
    'checkDecoupling',
    'checkLengths',
    'checkAbbreviations',
    'enforceVerbNounContract',
    'enforceMorphemeCheck',
];

function mayExceedDecouplingBounds(name: string, kind: SymbolDeclarationKind): boolean {
    const len = name.length;
    if (len === 0) return false;
    if (kind === KIND_VARIABLE) return len >= MIN_DECOUPLING_VARIABLE_LEN;
    const bounds = DECOUPLING_BOUNDS_BY_KIND[kind];
    if (!bounds) return len >= MIN_DECOUPLING_VARIABLE_LEN;
    if (len >= bounds.minLen) return true;
    return len >= bounds.minSegs && upperBoundIdentifierSegments(name) >= bounds.minSegs;
}

function hasAllAstChecksDisabled(opts: NamingOptions): boolean {
    for (let i = 0; i < AST_NAMING_OPTION_KEYS.length; i++) {
        if (opts[AST_NAMING_OPTION_KEYS[i]] !== false) {
            return false;
        }
    }
    return true;
}

/**
 * Determines whether a file path represents a dedicated constants, literals, or dictionary table
 * where centralized definition clustering is expected and architectural decoupling proposals
 * would cause harmful mechanical fragmentation.
 */
function isCatalogOrLiteralsPath(filePath: string): boolean {
    return Boolean(filePath && CATALOG_PATH_RE.test(normalizeSlashes(filePath)));
}

/**
 * Polyglot Naming and Variable Scope Analyzer.
 */
export class NamingAnalyzer implements Analyzer {
    readonly name = ANALYZER_NAMING;
    private readonly decouplingAuditor = new NamingDecouplingAuditor();

    public resetState(): void {
        // Stateless polyglot naming analyzer - safe for pool reuse
    }

    analyze(sourceFile: ts.SourceFile | undefined, ctx: AnalyzerContext): Issue[] {
        const issues: Issue[] = [];
        const opts = (ctx.options || {}) as NamingOptions;
        const filePath = normalizeSlashes(ctx.filePath);

        if (opts.checkFiles !== false || opts.checkDirectories !== false) {
            auditFileAndDirectoryPaths({
                filePath,
                opts,
                ctx,
                mkIssue: (finding) => this.formatIssue(ctx, finding),
                issues,
            });
        }

        const ext = path.extname(filePath).toLowerCase();
        this.dispatchLanguageAudit(ext, sourceFile, ctx, issues);

        issues.sort(
            (issueA, issueB) =>
                issueA.location.start.line - issueB.location.start.line ||
                issueA.location.start.column - issueB.location.start.column ||
                issueA.rule.localeCompare(issueB.rule),
        );

        return issues;
    }

    private resolveSourceFile(ctx: AnalyzerContext): ts.SourceFile | undefined {
        const cachedCtx = ctx as { _cachedSourceFile?: ts.SourceFile };
        if (cachedCtx._cachedSourceFile) {
            return cachedCtx._cachedSourceFile;
        }
        if (!ctx.content) return undefined;
        const fromCtx = ctx.sourceFile;
        if (fromCtx) {
            cachedCtx._cachedSourceFile = fromCtx;
            return fromCtx;
        }
        const sf = ts.createSourceFile(ctx.filePath, ctx.content, ts.ScriptTarget.Latest, true);
        cachedCtx._cachedSourceFile = sf;
        return sf;
    }

    /**
     * Dispatches naming analysis to language-specific auditors based on file extension.
     */
    private dispatchLanguageAudit(
        ext: string,
        sourceFile: ts.SourceFile | undefined,
        ctx: AnalyzerContext,
        issues: Issue[],
    ): void {
        const opts = (ctx.options || {}) as NamingOptions;
        if (JS_TS_EXTS.has(ext)) {
            if (hasAllAstChecksDisabled(opts)) return;
            const resolvedSourceFile = sourceFile ?? this.resolveSourceFile(ctx);
            if (resolvedSourceFile) {
                this.auditTypeScriptAst(resolvedSourceFile, opts, ctx, issues);
            }
            return;
        }

        if (ext === '.py') {
            this.auditPythonSource(ctx.content || '', ctx, issues);
            return;
        }

        if (ext === '.go' || ext === '.rs' || ext === '.gd') {
            auditPolyglotSource(ctx.content || '', ext, {
                opts,
                ctx,
                mkIssue: (finding) => this.formatIssue(ctx, finding),
                issues,
            });
        }
    }

    /**
     * Finalizes analysis pass across source file.
     */
    finalize(ctx: AnalyzerContext): Issue[] {
        return this.analyze(undefined, ctx);
    }

    /**
     * Constructs a standardized naming Issue object.
     */
    private formatIssue(ctx: AnalyzerContext, finding: NamingFindingInput): Issue {
        const line = Math.max(1, finding.line);
        const column = Math.max(1, finding.column ?? 1);
        const issue = createLineIssue(ANALYZER_NAMING, ctx.filePath, {
            lineIdx: line - 1,
            rule: finding.rule,
            severity: finding.severity ?? SEVERITY_WARNING,
            message: finding.message,
            detail: finding.detail ?? {},
            suggestion: finding.suggestion,
        });
        issue.location.start.column = column;
        issue.location.end.column = column;
        if (finding.actionable) {
            issue.actionable = finding.actionable;
        }
        return issue;
    }

    /**
     * Emits a diagnostic finding into the AST naming context issue list.
     */
    private emitDiagnostic(aCtx: AstNamingContext, diagnostic: NamingDiagnosticRecord): void {
        aCtx.issues.push(this.formatIssue(aCtx.ctx, diagnostic));
    }

    /**
     * Resolves symbol index from analysis context or runtime options without unsafe casting.
     */
    private extractSymbolIndex(ctx: AnalyzerContext): SymbolIndexLike | undefined {
        const direct = (ctx as { symbolIndex?: SymbolIndexLike }).symbolIndex;
        const fromOpts = (ctx.options as { symbolIndex?: SymbolIndexLike } | undefined)
            ?.symbolIndex;
        return direct ?? fromOpts;
    }

    /**
     * Audits function name lengths, abbreviations, and verb-noun contract.
     */
    private checkFunctionName(
        name: string,
        node: ts.Node,
        pos: ts.LineAndCharacter,
        aCtx: AstNamingRunContext,
    ): void {
        auditFunctionName(
            { name, node, pos },
            {
                ctx: aCtx.ctx,
                opts: aCtx.opts,
                symbolIndex: aCtx.symbolIndex,
                emitIssue: aCtx.emitIssue,
            },
        );
    }

    /**
     * Audits variable naming lengths, abbreviations, and scope contracts.
     */
    private checkVariableName(target: VariableTarget, aCtx: AstNamingRunContext): void {
        auditVariableName(
            {
                name: target.name,
                node: target.decl,
                pos: target.pos,
                isTopLevel: target.isTopLevel ?? false,
            },
            {
                ctx: aCtx.ctx,
                opts: aCtx.opts,
                symbolIndex: aCtx.symbolIndex,
                emitIssue: aCtx.emitIssue,
            },
        );
    }

    /**
     * Records discovered symbol and evaluates architectural decoupling boundaries.
     *
     * `topLevel` is threaded into the symbol registry because prefix clustering only
     * proposes relocating module-scope declarations; a nested binding cannot be addressed
     * from a sibling module, so proposing a domain directory for it is not actionable.
     */
    private checkDecouplingSymbol(
        name: string,
        kind: SymbolDeclarationKind,
        pos: { line: number; character: number },
        aCtx: AstNamingRunContext,
        topLevel = false,
    ): void {
        if (aCtx.symbols && (!aCtx.sourceFile || (topLevel && CLUSTER_ELIGIBLE_KINDS.has(kind)))) {
            aCtx.symbols.push({
                name,
                kind,
                get line(): number {
                    return pos.line + 1;
                },
                get column(): number {
                    return pos.character + 1;
                },
                topLevel,
            });
        }
        if (!aCtx.checkDecoupling || !mayExceedDecouplingBounds(name, kind)) {
            return;
        }
        const finding = this.decouplingAuditor.auditIdentifier(
            name,
            kind,
            pos.line + 1,
            pos.character + 1,
        );
        if (finding) {
            aCtx.issues.push(
                this.formatIssue(aCtx.ctx, {
                    line: finding.line,
                    column: finding.column,
                    rule: 'NAM-DEC-001',
                    message: finding.message,
                    severity: SEVERITY_WARNING,
                    detail: {
                        symbol: finding.symbol,
                        kind: finding.kind,
                        length: finding.length,
                        segments: finding.segments,
                        suggestedDomainDirectory: finding.suggestedDomainDirectory,
                        suggestedSymbol: finding.suggestedSymbol,
                        actionableProposal: finding.actionableProposal,
                    },
                    suggestion: finding.actionableProposal.rationale,
                }),
            );
        }
    }

    /** Audits individual binding element in destructuring patterns. */
    private auditBindingElement(
        elem: ts.BindingElement,
        inLoop: boolean,
        aCtx: AstNamingRunContext,
    ): void {
        if (!ts.isIdentifier(elem.name)) return;
        const elemName = elem.name.text;
        const isPropertyMatch =
            !elem.propertyName ||
            (ts.isIdentifier(elem.propertyName) && elem.propertyName.text === elemName);
        if (isPropertyMatch && (aCtx.opts.checkSingleLetters === false || elemName.length !== 1)) {
            return;
        }
        const elemPos = new LazyNodePos(elem.name, aCtx.sourceFile);
        if (!isPropertyMatch) {
            this.checkVariableName({ name: elemName, decl: elem, pos: elemPos }, aCtx);
            checkIdentifierVaguenessHelper(elemName, elemPos, aCtx);
        }
        checkSingleLetterHelper(elemName, elemPos, inLoop, aCtx);
    }

    /** Audits destructuring patterns for vague identifiers and single letters. */
    private checkBindingPattern(
        pattern: ts.BindingPattern,
        inLoop: boolean,
        aCtx: AstNamingRunContext,
    ): void {
        for (const elem of pattern.elements) {
            if (ts.isBindingElement(elem)) {
                this.auditBindingElement(elem, inLoop, aCtx);
            }
        }
    }

    private checkVariableDeclaration(
        decl: ts.VariableDeclaration,
        scope: VariableScope,
        aCtx: AstNamingRunContext,
    ): void {
        if (ts.isIdentifier(decl.name)) {
            const name = decl.name.text;
            const pos = new LazyNodePos(decl.name, aCtx.sourceFile);

            if (scope.isTopLevel && scope.isConst && aCtx.opts.checkGlobals !== false) {
                checkTopLevelConstantHelper(decl, name, pos, aCtx);
            }

            this.checkVariableName({ name, decl, pos, isTopLevel: scope.isTopLevel }, aCtx);
            checkIdentifierVaguenessHelper(name, pos, aCtx);
            checkSingleLetterHelper(name, pos, scope.inLoop, aCtx);
            checkCollectionNamingHelper(name, decl.initializer, pos, aCtx);
            if (aCtx.opts.checkJargon !== false) {
                checkSymbolJargonHelper(name, pos, aCtx);
            }
            this.checkDecouplingSymbol(
                name,
                scope.isConst ? KIND_CONSTANT : KIND_VARIABLE,
                pos,
                aCtx,
                scope.isTopLevel,
            );
            return;
        }

        if (ts.isObjectBindingPattern(decl.name) || ts.isArrayBindingPattern(decl.name)) {
            this.checkBindingPattern(decl.name, scope.inLoop, aCtx);
        }
    }

    private checkVariableStatement(
        node: ts.VariableStatement,
        inLoopDepth: number,
        aCtx: AstNamingRunContext,
    ): void {
        const isConst = Boolean(node.declarationList.flags & ts.NodeFlags.Const);
        const isTopLevel = node.parent === aCtx.sourceFile;
        if (isTopLevel && !isConst && aCtx.opts.checkGlobals !== false) {
            const pos = aCtx.sourceFile.getLineAndCharacterOfPosition(
                node.getStart(aCtx.sourceFile),
            );
            aCtx.issues.push(
                this.formatIssue(aCtx.ctx, {
                    line: pos.line + 1,
                    column: pos.character + 1,
                    rule: 'NAM-GLB-002',
                    message:
                        'Module-level mutable variable declaration (`let`/`var`) introduces implicit global state.',
                    severity: SEVERITY_WARNING,
                    detail: {
                        statement: node
                            .getText(aCtx.sourceFile)
                            .slice(0, MAX_STATEMENT_PREVIEW_LENGTH),
                    },
                    suggestion:
                        'Refactor top-level mutable state into function-scoped variables, class instances, or explicit state holders.',
                }),
            );
        }

        const scope: VariableScope = {
            isTopLevel,
            isConst,
            inLoop: inLoopDepth > 0,
        };

        for (const decl of node.declarationList.declarations) {
            this.checkVariableDeclaration(decl, scope, aCtx);
        }
    }

    private checkTypeDeclaration(node: ts.Node, aCtx: AstNamingRunContext): void {
        if (aCtx.opts.checkTypes === false) return;
        const namedNode = node as
            | ts.ClassDeclaration
            | ts.InterfaceDeclaration
            | ts.TypeAliasDeclaration
            | ts.EnumDeclaration;
        if (!namedNode.name || !ts.isIdentifier(namedNode.name)) return;

        const typeName = namedNode.name.text;
        const pos = new LazyNodePos(namedNode.name, aCtx.sourceFile);
        if (!PASCAL_CASE_RE.test(typeName)) {
            aCtx.issues.push(
                this.formatIssue(aCtx.ctx, {
                    line: pos.line + 1,
                    column: pos.character + 1,
                    rule: 'NAM-TYP-001',
                    message: `Type or class definition '${typeName}' should follow PascalCase naming convention.`,
                    severity: SEVERITY_WARNING,
                    detail: { name: typeName },
                    suggestion: `Rename '${typeName}' to PascalCase (e.g. '${typeName[0].toUpperCase()}${typeName.slice(1)}').`,
                }),
            );
        }
        if (aCtx.opts.checkJargon !== false) {
            checkSymbolJargonHelper(typeName, pos, aCtx);
        }
        let declarationKind: SymbolDeclarationKind = KIND_TYPE;
        if (ts.isClassDeclaration(node)) {
            declarationKind = 'class';
        } else if (ts.isInterfaceDeclaration(node)) {
            declarationKind = 'interface';
        }
        this.checkDecouplingSymbol(
            typeName,
            declarationKind,
            pos,
            aCtx,
            node.parent === aCtx.sourceFile,
        );
    }

    private auditMemberCamelCase(
        name: string,
        pos: ts.LineAndCharacter,
        aCtx: AstNamingRunContext,
    ): void {
        if (MEMBER_CAMEL_RE.test(name) || MEMBER_UPPER_RE.test(name)) {
            return;
        }
        aCtx.issues.push(
            this.formatIssue(aCtx.ctx, {
                line: pos.line + 1,
                column: pos.character + 1,
                rule: 'NAM-MBR-001',
                message: `Member or method '${name}' should follow camelCase naming convention.`,
                severity: SEVERITY_WARNING,
                detail: { name },
                suggestion: `Rename member '${name}' to camelCase.`,
            }),
        );
    }

    private checkMemberDeclaration(node: ts.Node, aCtx: AstNamingRunContext): void {
        if (aCtx.opts.checkMembers === false) return;
        const member = node as ts.MethodDeclaration | ts.PropertyDeclaration;
        if (!member.name || !ts.isIdentifier(member.name)) return;

        const memberName = member.name.text;
        const pos = new LazyNodePos(member.name, aCtx.sourceFile);
        this.auditMemberCamelCase(memberName, pos, aCtx);

        if (ts.isMethodDeclaration(member)) {
            this.checkFunctionName(memberName, member, pos, aCtx);
            this.checkFunctionParameters(member, aCtx);
        } else {
            auditMemberName(
                { name: memberName, node: member, pos },
                {
                    ctx: aCtx.ctx,
                    opts: aCtx.opts,
                    symbolIndex: aCtx.symbolIndex,
                    emitIssue: aCtx.emitIssue,
                },
            );
        }

        if (aCtx.opts.checkJargon !== false) {
            checkSymbolJargonHelper(memberName, pos, aCtx);
        }

        // Only methods are registered for decoupling: a class method set shares an inherited
        // verb prefix by construction, so clustering it would propose splitting a cohesive
        // class into sibling modules.
        if (ts.isMethodDeclaration(member)) {
            this.checkDecouplingSymbol(memberName, KIND_METHOD, pos, aCtx);
        }
    }

    private isCandidateVagueParam(paramName: string, aCtx: AstNamingRunContext): boolean {
        if (aCtx.opts.checkVagueNames === false) return false;
        const vagueSet = aCtx.vagueSet ?? DEFAULT_VAGUE_BLACKLIST;
        if (
            vagueSet === DEFAULT_VAGUE_BLACKLIST &&
            (paramName.length < 3 || paramName.length > 6)
        ) {
            return false;
        }
        return vagueSet.has(paramName.toLowerCase());
    }

    private checkParameterVagueAndSingle(
        paramName: string,
        pos: LazyNodePos,
        isArrow: boolean,
        getExemptVague: () => boolean,
        aCtx: AstNamingRunContext,
    ): void {
        const mightBeVague = this.isCandidateVagueParam(paramName, aCtx);
        const mightBeSingle = aCtx.opts.checkSingleLetters !== false && paramName.length === 1;
        if ((!mightBeVague && !mightBeSingle) || getExemptVague()) {
            return;
        }
        if (mightBeVague) {
            checkIdentifierVaguenessHelper(paramName, pos, aCtx);
        }
        if (mightBeSingle) {
            checkSingleLetterHelper(paramName, pos, isArrow, aCtx);
        }
    }

    /** Audits an individual parameter of a function or method. */
    private auditFunctionParameter(
        paramDecl: ts.ParameterDeclaration,
        isArrow: boolean,
        getExemptVague: () => boolean,
        aCtx: AstNamingRunContext,
    ): void {
        if (!ts.isIdentifier(paramDecl.name)) return;
        const paramName = paramDecl.name.text;
        const pos = new LazyNodePos(paramDecl.name, aCtx.sourceFile);
        this.checkVariableName({ name: paramName, decl: paramDecl, pos }, aCtx);
        this.checkParameterVagueAndSingle(paramName, pos, isArrow, getExemptVague, aCtx);
        if (aCtx.opts.checkJargon !== false) {
            checkSymbolJargonHelper(paramName, pos, aCtx);
        }
    }

    private checkFunctionParameters(node: ts.Node, aCtx: AstNamingRunContext): void {
        const funcNode = node as
            | ts.FunctionDeclaration
            | ts.ArrowFunction
            | ts.FunctionExpression
            | ts.MethodDeclaration;
        if (ts.isFunctionDeclaration(node) && node.name) {
            const pos = new LazyNodePos(node.name, aCtx.sourceFile);
            this.checkFunctionName(node.name.text, node, pos, aCtx);
            if (aCtx.opts.checkJargon !== false) {
                checkSymbolJargonHelper(node.name.text, pos, aCtx);
            }
            this.checkDecouplingSymbol(
                node.name.text,
                KIND_FUNCTION,
                pos,
                aCtx,
                node.parent === aCtx.sourceFile,
            );
        }
        const params = funcNode.parameters;
        if (params.length === 0) return;

        const isArrow =
            node.kind === ts.SyntaxKind.ArrowFunction ||
            node.kind === ts.SyntaxKind.FunctionExpression;
        let cachedExemptVague: boolean | undefined;
        const getExemptVague = (): boolean => {
            if (cachedExemptVague === undefined) {
                cachedExemptVague =
                    node.kind === ts.SyntaxKind.ArrowFunction &&
                    isSimpleArrowFunction(node, aCtx.sourceFile);
            }
            return cachedExemptVague;
        };
        for (let i = 0; i < params.length; i++) {
            this.auditFunctionParameter(params[i], isArrow, getExemptVague, aCtx);
        }
    }

    /**
     * Audit TypeScript AST for global constants, types, members, vague words,
     * and single-letter bindings.
     */
    private auditTypeScriptAst(
        sourceFile: ts.SourceFile,
        opts: NamingOptions,
        ctx: AnalyzerContext,
        issues: Issue[],
    ): void {
        const vagueSet = opts.vagueBlacklist
            ? new Set(opts.vagueBlacklist)
            : DEFAULT_VAGUE_BLACKLIST;
        const singleAllowed = opts.singleLetterAllowed
            ? new Set(opts.singleLetterAllowed)
            : DEFAULT_SINGLE_LETTER_ALLOWED;

        const discoveredSymbols: SymbolEntry[] = [];
        const checkDecoupling =
            opts.checkDecoupling !== false && !isCatalogOrLiteralsPath(ctx.filePath);
        const aCtx: AstNamingRunContext = {
            ctx,
            opts,
            issues,
            sourceFile,
            vagueSet,
            singleAllowed,
            symbols: checkDecoupling ? discoveredSymbols : undefined,
            symbolIndex: this.extractSymbolIndex(ctx),
            emitIssue: (diagnostic: NamingDiagnosticRecord) =>
                this.emitDiagnostic(aCtx, diagnostic),
            checkDecoupling,
        };

        let inLoopDepth = 0;
        const visit = (node: ts.Node): void => {
            const kind = node.kind;
            const isLoop =
                kind === ts.SyntaxKind.ForStatement ||
                kind === ts.SyntaxKind.ForInStatement ||
                kind === ts.SyntaxKind.ForOfStatement ||
                kind === ts.SyntaxKind.WhileStatement;
            if (isLoop) inLoopDepth++;

            this.dispatchAstNode(node, inLoopDepth, aCtx);

            ts.forEachChild(node, visit);

            if (isLoop) inLoopDepth--;
        };

        ts.forEachChild(sourceFile, visit);

        if (checkDecoupling && discoveredSymbols.length >= MIN_DECOUPLING_SYMBOLS_COUNT) {
            this.auditDecouplingClusters(aCtx);
        }
    }

    private auditDecouplingClusters(aCtx: AstNamingRunContext): void {
        if (!aCtx.symbols || !aCtx.checkDecoupling) return;
        auditDecouplingClustersHelper(aCtx.symbols, this.decouplingAuditor, aCtx);
    }

    private static readonly TYPE_DECL_KINDS = new Set<ts.SyntaxKind>([
        ts.SyntaxKind.ClassDeclaration,
        ts.SyntaxKind.InterfaceDeclaration,
        ts.SyntaxKind.TypeAliasDeclaration,
        ts.SyntaxKind.EnumDeclaration,
    ]);

    private static readonly MEMBER_DECL_KINDS = new Set<ts.SyntaxKind>([
        ts.SyntaxKind.MethodDeclaration,
        ts.SyntaxKind.PropertyDeclaration,
    ]);

    private static readonly FUNC_DECL_KINDS = new Set<ts.SyntaxKind>([
        ts.SyntaxKind.FunctionDeclaration,
        ts.SyntaxKind.ArrowFunction,
        ts.SyntaxKind.FunctionExpression,
    ]);

    private dispatchDeclarationAstNode(node: ts.Node, aCtx: AstNamingRunContext): void {
        const kind = node.kind;
        if (NamingAnalyzer.TYPE_DECL_KINDS.has(kind)) {
            this.checkTypeDeclaration(node, aCtx);
            return;
        }
        // Object-literal property assignments are deliberately excluded: literal keys belong
        // to external data contracts rather than camelCase class member governance.
        if (NamingAnalyzer.MEMBER_DECL_KINDS.has(kind)) {
            this.checkMemberDeclaration(node, aCtx);
            return;
        }
        if (NamingAnalyzer.FUNC_DECL_KINDS.has(kind)) {
            this.checkFunctionParameters(node, aCtx);
        }
    }

    private dispatchAstNode(node: ts.Node, inLoopDepth: number, aCtx: AstNamingRunContext): void {
        const kind = node.kind;
        if (kind === ts.SyntaxKind.VariableStatement) {
            this.checkVariableStatement(node as ts.VariableStatement, inLoopDepth, aCtx);
            return;
        }
        if (kind === ts.SyntaxKind.CallExpression) {
            if (aCtx.opts.checkJargon !== false) {
                checkCallExpressionJargonHelper(node as ts.CallExpression, aCtx.sourceFile, aCtx);
            }
            return;
        }
        this.dispatchDeclarationAstNode(node, aCtx);
    }

    /**
     * Audits Python source content for function names, length, and anti-jargon conventions.
     */
    private auditPythonSource(content: string, ctx: AnalyzerContext, issues: Issue[]): void {
        const opts = (ctx.options || {}) as NamingOptions;
        const vagueSet = opts.vagueBlacklist
            ? new Set(opts.vagueBlacklist)
            : DEFAULT_VAGUE_BLACKLIST;
        const checkDecoupling =
            opts.checkDecoupling !== false && !isCatalogOrLiteralsPath(ctx.filePath);

        auditPythonSourceHelper(
            content,
            {
                opts,
                vagueSet,
                hasTransientJargon,
                mkIssue: (finding) => this.formatIssue(ctx, finding),
                checkDecouplingSymbol: (name, kind, loc, syms) => {
                    const pyCtx: AstNamingRunContext = {
                        ctx,
                        opts,
                        issues,
                        sourceFile: undefined as unknown as ts.SourceFile,
                        symbols: syms,
                        symbolIndex: undefined,
                        emitIssue: (diagnostic: NamingDiagnosticRecord) =>
                            this.emitDiagnostic(pyCtx, diagnostic),
                        checkDecoupling,
                    };
                    this.checkDecouplingSymbol(
                        name,
                        kind,
                        { line: loc.line - 1, character: loc.character - 1 },
                        pyCtx,
                    );
                },
                issues,
            },
            this.decouplingAuditor,
        );
    }
}
