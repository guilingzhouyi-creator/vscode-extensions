/**
 * Module: Core Governance — Redundancy & Trampoline Governance Auditor
 * File Path: src/core/governance/redundancy/redundancy-auditor.ts
 * Architecture Role: Pure policy engine enforcing vacuous trampoline blocking (ARCH-ABS-001),
 *   analyzer SSOT & 32-bit bitmask closure, cross-file 10-line code clone control, and analyzer
 *   issue construction convergence to createLineIssue.
 * Dependencies & Triggers: Pure TypeScript module using only node:path; consumed by
 *   src/cli/self-gate-redundancy.ts and unit tests.
 * Responsibilities:
 *   1. Detect <= 3 code-line modules consisting purely of relative re-exports (ARCH-ABS-001);
 *   2. Verify BUILTIN_ANALYZERS, ALL_ANALYZERS_MASK, ANALYZER_NAME_TO_BIT, and triage index SSOT;
 *   3. Detect cross-file >= 10-line normalized duplicate blocks (>= 120 chars) against ratchet;
 *   4. Detect unapproved raw Issue boilerplate in src/analyzers/*.ts modules.
 * Exit Semantics & Design Rationale: Strictly pure, zero filesystem or process I/O; returns
 *   structured deterministic results without throwing so CLI callers format gate contracts.
 */

import * as path from 'node:path';

/** Maximum non-comment code lines permitted before trampoline classification stops. */
export const MAX_TRAMPOLINE_CODE_LINES = 3;

/** Consecutive normalized code lines per sliding clone detection window. */
export const CLONE_CHUNK_SIZE = 10;

/** Minimum character length required for a 10-line chunk to be tracked as non-trivial. */
export const MIN_CLONE_CHUNK_CHARS = 120;

/** Maximum allowed cross-file duplicate pairs before the clone ratchet blocks. */
export const DEFAULT_MAX_DUPLICATE_PAIRS = 210;

/** Expected number of built-in analyzers registered in SSOT constants. */
export const EXPECTED_BUILTIN_ANALYZER_COUNT = 32;

/** Expected unsigned 32-bit mask when all built-in analyzers are active. */
export const EXPECTED_ALL_ANALYZERS_MASK = 0xffffffff;

const EXEMPT_TEST_PATH_RE = /(?:^|\/)(?:tests|test|fixtures)\//;
const EXEMPT_CLONE_PREFIX_RE = /core\/constants\/(?:rules-|rule-catalog)/;
const BLOCK_OR_LINE_COMMENT_RE = /\/\*[\s\S]*?\*\/|\/\/.*/g;
const REEXPORT_PATTERN =
    /^(?:export\s+\*\s+from|export\s*\{[^}]*\}\s*from|module\.exports\s*=)\s*['"](\.[^'"]+)['"]/;
const LOCAL_DECL_PATTERN =
    /(?:^|\s)(?:function|class|interface|type|const|let|var|enum|def|struct|fn)\s+[a-zA-Z0-9_$]+/;
