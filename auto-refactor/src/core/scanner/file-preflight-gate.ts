/**
 * Module: Core Engine — Per-File Preflight Bitmask Gate
 * File Path: src/core/scanner/file-preflight-gate.ts
 * Architecture Role: Single-pass file preflight filter evaluating syntactic signals and language
 *   bounds to compile a 32-bit active analyzer bitmask prior to AST construction and dispatch.
 * Dependencies & Triggers: Consumes AnalyzerBit constants and trigger-catalog; invoked by
 *   runFileAnalyzers per file before streaming or legacy analyzer iteration.
 * Responsibilities:
 *   1. Evaluate file extension compatibility against language-specific analyzer packs;
 *   2. Probe file content against fast byte trigger catalogs for secrets, comments, and complexity;
 *   3. Emit a unified 32-bit active analyzer bitmask enabling O(1) single-cycle dispatching;
 *   4. Support `bypassPreflight: true` escape hatch for deterministic unconstrained scanning.
 * Exit Semantics & Design Rationale: Pure, fail-safe evaluation returning 32-bit integer mask;
 *   never throws, allocates zero heap structures during inspection, and reduces dispatch overhead.
 */

import * as path from 'path';
import type { ScanConfig } from '../types';
import {
    ALL_ANALYZERS_MASK,
    ANALYZER_NAME_TO_BIT,
    AnalyzerBit,
} from '../constants/analyzer-bitmask';
import { isFixtureOrMockPath, isScriptOrGatePath, isTestFilePath } from '../path';
import { isToolOrTestScript } from '../governance/path-scope';
import {
    buildFirstByteLut,
    defaultTriggerCatalog,
    FRONTEND_TRIGGERS,
    matchAnyTrigger,
} from './trigger-catalog';

/** Language extension sets for fast compatibility gating. */
const PYTHON_EXTS = new Set(['.py']);
const TS_EXTS = new Set(['.ts', '.tsx', '.js', '.jsx', '.mjs', '.cjs']);
const RUST_EXTS = new Set(['.rs']);
const GDSCRIPT_EXTS = new Set(['.gd']);
const GO_EXTS = new Set(['.go']);
const SHELL_EXTS = new Set(['.sh', '.bash', '.zsh', '.ps1', '.psm1', '.psd1']);
const DOCS_EXTS = new Set(['.md']);
const VSCODE_EXTS = new Set(['.ts', '.js']);
const FRONTEND_EXTS = new Set([
    '.html',
    '.htm',
    '.jsx',
    '.tsx',
    '.vue',
    '.svelte',
    '.css',
    '.scss',
    '.less',
    '.ts',
    '.js',
]);
const GATE_MANIFEST_NAMES = new Set([
    'package.json',
    'Cargo.toml',
    'pyproject.toml',
    'go.mod',
    'project.godot',
]);

const GATE_PATH_PATTERN = /(?:\.githooks|\.husky|\.github\/workflows|\.gitlab-ci|^scripts\/)/;
const TEST_MODERNITY_PATH_RE =
    /(?:(?:^|\/)(?:tests?|__tests__|spec|specs)\/|\.(?:test|spec|e2e)\.|_test\.(?:go|py|rs|gd)$|test_[^/]+\.(?:py|gd|rs)$)/i;
