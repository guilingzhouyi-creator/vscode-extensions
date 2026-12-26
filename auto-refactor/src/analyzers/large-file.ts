/**
 * Module: Static Analysis — Large File & Decomposition Analyzer
 * File Path: src/analyzers/large-file.ts
 * Architecture Role: Analyzer adapter serving streaming and standalone analysis contracts.
 * Dependencies & Triggers: Core types, NodeKind/NormalizedNode, runStreaming, OxcAdapter.
 * Responsibilities: Accumulate metrics and module prefixes; emit large-file split findings.
 * Exit Semantics & Design Rationale: Returns [] within thresholds; severity is error at
 *   lines >= fileLinesFail, warning at lines >= fileLinesWarn or functions >= fileFunctionsWarn.
 */

import * as path from 'path';
import type * as ts from 'typescript';
import {
    type Analyzer,
    type AnalyzerContext,
    type Issue,
    type FileMetric,
    type Severity,
} from '../core/types';
import { NodeKind, type NormalizedNode } from '../core/ast/multilang';
import { runStreaming } from '../core/ast/traverse';
import { OxcAdapter } from '../core/ast/oxc-adapter';
import {
    analyzeCodeDensity,
    type CodeDensityMetrics,
} from '../core/intelligence/code-density-analyzer';
import {
    inferFineGrainedFileRole,
    type FileRoleInferenceResult,
} from '../core/intelligence/file-role-inference';
import {
    evaluateRoleElasticBudget,
    type ElasticBudgetEvaluation,
} from '../core/intelligence/elastic-budget-matrix';
import {
    partitionFileZones,
    type IntraFileZoneProfile,
} from '../core/intelligence/zone-partitioner';
import { isConstantDefinitionFile } from '../core/intelligence/constant-identity';
import {
    evaluateTokenDensityBand,
    MIN_TAU_SAMPLE_ELOC,
} from '../core/intelligence/payload-density';
import { computeEffectiveCodeDensity } from '../core/scoring/effective-density';
import {
    RULE_VOL_ELOC_001 as RULE_VOL_ELOC,
    RULE_VOL_LOC_001 as RULE_VOL_LOC,
    RULE_VOL_RATIO_001 as RULE_VOL_RATIO,
    RULE_VOL_DIL_001 as RULE_VOL_DIL,
    RULE_VOL_DOC_001 as RULE_VOL_DOC,
} from '../core/constants/rule-catalog.generated';
import { DIAGNOSTIC_CATALOG, createLineIssue } from '../core/rules/diagnostic-catalog';
import { countControlFlowBranches } from '../core/ast/block-scope-utils';

/** Architectural token representing benign constant library classification. */
export const ARCH_BENIGN_CONSTANT_LIBRARY = 'ARCH_BENIGN_CONSTANT_LIBRARY';

const ANALYZER_NAME = 'large-file';
const DEFAULT_MODULE_PREFIX = 'misc';
const SEVERITY_ERROR: Severity = 'error';
const SEVERITY_WARNING: Severity = 'warning';
const EXT_MARKDOWN = '.md',
    EXT_MARKDOWN_ALT = '.markdown';
const ARCHETYPE_STDLIB = 'stdlib',
    ARCHETYPE_SYSTEMS_RUNTIME = 'systems_runtime';

const MAX_BENIGN_CONSTANT_LINES = 3000,
    MAX_BENIGN_CONSTANT_FUNCTIONS = 2,
    MAX_BENIGN_CONSTANT_NESTING = 3;
const MAX_BENIGN_BRANCHES = 2,
    DENSE_COMPUTATION_LOC_THRESHOLD = 1500,
    DEFAULT_FILE_LINES_WARN = 400;
const DECOUPLED_FUNCTION_MULTIPLIER = 4,
    ROLE_SAMPLE_CHAR_LIMIT = 500,
    STDLIB_MAX_LINE_LIMIT = 3000;

/** Effective-LOC ceiling applied when the caller supplies no explicit budget. */
const DEFAULT_VOLUME_MAX_ELOC = 900;
/** Raw-LOC ceiling applied when the caller supplies no explicit budget. */
const DEFAULT_VOLUME_MAX_LOC = 1400;
/** Default target ratio between physical lines and effective code lines. */
const DEFAULT_DENSITY_RATIO_TARGET = 3.0;
/** Relaxed effective-LOC ceiling for a benign constant catalog. */
const CONSTANT_CATALOG_MAX_ELOC = 1800;
/** Relaxed raw-LOC ceiling for a benign constant catalog. */
const CONSTANT_CATALOG_MAX_LOC = 2500;
/** Smallest physical line count at which the density floor is meaningful. */
const DYNAMIC_MIN_PHYSICAL_LOC = 150;
/** Effective-LOC level at which the documentation floor starts to apply. */
const HIGH_LOAD_ELOC_THRESHOLD = 600;
/** Minimum comment ratio for a high-load module. */
const MIN_CONTRACT_COMMENT_RATIO = 0.08;
/** Physical lines below which a file is too small for the density floor to mean anything. */
const MIN_REPRESENTATIVE_LOC = 250;
const FAST_TAU_SAFE_MIN = 3.5;
const FAST_TAU_SAFE_MAX = 15.0;

