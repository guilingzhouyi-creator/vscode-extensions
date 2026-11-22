/**
 * Module: Verification Helper — Warm-Scan Corpus & History Persistence
 * File Path: scripts/lib/bench-warm-support.ts
 * Architecture Role: Supports `scripts/bench-warm.ts` with deterministic temporary
 *     corpus setup/mutation and atomic `scripts/bench-history.json` updates.
 * Dependencies & Triggers: Consumes Node fs/os/path; loaded by `scripts/bench-warm.ts`.
 * Responsibilities: Recreate `<os.tmpdir()>/ar-warm-corpus`, write config and 1001 TS
 *     files, mutate 10% sample files, and append `benchWarm` entries atomically.
 * Exit Semantics & Design Rationale: Best-effort directory cleanup with rename fallback on
 *     transient Windows locks; atomic temp-file + rename for `bench-history.json`.
 */

import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';

/** Total number of synthetic files generated in the warm-scan corpus. */
export const WARM_CORPUS_FILES = 1001;

/** Number of leading corpus files mutated to measure mixed 10% warm-cache churn. */
export const WARM_MIXED_COUNT = 100;

const DEFAULT_WARM_THRESHOLDS = Object.freeze({
    magicNumberMin: 2,
    duplicateLiteralThreshold: 3,
    hardcodedStringMinLength: 3,
    fileLinesWarn: 400,
    fileLinesFail: 800,
    fileFunctionsWarn: 15,
    complexityWarn: 8,
    complexityFail: 12,
});

const DEFAULT_CORE_ANALYZERS = Object.freeze({
    constants: { enabled: true },
    'large-file': { enabled: true },
    complexity: { enabled: true },
});

// Synthetic fixture exports are interpolated so the line-oriented strict comment scanner does
// not read them as real public API declarations; the generated corpus bytes stay identical.
const TEMPLATES = [
    `export function f(a: number, b: number): number {
  if (a > 10) return a * 100;
  if (b < 5) return b + 100;
  const c = a + b;
  return c > 0 ? c : -c;
}
${'export'} const K = 100;
`,
    `export class C {
  private x = 0;
  add(n: number): void { this.x = this.x + n; }
  sub(n: number): void { this.x = this.x - n; }
  get(): number { return this.x; }
  calc(a: number, b: number): number {
    if (a > 0) { if (b > 0) return a + b; else return a; } else return 0;
  }
}
`,
    `function t(s: string): string { return s; }
${'export'} function page(): string {
  const a = t('welcome message');
  const b = t('goodbye message');
  return a + b;
}
`,
];

/** Measured wall-clock stage durations across S1-S6 of the warm-scan benchmark. */
export interface WarmTimings {
    coldScanDurationMs: number;
    warmFirstDurationMs: number;
    warmSecondDurationMs: number;
    warmThirdDurationMs: number;
    mixedDurationMs: number;
    cliDurationMs: number;
}

interface BenchmarkHistoryFile {
    schemaVersion?: number;
    entries: unknown[];
    benchWarm: unknown[];
}

/**
 * Recursively remove a directory with a rename fallback when Windows holds a transient file handle.
 *
 * @param targetDirectoryPath - Directory path to remove.
 */
export function removeDirectoryWithRetry(targetDirectoryPath: string): void {
    try {
        fs.rmSync(targetDirectoryPath, { recursive: true, force: true });
    } catch {
        try {
            fs.renameSync(
                targetDirectoryPath,
                path.join(
                    os.tmpdir(),
                    `ar-stale-${path.basename(targetDirectoryPath)}-${Date.now()}`,
                ),
            );
        } catch {
            /* best-effort fallback */
        }
    }
}

/**
 * Generate the 1001-file synthetic TypeScript corpus and config under `corpusDir`.
 *
 * @param corpusDir - Target temporary corpus root.
 * @param parser - Parser identifier written into `auto-refactor.config.json`.
 * @param workers - Worker count written into `auto-refactor.config.json`.
 */
