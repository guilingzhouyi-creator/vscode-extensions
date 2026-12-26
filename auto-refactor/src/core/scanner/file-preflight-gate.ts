/**
 * Module: Core Engine — Per-File Preflight Bitmask Gate
 * File Path: src/core/scanner/file-preflight-gate.ts
 * Architecture Role: Single-pass file preflight filter evaluating syntactic signals and language
 *   bounds to compile a 32-bit active analyzer bitmask prior to AST construction and dispatch.
 * Dependencies & Triggers: Consumes AnalyzerBit constants and nativeCore.scanBuiltinPreflight;
 *   invoked by runFileAnalyzers per file before streaming or legacy analyzer iteration.
 * Responsibilities:
 *   1. Evaluate file extension compatibility against language-specific analyzer packs;
 *   2. Probe content via one zero-copy Rust scanBuiltinPreflight call for triggers and lineStats;
 *   3. Emit a unified 32-bit active analyzer bitmask enabling O(1) single-cycle dispatching;
 *   4. Support `bypassPreflight: true` escape hatch for deterministic unconstrained scanning.
 * Exit Semantics & Design Rationale: Pure, fail-safe evaluation returning 32-bit integer mask and
 *   lineStats; reduces 10+ full-file JS passes down to one single-pass Rust scan.
 */

import * as path from 'path';
import type { ScanConfig } from '../types';
import {
    ALL_ANALYZERS_MASK,
    ANALYZER_NAME_TO_BIT,
    AnalyzerBit,
} from '../constants/analyzer-bitmask';
import { nativeCore } from '../native/native-bridge';
import { isFixtureOrMockPath, isScriptOrGatePath, isTestFilePath } from '../path';
import { isToolOrTestScript } from '../governance/path-scope';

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
const SECURITY_LEVEL_FULL = 'full';

interface SecretsPreflightOptions {
    readonly level?: unknown;
    readonly patterns?: unknown;
    readonly extraPatterns?: unknown;
    readonly entropy?: { readonly enabled?: unknown };
}

const FRONTEND_TEMPLATE_MARKER = '<template>';

/** Bit flags emitted by Rust `ops_pattern::scan_builtin_preflight`. */
const PREFLIGHT_BIT_SECRETS = 1 << 0;
const PREFLIGHT_BIT_COMPLEXITY = 1 << 2;
const PREFLIGHT_BIT_CONCURRENCY = 1 << 3;
const PREFLIGHT_BIT_FRONTEND = 1 << 4;
const PREFLIGHT_BIT_VSCODE = 1 << 5;
const PREFLIGHT_BIT_CLIENT_EXPOSURE = 1 << 6;
const PREFLIGHT_BIT_DATA_ARCHITECTURE = 1 << 7;

const PREFLIGHT_TRIGGER_MAPPINGS: ReadonlyArray<readonly [number, number]> = [
    [PREFLIGHT_BIT_SECRETS, AnalyzerBit.SECRETS],
    [PREFLIGHT_BIT_COMPLEXITY, AnalyzerBit.COMPLEXITY],
    [PREFLIGHT_BIT_CONCURRENCY, AnalyzerBit.CONCURRENCY],
    [PREFLIGHT_BIT_VSCODE, AnalyzerBit.VSCODE_EXTENSION],
    [PREFLIGHT_BIT_CLIENT_EXPOSURE, AnalyzerBit.CLIENT_EXPOSURE],
    [PREFLIGHT_BIT_DATA_ARCHITECTURE, AnalyzerBit.DATA_ARCHITECTURE],
];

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

function shouldRunFrontend(ext: string, content: string, triggerBits: number): boolean {
    if (!FRONTEND_EXTS.has(ext)) {
        return (
            (triggerBits & PREFLIGHT_BIT_FRONTEND) !== 0 &&
            content.includes(FRONTEND_TEMPLATE_MARKER)
        );
    }
    if (content.length === 0) {
        return true;
    }
    if (ext === '.ts' || ext === '.js') {
        return (triggerBits & PREFLIGHT_BIT_FRONTEND) !== 0;
    }
    return true;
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

function applyDomainPathMask(
    mask: number,
    normPath: string,
    ext: string,
    content: string,
    triggerBits: number,
): number {
    let next = mask;
    const baseName = path.posix.basename(normPath);
    if (!GATE_MANIFEST_NAMES.has(baseName) && !GATE_PATH_PATTERN.test(normPath)) {
        next &= ~AnalyzerBit.GATE_ARCHITECTURE;
    }
    if (!shouldRunTestModernity(normPath, ext, content)) {
        next &= ~AnalyzerBit.TEST_MODERNITY;
    }
    if (!shouldRunFrontend(ext, content, triggerBits)) {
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

function secretsNeedsFallback(config?: ScanConfig): boolean {
    if (config?.securityLevel === SECURITY_LEVEL_FULL) {
        return true;
    }
    const opts = config?.analyzers?.secrets?.options as SecretsPreflightOptions | undefined;
    if (!opts) {
        return false;
    }
    if (opts.level === SECURITY_LEVEL_FULL || opts.entropy?.enabled === true) {
        return true;
    }
    return (
        (Array.isArray(opts.patterns) && opts.patterns.length > 0) ||
        (Array.isArray(opts.extraPatterns) && opts.extraPatterns.length > 0)
    );
}

function applyContentTriggerMask(mask: number, triggerBits: number, config?: ScanConfig): number {
    let next = mask;
    const retainSecrets =
        (triggerBits & PREFLIGHT_BIT_SECRETS) === 0 && secretsNeedsFallback(config);
    for (let i = 0; i < PREFLIGHT_TRIGGER_MAPPINGS.length; i++) {
        const [preflightBit, analyzerBit] = PREFLIGHT_TRIGGER_MAPPINGS[i];
        if ((triggerBits & preflightBit) === 0) {
            if (analyzerBit === AnalyzerBit.SECRETS && retainSecrets) {
                continue;
            }
            next &= ~analyzerBit;
        }
    }
    return next;
}

/**
 * Evaluates file content and path in one fused Rust scan to produce both the 32-bit
 * active analyzer bitmask and exact line statistics.
 *
 * @param content - Raw file content string.
 * @param filePath - Repository-relative or absolute file path.
 * @param config - Optional scanner configuration carrying bypassPreflight override.
 * @returns Combined preflight analyzer bitmask and lineStats summary.
 */
export function evaluateFilePreflightWithStats(
    content: string,
    filePath: string,
    config?: ScanConfig,
): { mask: number; lineStats: { lines: number; nonBlankLines: number } } {
    const preflight = nativeCore.scanBuiltinPreflight(content);
    const lineStats = {
        lines: preflight.lines,
        nonBlankLines: preflight.nonBlankLines,
    };
    if (config?.bypassPreflight === true) {
        return { mask: ALL_ANALYZERS_MASK, lineStats };
    }

    const normPath = filePath.replace(/\\/g, '/');
    const ext = path.extname(normPath).toLowerCase();

    let mask = applyLanguageExtensionMask(ALL_ANALYZERS_MASK, ext);
    mask = applyDomainPathMask(mask, normPath, ext, content, preflight.triggerBits);
    mask = applyContentTriggerMask(mask, preflight.triggerBits, config);
    // Missing-header diagnostics can fire without any positive comment trigger.
    if (content.length === 0 || normPath.endsWith('.md')) {
        mask &= ~AnalyzerBit.COMMENTS;
    }
    return { mask, lineStats };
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
    return evaluateFilePreflightWithStats(content, filePath, config).mask;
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
