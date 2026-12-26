/**
 * Module: Verification Helper — Warm-Scan Corpus Workspace & Normalization Harness
 * File Path: scripts/lib/warm-scenario-harness.ts
 * Architecture Role: Manages temporary corpora, daemon registry isolation, report normalization,
 *   daemon stop lifecycle, and Windows-resilient cleanup for `scripts/validate-warm.ts`.
 * Dependencies & Triggers: Uses Node `child_process`, `fs`, `os`, `path`, `./resilient-fs-cleanup`,
 *   and `./warm-corpus-templates`.
 * Responsibilities:
 *   1. Resolve isolated registry/cache/corpus directories anchored below the package root.
 *   2. Materialize TS/JS and Rust corpora plus `auto-refactor.config.json` files.
 *   3. Normalize `ScanReport` objects deterministically and manage daemon cleanup.
 * Exit Semantics & Design Rationale: Best-effort cleanup fallbacks avoid cascading teardown
 *   noise on Windows handle locks while keeping real assertion verdicts authoritative.
 */

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import type { ScanOptions } from '../../dist/api';
import type { FileMetric, Issue, ScanReport, WarmStats } from '../../dist/core/types';
import { rmSyncWithRetry } from './resilient-fs-cleanup';
import {
    createBaseWarmConfig,
    WARM_TS_TEMPLATES,
    type WarmConfigOverrides,
} from './warm-corpus-templates';
import { DEFAULT_RUST_WARM_CONFIG, WARM_RUST_TEMPLATES } from './warm-rust-templates';

/** Resolved filesystem layout used throughout the warm-scan validation run. */
export interface WarmPaths {
    readonly rootDir: string;
    readonly corpusDir: string;
    readonly rustCorpusDir: string;
    readonly samplesDir: string;
    readonly scratchDir: string;
    readonly cacheDir: string;
    readonly cacheDirRust: string;
    readonly corpusConfigPath: string;
    readonly rustConfigPath: string;
}

/** Deterministic subset of `ScanReport` compared byte-for-byte between fresh and warm runs. */
export interface NormalizedWarmReport {
    readonly filesScanned: number;
    readonly issuesTotal: number;
    readonly byAnalyzer: Readonly<Record<string, number>>;
    readonly bySeverity: Readonly<Record<string, number>>;
    readonly issues: readonly Pick<
        Issue,
        'id' | 'analyzer' | 'rule' | 'severity' | 'message' | 'location' | 'detail'
    >[];
    readonly fileMetrics: readonly FileMetric[];
}

/** Scenario execution context passed from `scripts/validate-warm.ts`. */
export interface WarmScenarioContext {
    readonly paths: WarmPaths;
    readonly freshScan: (options?: Partial<ScanOptions>) => Promise<ScanReport>;
    readonly warmScan: (
        options?: Partial<ScanOptions>,
    ) => Promise<{ report: ScanReport; stats: WarmStats }>;
    readonly scanWarmRaw: (
        options?: ScanOptions,
    ) => Promise<{ report: ScanReport; stats: WarmStats }>;
    readonly checkReporter: (
        scenarioName: string,
        isConditionMet: boolean,
        details?: string,
    ) => void;
}

const CORPUS_SHARD_COUNT = 4;
const BIG_FILE_FN_COUNT = 12;
const BIG_FILE_TOKEN_COUNT = 8;

function ensureDirBestEffort(dirPath: string): void {
    try {
        fs.mkdirSync(dirPath, { recursive: true });
    } catch {
        // intentional: registry or scratch root creation may race across workers on CI.
    }
}

/**
 * Resolves isolated corpus, cache, and daemon registry paths and prepares scratch directories.
 *
 * Must run before daemon startup so `AUTO_REFACTOR_REGISTRY_DIR` points at scratch space.
 *
 * @param rootDir - Canonical `auto-refactor` package root.
 * @returns Prepared directory paths for TS and Rust corpora.
 */
export function resolveWarmPaths(rootDir: string): WarmPaths {
    const scratchDir = process.env.AUTO_REFACTOR_TMPDIR || path.join(os.tmpdir(), 'ar-temp');
    ensureDirBestEffort(scratchDir);

    process.env.AUTO_REFACTOR_REGISTRY_DIR ||= path.join(scratchDir, 'ar-warm-registry');
    ensureDirBestEffort(process.env.AUTO_REFACTOR_REGISTRY_DIR);

    const corpusDir = path.join(rootDir, 'scripts', '.corpus');
    const rustCorpusDir = path.join(rootDir, 'scripts', '.rust-corpus');

    return {
        rootDir,
        corpusDir,
        rustCorpusDir,
        samplesDir: path.join(rootDir, 'samples'),
        scratchDir,
        cacheDir: path.join(scratchDir, 'ar-warm-validate-cache'),
        cacheDirRust: path.join(scratchDir, 'ar-warm-validate-cache-rust'),
        corpusConfigPath: path.join(corpusDir, 'auto-refactor.config.json'),
        rustConfigPath: path.join(rustCorpusDir, 'auto-refactor.config.json'),
    };
}

/**
 * Writes the synthetic TS/JS source corpus and `.gitignore` fixture under `paths.corpusDir`.
 *
 * @param paths - Warm workspace path layout.
 */