const CHAR_TOKEN_LUT = (() => {
    const table = new Uint8Array(128);
    const idents = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz$';
    const delims = '(){}[];,.';
    table.fill(3, 33);
    for (let i = 0; i < idents.length; i++) table[idents.charCodeAt(i)] = 1;
    for (let i = 0; i < delims.length; i++) table[delims.charCodeAt(i)] = 2;
    return table;
})();

const VOLUME_SUGGESTION_DECOMPOSE = DIAGNOSTIC_CATALOG[RULE_VOL_ELOC].suggestion;
const VOLUME_SUGGESTION_SPLIT = DIAGNOSTIC_CATALOG[RULE_VOL_LOC].suggestion;
const VOLUME_SUGGESTION_COMPACT = DIAGNOSTIC_CATALOG[RULE_VOL_RATIO].suggestion;
const VOLUME_SUGGESTION_DOCUMENT =
    'Add type contracts, state-machine invariants, or a JSDoc header describing the module responsibilities.';

/** Strongly typed thresholds for the large-file analyzer. */
export interface LargeFileThresholds {
    effectiveLocFail?: number;
    effectiveLocWarn?: number;
    fileLinesFail?: number;
    fileLinesWarn?: number;
    /** Target physical-to-effective ratio for the dilution envelope (defaults to 3.0). */
    densityRatioTarget?: number;
    /** Absolute effective-LOC ceiling for VOL-ELOC-001 (defaults to 900). */
    maxEloc?: number;
    /** Absolute raw-LOC ceiling for VOL-LOC-001 (defaults to 1400). */
    maxLoc?: number;
    fileFunctionsWarn?: number;
    enableElasticBudget?: boolean;
    flagZonePartitioner?: boolean;
    [key: string]: unknown;
}

/** Comprehensive context packaging state required during large-file evaluation. */
export interface AnalysisEvaluationContext {
    metrics: FileMetric;
    thresholds: LargeFileThresholds;
    /** Resolved (never undefined) target ratio between physical lines and effective code lines. */
    densityRatioTarget: number;
    density: CodeDensityMetrics;
    zoneProfile: IntraFileZoneProfile;
    elasticEvaluation: ElasticBudgetEvaluation;
    roleInference: FileRoleInferenceResult;
    isBenignConstant: boolean;
}