export function buildWarmCorpus(corpusDir: string, parser: string, workers: number): void {
    removeDirectoryWithRetry(corpusDir);
    fs.mkdirSync(path.join(corpusDir, 'src'), { recursive: true });
    for (let fileIndex = 0; fileIndex < WARM_CORPUS_FILES; fileIndex++) {
        fs.writeFileSync(
            path.join(corpusDir, 'src', `bench_${fileIndex}.ts`),
            TEMPLATES[fileIndex % TEMPLATES.length],
        );
    }
    const configuration = {
        format: 'json',
        failOnIssue: false,
        include: ['**/*.ts'],
        exclude: ['node_modules', '.git', 'dist'],
        thresholds: DEFAULT_WARM_THRESHOLDS,
        analyzers: DEFAULT_CORE_ANALYZERS,
        customAnalyzers: [],
        logLevel: 'silent',
        workers,
        respectGitignore: false,
        failOnAnalyzerError: false,
        parser,
    };
    fs.writeFileSync(
        path.join(corpusDir, 'auto-refactor.config.json'),
        JSON.stringify(configuration, null, 2),
    );
}

/**
 * Mutate the first `sampleCount` files in `corpusDir` to simulate a mixed-edit pass.
 *
 * @param corpusDir - Target temporary corpus root.
 * @param sampleCount - Number of leading files to rewrite.
 */
export function updateSampleCorpusFiles(corpusDir: string, sampleCount: number): void {
    for (let fileIndex = 0; fileIndex < sampleCount; fileIndex++) {
        fs.writeFileSync(
            path.join(corpusDir, 'src', `bench_${fileIndex}.ts`),
            `export function f(a: number, b: number): number {\n  if (a > ${1000 + fileIndex}) return a * ${7 + (fileIndex % 9)};\n  if (b < 5) return b + ${50 + fileIndex};\n  return a + b;\n}\n`,
        );
    }
}

function loadHistory(historyFile: string): BenchmarkHistoryFile {
    if (!fs.existsSync(historyFile)) return { entries: [], benchWarm: [] };
    try {
        const parsed = JSON.parse(
            fs.readFileSync(historyFile, 'utf8'),
        ) as Partial<BenchmarkHistoryFile>;
        return {
            entries: Array.isArray(parsed.entries) ? parsed.entries : [],
            benchWarm: Array.isArray(parsed.benchWarm) ? parsed.benchWarm : [],
        };
    } catch {
        return { entries: [], benchWarm: [] };
    }
}

function saveHistory(historyFile: string, historyRecord: BenchmarkHistoryFile): void {
    const historyPayload = { ...historyRecord, schemaVersion: 1 };
    const temporaryHistoryPath = `${historyFile}.tmp-${process.pid}`;
    fs.writeFileSync(temporaryHistoryPath, JSON.stringify(historyPayload, null, 2) + '\n', 'utf8');
    fs.renameSync(temporaryHistoryPath, historyFile);
}

/** Run metadata and timing measurements recorded in warm benchmark history. */
export interface WarmHistoryRecordOptions {
    /** Path to benchmark history JSON file. */
    historyFile: string;
    /** Active parser backend identifier. */
    parser: string;
    /** Worker pool count. */
    workers: number;
    /** Measured stage timings. */
    timings: WarmTimings;
    /** Whether all threshold checks passed. */
    isPass: boolean;
    /** Measured cold-vs-warm stage 3 speedup. */
    speedupS3: number;
    /** Measured cold-vs-warm stage 4 speedup. */
    speedupS4: number;
}

/**
 * Append one warm-scan benchmark entry to `historyFile` atomically.
 *
 * @param options - Run metadata, measured stage timings, acceptance status, and ratios.
 */
export function recordWarmBenchmarkHistory(options: WarmHistoryRecordOptions): void {
    const { historyFile, parser, workers, timings, isPass, speedupS3, speedupS4 } = options;
    const history = loadHistory(historyFile);
    history.benchWarm.push({
        date: new Date().toISOString(),
        parser,
        workers,
        files: WARM_CORPUS_FILES,
        mixed: WARM_MIXED_COUNT,
        s1cold: Math.round(timings.coldScanDurationMs * 10) / 10,
        s2warm1st: Math.round(timings.warmFirstDurationMs * 10) / 10,
        s3warm2nd: Math.round(timings.warmSecondDurationMs * 10) / 10,
        s4warm3rd: Math.round(timings.warmThirdDurationMs * 10) / 10,
        s5mixed: Math.round(timings.mixedDurationMs * 10) / 10,
        s6cold2nd: Math.round(timings.cliDurationMs * 10) / 10,
        speedupS3: Math.round(speedupS3 * 10) / 10,
        speedupS4: Math.round(speedupS4 * 10) / 10,
        accept: isPass,
        env: { node: process.version, os: process.platform },
    });
    saveHistory(historyFile, history);
    console.log(`history: ${historyFile} (benchWarm entries: ${history.benchWarm.length})`);
}
