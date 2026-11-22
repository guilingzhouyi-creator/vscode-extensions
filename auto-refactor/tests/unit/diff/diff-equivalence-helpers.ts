/**
 * Module: Test Support — Diff Equivalence Oracle Helpers & Corpus Fixtures
 * File Path: tests/unit/diff/diff-equivalence-helpers.ts
 * Architecture Role: Shared deterministic fixture builder, report normalizer, isolated
 *   `os.tmpdir()` corpus lifecycle, and daemon teardown helpers for diff equivalence suites.
 * Dependencies & Triggers: Consumes dist/api and dist/core/diff/edit-diff; imported by
 *   `diff-equivalence.test.ts`, `diff-fallback-delta.test.ts`, and `diff-daemon-roundtrip.test.ts`.
 * Responsibilities:
 *   1. Synthesize reproducible baseline TypeScript corpus files (`big.ts` / `small.ts`);
 *   2. Normalize `ScanReport` issues and fileMetrics for deterministic oracle comparison;
 *   3. Create and safely tear down path-jailed `os.tmpdir()` corpus directories and daemons.
 * Exit Semantics & Design Rationale: Pure test support module with unconditional cleanup guards.
 */

import { spawnSync } from 'child_process';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import type { ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);

/** Loaded programmatic `dist/api` surface for real cold/diff oracle invocations. */
export const diffApi = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

/** Loaded `computeEditRanges` helper from `dist/core/diff/edit-diff`. */
export const { computeEditRanges } = requireFromHere('../../../dist/core/diff/edit-diff') as {
    computeEditRanges: (oldContent: string, newContent: string) => unknown[];
};

/** Absolute path to the `auto-refactor` package root. */
export const PKG_ROOT = path.resolve(__dirname, '../../..');

/** Absolute path to the built `dist/index.js` CLI entry point. */
export const CLI_ENTRY = path.join(PKG_ROOT, 'dist', 'index.js');

/** Relative path to the large baseline TypeScript fixture file. */
export const FILE_BIG = 'src/big.ts';

/** Relative path to the small baseline TypeScript fixture file. */
export const FILE_SMALL = 'src/small.ts';

/** Config filename placed in each synthetic corpus directory. */
export const CONFIG_NAME = 'auto-refactor.config.json';

/** Default function block count for synthesized baseline corpus files. */
export const BASELINE_LINE_COUNT = 150;

/** Initial contents for `src/small.ts`. */
export const SMALL_BASELINE = "export const A = 42;\nexport const B = 'hello world exported';\n";

const MODULO_DIVISOR = 7;
const BASE_LIMIT_OFFSET = 100;
const THRESHOLD_OFFSET = 50;
const TOKEN_REPEAT_COUNT = 12;
const SHARED_TOKEN_VALUE = 'shared-token-value';

const CORPUS_CONFIG = Object.freeze({
    format: 'json',
    failOnIssue: false,
    include: ['**/*.ts'],
    exclude: ['node_modules', '.git', 'dist', 'build', 'out'],
    thresholds: {
        magicNumberMin: 2,
        duplicateLiteralThreshold: 3,
        hardcodedStringMinLength: 3,
        fileLinesWarn: 400,
        fileLinesFail: 800,
        fileFunctionsWarn: 15,
        complexityWarn: 2,
        complexityFail: 12,
    },
    analyzers: {
        constants: { enabled: true },
        'large-file': { enabled: true },
        complexity: { enabled: true },
    },
    customAnalyzers: [],
    logLevel: 'silent',
    workers: 1,
    respectGitignore: false,
    failOnAnalyzerError: false,
    parser: 'oxc',
});

/**
 * Synthesizes deterministic TypeScript source with repeated functions and shared string tokens.
 *
 * @param lineCount - Number of function blocks to generate.
 * @returns Generated TypeScript source text.
 */
export function buildBigBaselineContent(lineCount = BASELINE_LINE_COUNT): string {
    const blocks: string[] = [];
    for (let index = 0; index < lineCount; index++) {
        const limitOffset = BASE_LIMIT_OFFSET + (index % MODULO_DIVISOR);
        const positiveThreshold = THRESHOLD_OFFSET + index;
        const negativeThreshold = -THRESHOLD_OFFSET - index;
        const negativeLimit = -limitOffset;

        blocks.push(
            `export function fn${index}(x: number): number {\n` +
                `  const LIMIT${index} = ${limitOffset};\n` +
                `  if (x > ${positiveThreshold}) return ${limitOffset};\n` +
                `  if (x < ${negativeThreshold}) return ${negativeLimit};\n` +
                `  return x + ${limitOffset};\n` +
                `}\n`,
        );
    }
    blocks.push(`export const TAG = '${SHARED_TOKEN_VALUE}';\n`);
    for (let tokenIndex = 0; tokenIndex < TOKEN_REPEAT_COUNT; tokenIndex++) {
        blocks.push(`export const TOKEN${tokenIndex} = '${SHARED_TOKEN_VALUE}';\n`);
    }
    return blocks.join('');
}