const PRIVATE_TRIAGE_BIT_RE = /\bconst BIT_[A-Z_]+ = 1 << \d+;/;
const RAW_ISSUE_BOILERPLATE_RE =
    /(?:id:\s*`[a-zA-Z0-9_$-]+:)|(?:location:\s*\{\s*(?:file|start:\s*\{))/;

const PREFIX_EXPORT_BRACE = 'export {';
const PREFIX_EXPORT_STAR = 'export *';
const COMMENT_PREFIX_LINE = '//';
const COMMENT_PREFIX_STAR = '*';
const COMMENT_PREFIX_BLOCK = '/*';

/** Input source descriptor for pure redundancy governance audits. */
export interface RedundancySourceFile {
    /** Repository-relative path (POSIX or platform separators). */
    readonly relativePath: string;
    /** Raw UTF-8 source text. */
    readonly content: string;
}

/** Detected vacuous trampoline module descriptor. */
export interface TrampolineViolation {
    readonly file: string;
    readonly lines: number;
}

/** Input contract for analyzer SSOT and 32-bit bitmask closure validation. */
export interface AnalyzerBitmaskClosureInput {
    readonly builtinAnalyzers: readonly string[];
    readonly allAnalyzersMask: number;
    readonly analyzerNameToBit: Readonly<Record<string, number | undefined>>;
    readonly decodedMaskNames: readonly string[];
    readonly prefixTriageSource: string;
}

/** Result of auditing analyzer SSOT and bitmask closure. */
export interface AnalyzerClosureAuditResult {
    readonly passed: boolean;
    readonly analyzerCount: number;
    readonly failureMessage?: string;
}

/** Cross-file duplicate 10-line block occurrence pair. */
export interface DuplicateBlockPair {
    readonly fileA: string;
    readonly lineA: number;
    readonly fileB: string;
    readonly lineB: number;
}

/** Result of cross-file 10-line sliding-window code clone audit. */
export interface CodeCloneAuditResult {
    readonly uniqueChunkCount: number;
    readonly duplicatePairs: readonly DuplicateBlockPair[];
    readonly maxDuplicatePairs: number;
    readonly exceeded: boolean;
}

/** Detected raw Issue construction boilerplate in an analyzer module. */
export interface RawIssueViolation {
    readonly file: string;
    readonly match: string;
}

/** Result of analyzer issue construction SSOT closure audit. */
export interface AnalyzerIssueClosureResult {
    readonly analyzerCount: number;
    readonly violations: readonly RawIssueViolation[];
}

function normalizePosixPath(filePath: string): string {
    return filePath.replace(/\\/g, '/');
}

function isVacuousTrampolineLines(codeLines: readonly string[]): boolean {
    if (codeLines.length === 0 || codeLines.length > MAX_TRAMPOLINE_CODE_LINES) {
        return false;
    }

    for (let i = 0; i < codeLines.length; i++) {
        const line = codeLines[i];
        if (
            LOCAL_DECL_PATTERN.test(line) &&
            !line.startsWith(PREFIX_EXPORT_BRACE) &&
            !line.startsWith(PREFIX_EXPORT_STAR)
        ) {
            return false;
        }
        if (!REEXPORT_PATTERN.test(line)) {
            return false;
        }
    }

    return true;
}

/**
 * Checks whether a normalized path belongs to an exempted test or fixture directory.
 *
 * @param filePath - File path to evaluate.
 * @returns True when the path resides under tests, test, or fixtures directories.
 */
export function isExemptRedundancyTestPath(filePath: string): boolean {
    return EXEMPT_TEST_PATH_RE.test(normalizePosixPath(filePath));
}

/**
 * Checks whether a normalized path is an exempted generated rule-catalog constants module.
 *
 * @param filePath - File path to evaluate.
 * @returns True when the path matches core/constants rules or rule-catalog prefixes.
 */
export function isExemptClonePrefixPath(filePath: string): boolean {
    return EXEMPT_CLONE_PREFIX_RE.test(normalizePosixPath(filePath));
}

/**
 * Audits TypeScript source files for <= 3 code-line pure re-export trampolines (ARCH-ABS-001).
 *
 * Intentional divergence boundary vs `auditFacadeGovernance`: this gate predicate allows both
 * `./` and `../` relative re-exports, requires every non-comment code line to match the re-export
 * pattern, and exempts only `/tests/`, `/test/`, `/fixtures/` paths to preserve strict parity
 * with the retired redundancy governance script.
 *
 * @param files - Source files to inspect.
 * @returns List of violating trampoline files and their code line counts.
 */
export function auditVacuousTrampolines(
    files: readonly RedundancySourceFile[],
): TrampolineViolation[] {
    const violations: TrampolineViolation[] = [];

    for (let i = 0; i < files.length; i++) {
        const entry = files[i];
        const normPath = normalizePosixPath(entry.relativePath);
        if (isExemptRedundancyTestPath(normPath)) {
            continue;
        }

        const codeLines = entry.content
            .replace(BLOCK_OR_LINE_COMMENT_RE, '')
            .split('\n')
            .map((line) => line.trim())
            .filter((line) => line.length > 0);

        if (isVacuousTrampolineLines(codeLines)) {
            violations.push({
                file: normPath,
                lines: codeLines.length,
            });
        }
    }

    return violations;
}

/**
 * Verifies 1:1 closure across BUILTIN_ANALYZERS, AnalyzerBitmask, and prefix-triage-index.
 *
 * @param input - Compiled constant metadata and prefix triage index source text.
 * @returns Audit verdict with exact diagnostic failure message when closure drifts.
 */
export function auditAnalyzerBitmaskClosure(
    input: AnalyzerBitmaskClosureInput,
): AnalyzerClosureAuditResult {
    const count = input.builtinAnalyzers.length;
    if (count !== EXPECTED_BUILTIN_ANALYZER_COUNT) {
        return {
            passed: false,
            analyzerCount: count,
            failureMessage: `BUILTIN_ANALYZERS must contain exactly ${EXPECTED_BUILTIN_ANALYZER_COUNT} analyzers`,
        };
    }

    if (input.allAnalyzersMask >>> 0 !== EXPECTED_ALL_ANALYZERS_MASK) {
        return {
            passed: false,
            analyzerCount: count,
            failureMessage: 'ALL_ANALYZERS_MASK must be 0xFFFFFFFF',
        };
    }

    for (let i = 0; i < input.builtinAnalyzers.length; i++) {
        const name = input.builtinAnalyzers[i];
        const bit = Object.prototype.hasOwnProperty.call(input.analyzerNameToBit, name)
            ? input.analyzerNameToBit[name]
            : undefined;
        if (bit === undefined) {
            return {
                passed: false,
                analyzerCount: count,
                failureMessage: `Analyzer '${name}' must be defined in ANALYZER_NAME_TO_BIT`,
            };
        }
    }

    if (input.decodedMaskNames.length !== EXPECTED_BUILTIN_ANALYZER_COUNT) {
        return {
            passed: false,
            analyzerCount: count,
            failureMessage: `Decoded ALL_ANALYZERS_MASK must yield exactly ${EXPECTED_BUILTIN_ANALYZER_COUNT} analyzer names`,
        };
    }

    if (PRIVATE_TRIAGE_BIT_RE.test(input.prefixTriageSource)) {
        return {
            passed: false,
            analyzerCount: count,
            failureMessage:
                'prefix-triage-index.ts must NOT declare private BIT_* constants; must import AnalyzerBit from analyzer-bitmask',
        };
    }

    return { passed: true, analyzerCount: count };
}

function extractNormalizedCloneLines(content: string): string[] {
    return content
        .split('\n')
        .map((line) => line.trim())
        .filter(
            (line) =>
                line.length > 0 &&
                !line.startsWith(COMMENT_PREFIX_LINE) &&
                !line.startsWith(COMMENT_PREFIX_STAR) &&
                !line.startsWith(COMMENT_PREFIX_BLOCK),
        );
}

/**
 * Scans non-exempt source files for verbatim cross-file 10-line normalized code clones.
 *
 * Rust `crates/ops-clone` and `hygiene-clone-helper.ts` operate on intra-file rolling hashes
 * or whole-file MinHash Jaccard similarity rather than exact 10-line cross-file sliding windows,
 * so this pure sliding-window scanner preserves the exact cross-file ratchet contract.
 *
 * @param files - Source files to inspect.
 * @param maxDuplicatePairs - Ratchet limit on allowed cross-file duplicate pairs.
 * @returns Monitored unique chunk count, detected pairs, and threshold verdict.
 */
export function auditCrossFileCodeClones(
    files: readonly RedundancySourceFile[],
    maxDuplicatePairs: number = DEFAULT_MAX_DUPLICATE_PAIRS,
): CodeCloneAuditResult {
    const chunkMap = new Map<string, { readonly file: string; readonly line: number }>();
    const duplicatePairs: DuplicateBlockPair[] = [];

    for (let fileIdx = 0; fileIdx < files.length; fileIdx++) {
        const entry = files[fileIdx];
        const normPath = normalizePosixPath(entry.relativePath);
        if (isExemptRedundancyTestPath(normPath) || isExemptClonePrefixPath(normPath)) {
            continue;
        }

        const lines = extractNormalizedCloneLines(entry.content);
        for (let lineIdx = 0; lineIdx <= lines.length - CLONE_CHUNK_SIZE; lineIdx++) {
            const chunk = lines.slice(lineIdx, lineIdx + CLONE_CHUNK_SIZE).join('\n');
            if (chunk.length < MIN_CLONE_CHUNK_CHARS) {
                continue;
            }

            const existing = chunkMap.get(chunk);
            if (existing) {
                if (existing.file !== normPath) {
                    duplicatePairs.push({
                        fileA: existing.file,
                        lineA: existing.line,
                        fileB: normPath,
                        lineB: lineIdx + 1,
                    });
                }
            } else {
                chunkMap.set(chunk, { file: normPath, line: lineIdx + 1 });
            }
        }
    }

    return {
        uniqueChunkCount: chunkMap.size,
        duplicatePairs,
        maxDuplicatePairs,
        exceeded: duplicatePairs.length > maxDuplicatePairs,
    };
}

/**
 * Audits analyzer modules to ensure Issue construction converges to createLineIssue.
 *
 * @param analyzerFiles - Direct child `.ts` files under `src/analyzers/`.
 * @returns Total analyzer module count and any raw Issue boilerplate matches.
 */
export function auditAnalyzerIssueClosure(
    analyzerFiles: readonly RedundancySourceFile[],
): AnalyzerIssueClosureResult {
    const violations: RawIssueViolation[] = [];

    for (let i = 0; i < analyzerFiles.length; i++) {
        const entry = analyzerFiles[i];
        const codeOnly = entry.content.replace(BLOCK_OR_LINE_COMMENT_RE, '');
        const match = codeOnly.match(RAW_ISSUE_BOILERPLATE_RE);
        if (match) {
            violations.push({
                file: path.posix.basename(normalizePosixPath(entry.relativePath)),
                match: match[0],
            });
        }
    }

    return {
        analyzerCount: analyzerFiles.length,
        violations,
    };
}