export function writeTsCorpus(paths: WarmPaths): void {
    fs.mkdirSync(path.join(paths.corpusDir, 'src'), { recursive: true });
    fs.mkdirSync(path.join(paths.corpusDir, 'ignored'), { recursive: true });
    const writeFile = (relPath: string, content: string): void => {
        fs.writeFileSync(path.join(paths.corpusDir, relPath), content);
    };

    for (const [name, content] of Object.entries(WARM_TS_TEMPLATES)) {
        for (let shard = 0; shard < CORPUS_SHARD_COUNT; shard += 1) {
            writeFile(`src/unit_${name}_${shard}.ts`, content);
        }
    }

    let bigFileContent = '';
    for (let idx = 0; idx < BIG_FILE_FN_COUNT; idx += 1) {
        bigFileContent +=
            `export function fn${idx}(x: number): number {\n` +
            `  let s = 0;\n  if (x > ${idx}) s += ${idx};\n  if (x < ${idx}) s -= ${idx};\n  return s + ${idx};\n}\n`;
    }
    bigFileContent += `export const TAG = 'shared token';\n`;
    for (let idx = 0; idx < BIG_FILE_TOKEN_COUNT; idx += 1) {
        bigFileContent += `export const TOKEN${idx} = 'shared token';\n`;
    }
    writeFile('src/bigfile.ts', bigFileContent);

    writeFile(
        'src/legacy.js',
        `function compute(a, b) {\n  if (a > 5) { return b * 100; }\n  return a + 100;\n}\nconsole.log('legacy start');\nconst NAME = 'legacy name';\nmodule.exports = { compute };\n`,
    );
    writeFile('ignored/skip.ts', `export const SECRET = 'should not be scanned';\n`);
    writeFile('.gitignore', 'ignored/\n');
}

/**
 * Serializes `auto-refactor.config.json` into the TS/JS synthetic corpus directory.
 *
 * @param paths - Warm workspace path layout.
 * @param overrides - Optional scenario overrides.
 */
export function writeTsConfigFile(paths: WarmPaths, overrides?: WarmConfigOverrides): void {
    fs.writeFileSync(
        paths.corpusConfigPath,
        JSON.stringify(createBaseWarmConfig(overrides), null, 2),
    );
}

/**
 * Writes the Rust synthetic source corpus and config under `paths.rustCorpusDir`.
 *
 * @param paths - Warm workspace path layout.
 */
export function writeRustCorpus(paths: WarmPaths): void {
    fs.mkdirSync(path.join(paths.rustCorpusDir, 'src'), { recursive: true });
    for (const [name, content] of Object.entries(WARM_RUST_TEMPLATES)) {
        fs.writeFileSync(path.join(paths.rustCorpusDir, `src/${name}.rs`), content);
    }
    fs.writeFileSync(paths.rustConfigPath, JSON.stringify(DEFAULT_RUST_WARM_CONFIG, null, 2));
}

/**
 * Strips non-deterministic runtime timestamps/durations and sorts issues/metrics canonically.
 *
 * @param report - Raw `ScanReport` returned by `scan` or `scanWarm`.
 * @returns Normalized snapshot suitable for exact JSON equality checks.
 */
export function normalizeScanReport(report: ScanReport): NormalizedWarmReport {
    const issues = report.issues
        .map((item) => ({
            id: item.id,
            analyzer: item.analyzer,
            rule: item.rule,
            severity: item.severity,
            message: item.message,
            location: item.location,
            detail: item.detail,
        }))
        .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
    const fileMetrics = report.fileMetrics
        .map((metric) => ({ ...metric }))
        .sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : 0));
    return {
        filesScanned: report.summary.filesScanned,
        issuesTotal: report.summary.issuesTotal,
        byAnalyzer: report.summary.byAnalyzer,
        bySeverity: report.summary.bySeverity,
        issues,
        fileMetrics,
    };
}

/**
 * Removes a scratch directory via `rmSyncWithRetry`, renaming aside under Windows lock exhaustion.
 *
 * @param paths - Warm workspace path layout supplying the scratch parent.
 * @param targetPath - Directory path to clean up.
 */
export function removeDirectoryWithRetry(paths: WarmPaths, targetPath: string): void {
    try {
        rmSyncWithRetry(targetPath, { recursive: true, force: true });
    } catch {
        // intentional: fall back to rename-aside when an external Windows indexer holds a handle.
        try {
            fs.renameSync(
                targetPath,
                path.join(paths.scratchDir, `ar-stale-${path.basename(targetPath)}-${Date.now()}`),
            );
        } catch {
            // intentional: best-effort rename teardown.
        }
    }
}

/**
 * Issues a best-effort daemon stop against `corpusRoot`.
 *
 * @param rootDir - Package root directory containing `dist/index.js`.
 * @param corpusRoot - Corpus root associated with the running daemon.
 */
export function stopDaemonSafely(rootDir: string, corpusRoot: string): void {
    try {
        spawnSync(
            process.execPath,
            [path.join(rootDir, 'dist', 'index.js'), 'daemon', 'stop', '--root', corpusRoot],
            { stdio: 'ignore' },
        );
    } catch {
        // intentional: daemon may already be exited or absent during cleanup.
    }
}

/**
 * Stops both TS and Rust corpus daemons and removes all synthetic scratch directories.
 *
 * @param paths - Warm workspace path layout.
 */
export function cleanupWarmCorpora(paths: WarmPaths): void {
    stopDaemonSafely(paths.rootDir, paths.corpusDir);
    stopDaemonSafely(paths.rootDir, paths.rustCorpusDir);
    removeDirectoryWithRetry(paths, paths.corpusDir);
    removeDirectoryWithRetry(paths, paths.rustCorpusDir);
    removeDirectoryWithRetry(paths, paths.cacheDir);
    removeDirectoryWithRetry(paths, paths.cacheDirRust);
}