/**
 * Serializes normalized summary, sorted issues, and sorted file metrics for oracle comparison.
 *
 * @param report - Raw scan or diff report.
 * @returns Canonical JSON string for deterministic byte-level comparison.
 */
export function normalizeReport(report: ScanReport): string {
    const issues = report.issues
        .map((issue) => ({
            id: issue.id,
            analyzer: issue.analyzer,
            rule: issue.rule,
            severity: issue.severity,
            message: issue.message,
            location: issue.location,
            detail: issue.detail,
            suggestion: issue.suggestion,
        }))
        .sort((left, right) => (left.id < right.id ? -1 : left.id > right.id ? 1 : 0));

    const fileMetrics = (report.fileMetrics ?? [])
        .map((metric) => ({ ...metric }))
        .sort((left, right) => (left.file < right.file ? -1 : left.file > right.file ? 1 : 0));

    return JSON.stringify({
        filesScanned: report.summary.filesScanned,
        issuesTotal: report.summary.issuesTotal,
        byAnalyzer: report.summary.byAnalyzer,
        bySeverity: report.summary.bySeverity,
        issues,
        fileMetrics,
    });
}

/**
 * Removes an owned `os.tmpdir()` scratch directory after validating prefix and symlink guards.
 *
 * @param targetDir - Directory path to delete.
 * @param prefix - Expected basename prefix under `os.tmpdir()`.
 */
export function removeOwnedDir(targetDir: string, prefix: string): void {
    if (!targetDir || !fs.existsSync(targetDir)) return;
    const resolved = path.resolve(targetDir);
    const osBase = fs.realpathSync(os.tmpdir());
    if (
        !resolved.trim() ||
        resolved === path.parse(resolved).root ||
        path.dirname(resolved) !== osBase ||
        !path.basename(resolved).startsWith(prefix) ||
        fs.lstatSync(resolved).isSymbolicLink()
    ) {
        throw new Error(`Refusing unsafe cleanup for ${resolved}`);
    }
    fs.rmSync(resolved, { recursive: true, force: true });
}

/**
 * Creates a fresh isolated corpus workspace populated with config, `big.ts`, and `small.ts`.
 *
 * @param prefix - Directory name prefix under `os.tmpdir()`.
 * @param baseContent - Initial contents for `src/big.ts`.
 * @returns Absolute path to the created corpus directory.
 */
export function setupCorpusWorkspace(prefix: string, baseContent: string): string {
    const osBase = fs.realpathSync(os.tmpdir());
    const corpusDir = fs.mkdtempSync(path.join(osBase, prefix));
    fs.mkdirSync(path.join(corpusDir, 'src'), { recursive: true });
    fs.writeFileSync(
        path.join(corpusDir, CONFIG_NAME),
        JSON.stringify(CORPUS_CONFIG, null, 2),
        'utf8',
    );
    fs.writeFileSync(path.join(corpusDir, FILE_BIG), baseContent, 'utf8');
    fs.writeFileSync(path.join(corpusDir, FILE_SMALL), SMALL_BASELINE, 'utf8');
    return corpusDir;
}

/**
 * Builds deterministic scan/diff options for a corpus workspace.
 *
 * @param corpusDir - Target corpus directory.
 * @returns Options object accepted by `scan` and `scanDiff`.
 */
export function makeScanOptions(corpusDir: string) {
    return {
        root: corpusDir,
        configFile: path.join(corpusDir, CONFIG_NAME),
        format: 'json' as const,
        logLevel: 'silent' as const,
        daemon: 'off' as const,
        cache: false,
    };
}

/**
 * Restores or deletes an environment variable value.
 *
 * @param key - Environment variable name.
 * @param previous - Prior value or undefined if unset.
 */
export function setEnvVar(key: string, previous: string | undefined): void {
    if (previous === undefined) delete process.env[key];
    else process.env[key] = previous;
}

/**
 * Enables `AR_INCREMENTAL=1` and `AR_INCREMENTAL_MIN_LINES=1` and returns a restore callback.
 *
 * @returns Function that restores both environment variables to their prior values.
 */
export function applyIncrementalEnv(): () => void {
    const prevIncremental = process.env.AR_INCREMENTAL;
    const prevMinLines = process.env.AR_INCREMENTAL_MIN_LINES;
    process.env.AR_INCREMENTAL = '1';
    process.env.AR_INCREMENTAL_MIN_LINES = '1';
    return () => {
        setEnvVar('AR_INCREMENTAL', prevIncremental);
        setEnvVar('AR_INCREMENTAL_MIN_LINES', prevMinLines);
    };
}

/**
 * Stops any background daemon bound to the given corpus root.
 *
 * @param corpusDir - Target corpus directory.
 */
export function stopCorpusDaemon(corpusDir: string): void {
    try {
        spawnSync(process.execPath, [CLI_ENTRY, 'daemon', 'stop', '--root', corpusDir], {
            stdio: 'ignore',
        });
    } catch {
        // ignore: best-effort daemon teardown
    }
}