const EMBEDDED_TEST_CALL_RE =
    /(?:^|[;{}\s])(?:await\s+)?(?:describe|it|test)(?:\.(?:each|skip|only|concurrent|todo|failing|serial))?\s*\(/m;
const EMBEDDED_RUST_PY_TEST_RE = /test|__main__/i;

const VSCODE_CI_FALLBACK_RE =
    /<(?:div|span|p|table|td|th|tr|li|option|svg|path|circle|rect|style|input|select)\b|transition\s*:|:(?:hover|focus|active)\b/i;
const CLIENT_EXPOSURE_CI_FALLBACK_RE =
    /\/(?:internal|actuator|debug|private|test|sandbox|preview)|<(?:button|div|span|form)|feature_flags\.|addeventlistener|onmessage/i;
const DATA_ARCHITECTURE_CI_FALLBACK_RE =
    /\b(?:repo(?:sitory)?|database|db|pool|client|model|dao|collection|prisma|table|session|orm|store)\s*\.|\.(?:find(?:By|One|First|Many)|fetchRecords|getBy|queryAll)\s*\(|(?:register_resource|registerResource|addAsset|bindResource)\s*\(/i;

const FRONTEND_FIRST_BYTE_LUT = buildFirstByteLut(FRONTEND_TRIGGERS);
const FRONTEND_TEMPLATE_MARKER = '<template>';

function shouldRunTestModernity(normPath: string, ext: string, content: string): boolean {
    if (isTestFilePath(normPath) || TEST_MODERNITY_PATH_RE.test(normPath)) {
        return true;
    }
    if (content.length === 0 || isToolOrTestScript(normPath)) {
        return false;
    }
    if (ext === '.rs' || ext === '.py') {
        return EMBEDDED_RUST_PY_TEST_RE.test(content);
    }
    return EMBEDDED_TEST_CALL_RE.test(content);
}

function shouldRunFrontend(ext: string, content: string): boolean {
    if (!FRONTEND_EXTS.has(ext) && !content.includes(FRONTEND_TEMPLATE_MARKER)) {
        return false;
    }
    if (content.length === 0) {
        return true;
    }
    if (ext === '.ts' || ext === '.js') {
        return matchAnyTrigger(content, FRONTEND_TRIGGERS, FRONTEND_FIRST_BYTE_LUT);
    }
    return true;
}

function isDomainTriggerActive(
    analyzerId: string,
    content: string,
    ciFallbackRe: RegExp,
): boolean {
    return (
        defaultTriggerCatalog.shouldExecuteAnalyzer(analyzerId, content) ||
        ciFallbackRe.test(content)
    );
}

function applyLanguageExtensionMask(mask: number, ext: string): number {
    let next = mask;
    if (!PYTHON_EXTS.has(ext)) next &= ~AnalyzerBit.PYTHON_MODERN;
    if (!TS_EXTS.has(ext)) next &= ~AnalyzerBit.TYPESCRIPT_MODERN;
    if (!RUST_EXTS.has(ext)) next &= ~AnalyzerBit.RUST_MODERN;
    if (!GDSCRIPT_EXTS.has(ext)) next &= ~(AnalyzerBit.GDSCRIPT_MODERN | AnalyzerBit.GDSCRIPT_GAME);
    if (!GO_EXTS.has(ext)) next &= ~AnalyzerBit.GO_MODERN;
    if (!SHELL_EXTS.has(ext)) next &= ~(AnalyzerBit.SHELL_LINT | AnalyzerBit.SHELL_SAFETY);
    if (!DOCS_EXTS.has(ext)) next &= ~AnalyzerBit.DOCS;
    return next;
}

function applyDomainPathMask(mask: number, normPath: string, ext: string, content: string): number {
    let next = mask;
    const baseName = path.posix.basename(normPath);
    if (!GATE_MANIFEST_NAMES.has(baseName) && !GATE_PATH_PATTERN.test(normPath)) {
        next &= ~AnalyzerBit.GATE_ARCHITECTURE;
    }
    if (!shouldRunTestModernity(normPath, ext, content)) {
        next &= ~AnalyzerBit.TEST_MODERNITY;
    }
    if (!shouldRunFrontend(ext, content)) {
        next &= ~AnalyzerBit.FRONTEND;
    }
    const isExemptUiPath =
        isTestFilePath(normPath) || isFixtureOrMockPath(normPath) || isScriptOrGatePath(normPath);
    if (!VSCODE_EXTS.has(ext) || isExemptUiPath) {
        next &= ~AnalyzerBit.VSCODE_EXTENSION;
    }
    if (isExemptUiPath) {
        next &= ~AnalyzerBit.CLIENT_EXPOSURE;
    }
    if (isToolOrTestScript(normPath)) {
        next &= ~AnalyzerBit.DATA_ARCHITECTURE;
    }
    return next;
}

function applyContentTriggerMask(mask: number, content: string): number {
    if (content.length === 0) {
        return (
            mask &
            ~(
                AnalyzerBit.VSCODE_EXTENSION |
                AnalyzerBit.CLIENT_EXPOSURE |
                AnalyzerBit.DATA_ARCHITECTURE
            )
        );
    }
    let next = mask;
    if (!defaultTriggerCatalog.shouldExecuteAnalyzer('secrets', content)) {
        next &= ~AnalyzerBit.SECRETS;
    }
    if (!defaultTriggerCatalog.shouldExecuteAnalyzer('comments', content)) {
        next &= ~AnalyzerBit.COMMENTS;
    }
    if (!defaultTriggerCatalog.shouldExecuteAnalyzer('complexity', content)) {
        next &= ~AnalyzerBit.COMPLEXITY;
    }
    if (!defaultTriggerCatalog.shouldExecuteAnalyzer('concurrency', content)) {
        next &= ~AnalyzerBit.CONCURRENCY;
    }
    if (
        (next & AnalyzerBit.VSCODE_EXTENSION) !== 0 &&
        !isDomainTriggerActive('vscode-extension', content, VSCODE_CI_FALLBACK_RE)
    ) {
        next &= ~AnalyzerBit.VSCODE_EXTENSION;
    }
    if (
        (next & AnalyzerBit.CLIENT_EXPOSURE) !== 0 &&
        !isDomainTriggerActive('client-exposure', content, CLIENT_EXPOSURE_CI_FALLBACK_RE)
    ) {
        next &= ~AnalyzerBit.CLIENT_EXPOSURE;
    }
    if (
        (next & AnalyzerBit.DATA_ARCHITECTURE) !== 0 &&
        !isDomainTriggerActive('data-architecture', content, DATA_ARCHITECTURE_CI_FALLBACK_RE)
    ) {
        next &= ~AnalyzerBit.DATA_ARCHITECTURE;
    }
    return next;
}

/**
 * Evaluates file content and path to construct a 32-bit active analyzer bitmask.
 *
 * @param content - Raw file content string.
 * @param filePath - Repository-relative or absolute file path.
 * @param config - Optional scanner configuration carrying bypassPreflight override.
 * @returns 32-bit bitmask where set bits indicate analyzers that should execute.
 */
export function evaluateFilePreflightMask(
    content: string,
    filePath: string,
    config?: ScanConfig,
): number {
    if (config?.bypassPreflight === true) {
        return ALL_ANALYZERS_MASK;
    }

    const normPath = filePath.replace(/\\/g, '/');
    const ext = path.extname(normPath).toLowerCase();

    let mask = applyLanguageExtensionMask(ALL_ANALYZERS_MASK, ext);
    mask = applyDomainPathMask(mask, normPath, ext, content);
    mask = applyContentTriggerMask(mask, content);
    return mask;
}

/**
 * Checks whether an analyzer is active given a preflight mask and analyzer name.
 * Safe fallback: unregistered/custom analyzers always return true.
 *
 * @param mask - 32-bit active analyzer bitmask.
 * @param analyzerName - Target analyzer identifier.
 * @returns True if the analyzer is cleared to execute on the file.
 */
export function isFileAnalyzerActive(mask: number, analyzerName: string): boolean {
    const bit = ANALYZER_NAME_TO_BIT[analyzerName];
    if (bit === undefined) {
        return true;
    }
    return (mask & bit) !== 0;
}