const FIRST_WORD_RE = /^[a-z]+|^[A-Z]+/;
const STRIP_COMMENTS_RE = /\/\*[\s\S]*?\*\/|\/\/.*/g;
const EMBEDDED_TEST_HEADER_RE =
    /(?:#\[cfg\(test\)\]|mod\s+tests\b|if\s+__name__\s*==\s*['"]__main__['"])/;

function extractFirstWord(identifierName: string): string {
    const matchedTokens = FIRST_WORD_RE.exec(identifierName);
    return matchedTokens ? matchedTokens[0].toLowerCase() : DEFAULT_MODULE_PREFIX;
}

function isBenignConstantLibrary(filePath: string, content: string, metrics: FileMetric): boolean {
    if (
        metrics.functions > MAX_BENIGN_CONSTANT_FUNCTIONS ||
        metrics.maxNestingDepth > MAX_BENIGN_CONSTANT_NESTING
    ) {
        return false;
    }
    if (!isConstantDefinitionFile(filePath, content)) return false;
    const strippedContent = content.replace(STRIP_COMMENTS_RE, '');
    return (
        countControlFlowBranches(strippedContent, MAX_BENIGN_BRANCHES + 1) <= MAX_BENIGN_BRANCHES
    );
}

interface InternalEvaluationContext extends AnalysisEvaluationContext {
    readonly canSkipZoneForEloc?: boolean;
    readonly resolveTokensPerEloc?: () => number | undefined;
}

function shouldExemptElastic(evalCtx: AnalysisEvaluationContext): boolean {
    const { thresholds, density, elasticEvaluation, metrics, isBenignConstant } = evalCtx;
    if (isBenignConstant && metrics.lines <= MAX_BENIGN_CONSTANT_LINES) return true;
    if (!thresholds.enableElasticBudget && !density.isLowDensityDocumented) return false;
    const functionsWarnLimit = thresholds.fileFunctionsWarn || DEFAULT_FILE_LINES_WARN;
    if (
        density.effectiveCodeLines >= DENSE_COMPUTATION_LOC_THRESHOLD &&
        metrics.functions < functionsWarnLimit * DECOUPLED_FUNCTION_MULTIPLIER &&
        evalCtx.zoneProfile.isDecoupled
    ) {
        return true;
    }
    return !elasticEvaluation.shouldFlagLargeFile && metrics.functions < functionsWarnLimit;
}

function resolveEvaluatedEffectiveLoc(evalCtx: AnalysisEvaluationContext): number {
    const internal = evalCtx as InternalEvaluationContext;
    if (internal.canSkipZoneForEloc) {
        return evalCtx.density ? evalCtx.density.effectiveCodeLines : 0;
    }
    const zoneProfile = evalCtx.zoneProfile;
    if (zoneProfile && typeof zoneProfile.productionEffectiveLoc === 'number') {
        return zoneProfile.productionEffectiveLoc;
    }
    return evalCtx.density ? evalCtx.density.effectiveCodeLines : 0;
}

/**
 * Collect every volume-family finding for one file.
 *
 * The aggregate `large-file` rule keeps the warn/fail band semantics it has always carried, and the
 * five `VOL-*` rules add the absolute budgets on top. They are additive rather than exclusive
 * because the aggregate reports elastic pressure (band crossing, function count, entanglement)
 * while the `VOL-*` family reports absolute ceilings; a file can cross a band without breaching a
 * ceiling, and it can breach a ceiling while its band stays put if the band was widened by options.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns Findings in reporting order (aggregate first, then the first breached volume budget).
 */
function collectVolumeFindings(evalCtx: AnalysisEvaluationContext): VolumeFinding[] {
    const findings: VolumeFinding[] = [];
    const aggregate = evaluateAggregateSeverity(evalCtx);
    if (aggregate !== null) findings.push(aggregate);
    for (const finding of collectBudgetFindings(evalCtx)) findings.push(finding);
    return findings;
}

/**
 * Collect every breached absolute budget.
 *
 * The two absolute ceilings are independent red lines, so both can fire together. The tau band is a
 * separate axis — it measures tokens per effective line rather than effective lines per physical
 * line — so it is evaluated before the shape rules rather than as one of them, and it survives the
 * elasticity exemption: a file whose vertical layout is fragmented is exactly the file elasticity
 * would otherwise excuse. Only the constant-catalog exemption, where the data itself dictates the
 * layout, silences the band. The shape rules remain mutually exclusive by precedence, so at most
 * one of them is ever added.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns Breached budget findings in precedence order.
 */
function collectBudgetFindings(evalCtx: AnalysisEvaluationContext): VolumeFinding[] {
    const findings: VolumeFinding[] = [];
    const eloc = resolveEvaluatedEffectiveLoc(evalCtx);
    const totalLoc = evalCtx.metrics.lines;
    const { maxEloc, maxLoc } = resolveVolumeCaps(evalCtx);
    if (eloc > maxEloc) {
        findings.push({
            rule: RULE_VOL_ELOC,
            severity: SEVERITY_ERROR,
            message: `Effective code volume budget exceeded: ${eloc} ELOC > maximum limit ${maxEloc} ELOC (raw LOC: ${totalLoc}).`,
            suggestion: VOLUME_SUGGESTION_DECOMPOSE,
        });
    }
    if (totalLoc > maxLoc) {
        findings.push({
            rule: RULE_VOL_LOC,
            severity: SEVERITY_ERROR,
            message: `Physical line count budget exceeded: ${totalLoc} LOC > maximum limit ${maxLoc} LOC (effective: ${eloc} ELOC).`,
            suggestion: VOLUME_SUGGESTION_SPLIT,
        });
    }
    if (isVolumeEnvelopeExempt(evalCtx)) return findings;
    if (eloc >= MIN_TAU_SAMPLE_ELOC) {
        const internal = evalCtx as InternalEvaluationContext;
        const tokensPerEloc = internal.resolveTokensPerEloc
            ? internal.resolveTokensPerEloc()
            : evalCtx.metrics.tokensPerEloc;
        const tau = evaluateTokenDensityBand(tokensPerEloc, eloc);
        if (tau !== null) findings.push(tau);
    }
    if (shouldExemptElastic(evalCtx)) return findings;
    const shape = evaluateShapeFindings(evalCtx, eloc, totalLoc);
    if (shape !== null) findings.push(shape);
    return findings;
}

/**
 * Report whether the file breaches a fail-level band.
 *
 * A file whose physical length is dominated by an embedded test zone is measured on its production
 * effective LOC instead, so moving tests inline cannot by itself fail the band.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns The breach description, or null when no fail band is crossed.
 */
function checkFailThreshold(evalCtx: AnalysisEvaluationContext): string | null {
    const { metrics, thresholds } = evalCtx;
    const effectiveLoc = resolveEvaluatedEffectiveLoc(evalCtx);
    if (thresholds.effectiveLocFail && effectiveLoc >= thresholds.effectiveLocFail) {
        return `effective LOC ${effectiveLoc} >= fail threshold ${thresholds.effectiveLocFail} (lines: ${metrics.lines})`;
    }
    if (thresholds.fileLinesFail && metrics.lines >= thresholds.fileLinesFail) {
        const testWarn = thresholds.fileLinesWarn || DEFAULT_FILE_LINES_WARN;
        const internal = evalCtx as InternalEvaluationContext;
        if (!internal.canSkipZoneForEloc) {
            const zoneProfile = evalCtx.zoneProfile;
            if (zoneProfile && zoneProfile.embeddedTestLines > 0 && effectiveLoc < testWarn) {
                return null;
            }
        }
        return `lines ${metrics.lines} >= fail threshold ${thresholds.fileLinesFail}`;
    }
    return null;
}

/**
 * Report whether the effective-LOC or raw-LOC warning band was crossed.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns The band description, or null when no warning band was crossed.
 */
function evaluateLocWarnReason(evalCtx: AnalysisEvaluationContext): string | null {
    const { metrics, thresholds } = evalCtx;
    const effectiveLoc = resolveEvaluatedEffectiveLoc(evalCtx);
    if (thresholds.effectiveLocWarn && effectiveLoc >= thresholds.effectiveLocWarn) {
        return `effective LOC ${effectiveLoc} >= warn threshold ${thresholds.effectiveLocWarn} (raw lines: ${metrics.lines})`;
    }
    if (thresholds.fileLinesWarn && metrics.lines >= thresholds.fileLinesWarn) {
        const effWarn = thresholds.effectiveLocWarn || DEFAULT_FILE_LINES_WARN;
        const internal = evalCtx as InternalEvaluationContext;
        const skip =
            !internal.canSkipZoneForEloc &&
            evalCtx.zoneProfile &&
            evalCtx.zoneProfile.embeddedTestLines > 0 &&
            effectiveLoc < effWarn;
        if (!skip) return `lines ${metrics.lines} >= warn threshold ${thresholds.fileLinesWarn}`;
    }
    return null;
}

/**
 * Report whether the declared-function warning band was crossed.
 *
 * @param metrics - File metrics accumulated during the visit.
 * @param thresholds - Configured bands.
 * @returns The band description, or null when the count stays under the band.
 */
function evaluateFunctionWarnReason(
    metrics: FileMetric,
    thresholds: LargeFileThresholds,
): string | null {
    if (thresholds.fileFunctionsWarn && metrics.functions >= thresholds.fileFunctionsWarn) {
        return `functions ${metrics.functions} >= warn threshold ${thresholds.fileFunctionsWarn}`;
    }
    return null;
}

/**
 * Accumulate the reasons the file crossed a warning band.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns Human-readable band reasons, empty when no band was crossed.
 */
function collectWarnReasons(evalCtx: AnalysisEvaluationContext): string[] {
    const reasons: string[] = [];
    const locReason = evaluateLocWarnReason(evalCtx);
    if (locReason) reasons.push(locReason);
    const fnReason = evaluateFunctionWarnReason(evalCtx.metrics, evalCtx.thresholds);
    if (fnReason) reasons.push(fnReason);
    const { thresholds } = evalCtx;
    const elasticActive = thresholds.enableElasticBudget || thresholds.flagZonePartitioner;
    if (reasons.length > 0 && elasticActive && !evalCtx.zoneProfile.isDecoupled) {
        reasons.push(`high intra-file entanglement (EI: ${evalCtx.zoneProfile.entanglementIndex})`);
    }
    return reasons;
}

/**
 * Evaluate the legacy warn/fail bands of the analyzer.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns Severity to report (null when inside every band) plus the reasons behind it.
 */
function evaluateThresholdSeverity(evalCtx: AnalysisEvaluationContext): {
    severity: Severity | null;
    reasons: string[];
    bandReasons: string[];
} {
    const { metrics, isBenignConstant } = evalCtx;
    if (isBenignConstant) {
        if (metrics.lines <= MAX_BENIGN_CONSTANT_LINES) {
            return { severity: null, reasons: [], bandReasons: [] };
        }
        const reason = `constant library lines ${metrics.lines} >= relaxed limit ${MAX_BENIGN_CONSTANT_LINES} (${ARCH_BENIGN_CONSTANT_LIBRARY})`;
        return { severity: SEVERITY_ERROR, reasons: [reason], bandReasons: [reason] };
    }
    const failReason = checkFailThreshold(evalCtx);
    if (failReason)
        return { severity: SEVERITY_ERROR, reasons: [failReason], bandReasons: [failReason] };
    const warnReasons = collectWarnReasons(evalCtx);
    if (warnReasons.length > 0) {
        return { severity: SEVERITY_WARNING, reasons: warnReasons, bandReasons: warnReasons };
    }
    return { severity: null, reasons: [], bandReasons: [] };
}

/**
 * Evaluate the legacy aggregate `large-file` rule against the warn/fail bands.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns The aggregate finding, or null when the file is inside its bands.
 */
function evaluateAggregateSeverity(evalCtx: AnalysisEvaluationContext): VolumeFinding | null {
    const { severity, reasons, bandReasons } = evaluateThresholdSeverity(evalCtx);
    if (severity === null) return null;
    return {
        rule: 'large-file',
        severity,
        message:
            severity === SEVERITY_ERROR
                ? `File is too large and should be split (${reasons.join('; ')}).`
                : `File is large; consider splitting (${reasons.join('; ')}).`,
        suggestion: VOLUME_SUGGESTION_SPLIT,
        reasons: bandReasons,
    };
}

function buildSplitSuggestions(
    evalCtx: AnalysisEvaluationContext,
    moduleNames: string[],
): string[] {
    const { metrics, density, thresholds } = evalCtx;
    const suggestions: string[] = [
        `Split into smaller modules by responsibility (current: ${metrics.lines} lines, ${density.effectiveCodeLines} effective LOC, ` +
            `${metrics.functions} functions, ${metrics.topLevelDeclarations} top-level declarations, ${metrics.exportedSymbols} exports, max nesting ${metrics.maxNestingDepth}).`,
    ];
    if (moduleNames.length > 1) {
        suggestions.push(
            `Detected potential modules by name prefix: ${moduleNames.join(', ')}. ` +
                `Consider extracting each into its own file under a dedicated directory.`,
        );
    }
    if (
        (thresholds.enableElasticBudget || thresholds.flagZonePartitioner) &&
        !evalCtx.zoneProfile.isDecoupled
    ) {
        suggestions.push(
            `Zone partitioner detected ${evalCtx.zoneProfile.segments.length} interleaved transitions between compute and gateway zones. ` +
                `Extract compute kernels into a dedicated internal submodule to reduce entanglement.`,
        );
    }
    return suggestions;
}

const STDLIB_EXEMPT_ROLES = new Set([
    'algorithm_computation',
    'config_constant',
    'rules_registry',
    'shared_library',
]);

function isStdlibExempt(archetype: string | undefined, role: string, lines: number): boolean {
    const isStdlib = archetype === ARCHETYPE_STDLIB || archetype === ARCHETYPE_SYSTEMS_RUNTIME;
    return isStdlib && lines <= STDLIB_MAX_LINE_LIMIT && STDLIB_EXEMPT_ROLES.has(role);
}

function isLineNonBlank(content: string, start: number, end: number): boolean {
    for (let i = start; i < end; i++) {
        const code = content.charCodeAt(i);
        if (code > 32) {
            if (code >= 127) {
                return content.slice(start, end).trim().length > 0;
            }
            return true;
        }
    }
    return false;
}

function countLinesFromArray(rawLines: readonly string[]): {
    lines: number;
    nonBlankLines: number;
} {
    let nonBlankLines = 0;
    for (let i = 0; i < rawLines.length; i++) {
        if (isLineNonBlank(rawLines[i], 0, rawLines[i].length)) nonBlankLines++;
    }
    return { lines: rawLines.length, nonBlankLines };
}

function countLinesFromString(content: string): { lines: number; nonBlankLines: number } {
    const len = content.length;
    let lines = 1;
    let nonBlankLines = 0;
    let lineStart = 0;
    for (let i = 0; i < len; i++) {
        if (content.charCodeAt(i) !== 10) continue;
        const lineEnd = i > lineStart && content.charCodeAt(i - 1) === 13 ? i - 1 : i;
        if (isLineNonBlank(content, lineStart, lineEnd)) nonBlankLines++;
        lines++;
        lineStart = i + 1;
    }
    const tailEnd = len > lineStart && content.charCodeAt(len - 1) === 13 ? len - 1 : len;
    if (isLineNonBlank(content, lineStart, tailEnd)) nonBlankLines++;
    return { lines, nonBlankLines };
}

function resolveLineCounts(ctx: AnalyzerContext): { lines: number; nonBlankLines: number } {
    if (ctx.lineStats) return ctx.lineStats;
    if (ctx.lines) return countLinesFromArray(ctx.lines);
    const content = ctx.content || '';
    if (content.length === 0) return { lines: 1, nonBlankLines: 0 };
    return countLinesFromString(content);
}

function positiveOrInf(value: number | undefined): number {
    return value && value > 0 ? value : Number.POSITIVE_INFINITY;
}

function isCommentOrBlankLine(raw: string): boolean {
    let i = 0;
    while (i < raw.length && raw.charCodeAt(i) <= 32) i++;
    if (i === raw.length) return true;
    const c0 = raw.charCodeAt(i);
    if (c0 === 35 || c0 === 42) return true;
    return (
        c0 === 47 &&
        i + 1 < raw.length &&
        (raw.charCodeAt(i + 1) === 47 || raw.charCodeAt(i + 1) === 42)
    );
}

function scanMaskedTokens(line: string): number {
    let tokens = 0;
    let prevClass = 0;
    let hasAngle = false;
    let hasColon = false;
    for (let i = 0; i < line.length; i++) {
        const ch = line.charCodeAt(i);
        if (ch === 60) hasAngle = true;
        else if (ch === 58) hasColon = true;
        const cls = ch < 128 ? CHAR_TOKEN_LUT[ch] : 1;
        if (cls === 0) {
            prevClass = 0;
            continue;
        }
        if (cls === 2 || cls !== prevClass) tokens++;
        prevClass = cls;
    }
    return hasAngle || (hasColon && tokens <= 5) ? -tokens : tokens;
}

function isTauSafelyInsideBand(
    lines: readonly string[],
    maskedLines: readonly string[],
): { tau: number; denseLines: number } | null {
    let tokens = 0;
    let codeLines = 0;
    let nonBlankMasked = 0;
    let denseLines = 0;
    const count = Math.min(lines.length, maskedLines.length);
    for (let i = 0; i < count; i++) {
        if (isCommentOrBlankLine(lines[i])) continue;
        codeLines++;
        const rawTokens = scanMaskedTokens(maskedLines[i]);
        if (rawTokens === 0) continue;
        nonBlankMasked++;
        tokens += rawTokens < 0 ? -rawTokens : rawTokens;
        if (rawTokens >= 4) denseLines++;
    }
    if (codeLines === 0 || nonBlankMasked * 2 < codeLines) return null;
    const approxTau = tokens / codeLines;
    if (approxTau < FAST_TAU_SAFE_MIN || approxTau > FAST_TAU_SAFE_MAX) return null;
    return { tau: Number(approxTau.toFixed(2)), denseLines };
}

function computeEffectiveLineCap(t: LargeFileThresholds): number {
    return Math.min(
        positiveOrInf(t.fileLinesWarn),
        positiveOrInf(t.fileLinesFail),
        positiveOrInf(t.effectiveLocWarn),
        positiveOrInf(t.effectiveLocFail),
        t.maxEloc ?? DEFAULT_VOLUME_MAX_ELOC,
        t.maxLoc ?? DEFAULT_VOLUME_MAX_LOC,
    );
}

function resolveBandEarlyExit(
    ctx: AnalyzerContext,
    t: LargeFileThresholds,
    lineCount: number,
): { skip: boolean; tau?: number } {
    const band =
        ctx.lines && ctx.maskedLines ? isTauSafelyInsideBand(ctx.lines, ctx.maskedLines) : null;
    if (lineCount <= DYNAMIC_MIN_PHYSICAL_LOC) {
        return { skip: band !== null, tau: band?.tau };
    }
    if (lineCount >= HIGH_LOAD_ELOC_THRESHOLD || !band) {
        return { skip: false, tau: band?.tau };
    }
    const content = ctx.content || '';
    if (EMBEDDED_TEST_HEADER_RE.test(content) || content.includes('@generated')) {
        return { skip: false, tau: band.tau };
    }
    const ratioTarget = t.densityRatioTarget ?? DEFAULT_DENSITY_RATIO_TARGET;
    return { skip: band.denseLines * ratioTarget >= lineCount * 1.25, tau: band.tau };
}

function canEarlyExitSmallFile(
    ctx: AnalyzerContext,
    lineCount: number,
    nonBlankLines: number,
    functionCount: number,
): { skip: boolean; tau?: number } {
    const t = (ctx.options || {}) as LargeFileThresholds;
    if (t.enableElasticBudget === true || t.flagZonePartitioner === true) return { skip: false };
    const exceedsCaps =
        Math.max(1, lineCount) >= computeEffectiveLineCap(t) ||
        functionCount >= positiveOrInf(t.fileFunctionsWarn);
    if (exceedsCaps) {
        return { skip: false };
    }
    if (lineCount <= DYNAMIC_MIN_PHYSICAL_LOC && nonBlankLines < MIN_TAU_SAMPLE_ELOC) {
        return { skip: true };
    }
    return resolveBandEarlyExit(ctx, t, lineCount);
}

function buildEvaluationContext(
    ctx: AnalyzerContext,
    metrics: FileMetric,
    fileExt: string,
    roleInference: FileRoleInferenceResult,
): InternalEvaluationContext {
    const thresholds = (ctx.options || {}) as LargeFileThresholds;
    const ratioTarget = thresholds.densityRatioTarget ?? DEFAULT_DENSITY_RATIO_TARGET;
    const content = ctx.content || '';
    const density = analyzeCodeDensity(content, ctx.filePath);
    const elasticEvaluation = evaluateRoleElasticBudget(
        roleInference.role,
        density,
        fileExt,
        thresholds.effectiveLocWarn,
    );
    const isBenignConstant = isBenignConstantLibrary(ctx.filePath, content, metrics);
    const hasRootChildren = Boolean(
        ctx.root && Array.isArray(ctx.root.children) && ctx.root.children.length > 0,
    );
    const canSkipZoneForEloc = !hasRootChildren && !EMBEDDED_TEST_HEADER_RE.test(content);

    let cachedZoneProfile: IntraFileZoneProfile | undefined;
    let effDensityComputed = false;

    const resolveTokensPerEloc = (): number | undefined => {
        if (metrics.tokensPerEloc !== undefined) return metrics.tokensPerEloc;
        if (!effDensityComputed) {
            effDensityComputed = true;
            if (ctx.lines && ctx.maskedLines) {
                const band = isTauSafelyInsideBand(ctx.lines, ctx.maskedLines);
                if (band !== null) {
                    metrics.tokensPerEloc = band.tau;
                    return band.tau;
                }
            }
            if (content) {
                const effDensity = computeEffectiveCodeDensity(content);
                metrics.tokensPerEloc = effDensity.tokensPerEloc;
                metrics.effectiveDensity = effDensity.effectiveDensity;
                metrics.tspr = effDensity.tspr;
                metrics.por = effDensity.por;
                metrics.columnDensity = effDensity.columnDensity;
                metrics.compositeDensity = effDensity.compositeDensity;
            }
        }
        return metrics.tokensPerEloc;
    };

    return {
        metrics,
        thresholds,
        densityRatioTarget: ratioTarget,
        density,
        get zoneProfile(): IntraFileZoneProfile {
            if (!cachedZoneProfile) {
                cachedZoneProfile = partitionFileZones(content, ctx.filePath, density, ctx.root);
            }
            return cachedZoneProfile;
        },
        elasticEvaluation,
        roleInference,
        isBenignConstant,
        canSkipZoneForEloc,
        resolveTokensPerEloc,
    };
}

function buildDetailPayload(
    evalCtx: AnalysisEvaluationContext,
    reasons: string[],
    moduleNames: string[],
): Record<string, unknown> {
    const { metrics, isBenignConstant, thresholds, density, roleInference, elasticEvaluation } =
        evalCtx;
    const detailPayload: Record<string, unknown> = {
        file: metrics.file,
        lines: metrics.lines,
        nonBlankLines: metrics.nonBlankLines,
        functions: metrics.functions,
        maxNestingDepth: metrics.maxNestingDepth,
        topLevelDeclarations: metrics.topLevelDeclarations,
        exportedSymbols: metrics.exportedSymbols,
        reasons,
        inferredModules: moduleNames,
    };
    if (isBenignConstant) {
        detailPayload.ARCH_BENIGN_CONSTANT_LIBRARY = true;
        detailPayload.architecturalCategory = ARCH_BENIGN_CONSTANT_LIBRARY;
    }
    if (thresholds.enableElasticBudget === true || thresholds.flagZonePartitioner === true) {
        detailPayload.densityMetrics = density;
        detailPayload.fileRole = roleInference.role;
        detailPayload.elasticEvaluation = elasticEvaluation;
        detailPayload.zoneProfile = evalCtx.zoneProfile;
    }
    return detailPayload;
}

/**
 * Report whether the file may bypass the dynamic volume envelope checks.
 *
 * A constant catalog is one dense declaration table whose vertical layout is dictated by the data
 * it carries, so ratio and documentation floor rules do not apply to it.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns True for a benign constant library.
 */
function isVolumeEnvelopeExempt(evalCtx: AnalysisEvaluationContext): boolean {
    return evalCtx.isBenignConstant;
}

/**
 * Resolve the maximum effective-LOC and raw-LOC budgets for this file.
 *
 * These are the absolute architectural red lines, so they are independent of the analyzer's
 * warn/fail bands: a file can sit inside its warning band and still blow the absolute ceiling. A
 * constant catalog gets the relaxed cap it is allowed instead of the general budget.
 *
 * @param evalCtx - Assembled evaluation context.
 * @returns Effective-LOC cap and raw-LOC cap.
 */
function resolveVolumeCaps(evalCtx: AnalysisEvaluationContext): {
    maxEloc: number;
    maxLoc: number;
} {
    const configuredEloc = evalCtx.thresholds.maxEloc ?? DEFAULT_VOLUME_MAX_ELOC;
    const configuredLoc = evalCtx.thresholds.maxLoc ?? DEFAULT_VOLUME_MAX_LOC;
    if (evalCtx.isBenignConstant) {
        return {
            maxEloc: Math.max(configuredEloc, CONSTANT_CATALOG_MAX_ELOC),
            maxLoc: Math.max(configuredLoc, CONSTANT_CATALOG_MAX_LOC),
        };
    }
    return { maxEloc: configuredEloc, maxLoc: configuredLoc };
}

/** One volume finding: the rule that fired, its severity, and the explanation to report. */
interface VolumeFinding {
    readonly rule: string;
    readonly severity: Severity;
    readonly message: string;
    readonly suggestion: string;
    /**
     * Per-signal band reasons for the aggregate rule; the detail payload reports these verbatim.
     */
    readonly reasons?: readonly string[];
}

/**
 * Evaluate the dilution-envelope and documentation-floor rules.
 *
 * @param evalCtx - Assembled evaluation context.
 * @param eloc - Effective lines of code.
 * @param totalLoc - Physical line count.
 * @returns The first violated shape rule, or null when the file sits inside its envelope.
 */
function evaluateShapeFindings(
    evalCtx: AnalysisEvaluationContext,
    eloc: number,
    totalLoc: number,
): VolumeFinding | null {
    const dynamicMaxLoc = Math.max(
        DYNAMIC_MIN_PHYSICAL_LOC,
        Math.ceil(eloc * evalCtx.densityRatioTarget),
    );
    if (totalLoc > dynamicMaxLoc) {
        const ratio = (totalLoc / Math.max(1, eloc)).toFixed(2);
        return {
            rule: RULE_VOL_RATIO,
            severity: SEVERITY_WARNING,
            message:
                `Dynamic dilution imbalance (ratio 1:${ratio} > 1:${evalCtx.densityRatioTarget}): ` +
                `dynamic physical envelope for ${eloc} ELOC is ${dynamicMaxLoc} LOC, actual is ${totalLoc} LOC.`,
            suggestion: VOLUME_SUGGESTION_COMPACT,
        };
    }
    if (
        totalLoc >= MIN_REPRESENTATIVE_LOC &&
        eloc < Math.floor(totalLoc / evalCtx.densityRatioTarget)
    ) {
        return {
            rule: RULE_VOL_DIL,
            severity: SEVERITY_WARNING,
            message:
                `Effective logic density too low: ${eloc} ELOC is below the dynamic floor of ` +
                `${Math.floor(totalLoc / evalCtx.densityRatioTarget)} ELOC across ${totalLoc} lines.`,
            suggestion: VOLUME_SUGGESTION_COMPACT,
        };
    }
    return evaluateDocumentationFloor(evalCtx, eloc, totalLoc);
}

/**
 * Evaluate the documentation-floor rule for a high-load module.
 *
 * @param evalCtx - Assembled evaluation context.
 * @param eloc - Effective lines of code.
 * @param totalLoc - Physical line count.
 * @returns The documentation finding, or null when the contract density is sufficient.
 */
function evaluateDocumentationFloor(
    evalCtx: AnalysisEvaluationContext,
    eloc: number,
    totalLoc: number,
): VolumeFinding | null {
    if (eloc < HIGH_LOAD_ELOC_THRESHOLD || totalLoc === 0) return null;
    const commentRatio = evalCtx.density.commentRatio;
    if (commentRatio >= MIN_CONTRACT_COMMENT_RATIO) return null;
    return {
        rule: RULE_VOL_DOC,
        severity: SEVERITY_WARNING,
        message:
            `High-load logic lacks architecture contracts: ${eloc} ELOC carries a comment ratio of ` +
            `${(commentRatio * 100).toFixed(1)}%, below the ${(MIN_CONTRACT_COMMENT_RATIO * 100).toFixed(0)}% floor.`,
        suggestion: VOLUME_SUGGESTION_DOCUMENT,
    };
}

/**
 * Analyzer checking file size, line counts, function density, and modular breakdown boundaries.
 */
export class LargeFileAnalyzer implements Analyzer {
    readonly name = ANALYZER_NAME;

    private lines = 0;
    private nonBlankLines = 0;
    private functions = 0;
    private maxNesting = 0;
    private topLevelDeclarations = 0;
    private exportedSymbols = 0;
    private modules = new Set<string>();

    analyze(sourceFile: ts.SourceFile | undefined, ctx: AnalyzerContext): Issue[] {
        this.reset();
        const fileExt = path.extname(ctx.filePath);
        if (fileExt === EXT_MARKDOWN || fileExt === EXT_MARKDOWN_ALT) return [];
        const content =
            sourceFile && typeof sourceFile.text === 'string' ? sourceFile.text : ctx.content || '';
        const adapter = new OxcAdapter();
        const ast = adapter.parse(content, ctx.filePath);
        return runStreaming(adapter, ast.root, [
            { analyzer: this, ctx: { ...ctx, sourceFile, root: ast.root, adapter } },
        ]);
    }

    public resetState(): void {
        this.reset();
    }

    private reset(): void {
        this.lines = 0;
        this.nonBlankLines = 0;
        this.functions = 0;
        this.maxNesting = 0;
        this.topLevelDeclarations = 0;
        this.exportedSymbols = 0;
        this.modules.clear();
    }

    visit(
        node: NormalizedNode,
        _ctx: AnalyzerContext,
        parent: NormalizedNode | undefined,
        _grandparent: NormalizedNode | undefined,
        depth: number,
        _className: string | null,
        _binding: string | null,
    ): void {
        if (parent && parent.kind === NodeKind.SourceFile) {
            if (node.topLevel) {
                this.topLevelDeclarations++;
                if (node.exported) this.exportedSymbols++;
            }
            if (node.functionLike && node.name) {
                this.modules.add(extractFirstWord(node.name));
            }
        }
        if (node.functionLike) this.functions++;
        if (depth > this.maxNesting) this.maxNesting = depth;
    }

    finalize(ctx: AnalyzerContext): Issue[] {
        const fileExt = path.extname(ctx.filePath);
        if (fileExt === EXT_MARKDOWN || fileExt === EXT_MARKDOWN_ALT) return [];

        const { lines, nonBlankLines } = resolveLineCounts(ctx);
        this.lines = lines;
        this.nonBlankLines = nonBlankLines;
        const earlyExit = canEarlyExitSmallFile(ctx, lines, nonBlankLines, this.functions);
        if (earlyExit.skip) return [];

        const content = ctx.content || '';
        const roleInference = inferFineGrainedFileRole(
            ctx.filePath,
            content.slice(0, ROLE_SAMPLE_CHAR_LIMIT),
        );
        if (isStdlibExempt(ctx.config?.archetype, roleInference.role, this.lines)) {
            return [];
        }

        const metrics: FileMetric = {
            file: ctx.filePath,
            lines: this.lines,
            nonBlankLines: this.nonBlankLines,
            functions: this.functions,
            maxNestingDepth: this.maxNesting,
            topLevelDeclarations: this.topLevelDeclarations,
            exportedSymbols: this.exportedSymbols,
            tokensPerEloc: earlyExit.tau,
        };

        const evalCtx = buildEvaluationContext(ctx, metrics, fileExt, roleInference);
        const findings = collectVolumeFindings(evalCtx);
        if (findings.length === 0) return [];

        const moduleNames = [...this.modules];
        const splitSuggestionSuffix = buildSplitSuggestions(evalCtx, moduleNames).join(' ');
        const issueCount = findings.length;
        const issues = new Array<Issue>(issueCount);
        for (let i = 0; i < issueCount; i++) {
            const finding = findings[i];
            issues[i] = createLineIssue('large-file', ctx.filePath, {
                lineIdx: 0,
                rule: finding.rule,
                severity: finding.severity,
                message: finding.message,
                detail: buildDetailPayload(
                    evalCtx,
                    finding.reasons ? [...finding.reasons] : [finding.message],
                    moduleNames,
                ),
                suggestion: `${finding.suggestion} ${splitSuggestionSuffix}`,
            });
        }
        return issues;
    }
}
