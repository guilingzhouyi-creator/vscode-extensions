/**
 * Module: Verification Helper — Baseline CLI Options & Synthetic Corpus Builders
 * File Path: scripts/lib/bench-baselines-corpus.ts
 * Architecture Role: Houses argument parsing, Windows-resilient directory cleanup, and
 *     deterministic standard/large-file corpus construction for `scripts/bench-baselines.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `os`, and `path`; consumed exclusively by
 *     `scripts/bench-baselines.ts` and `scripts/lib/bench-baselines-*.ts`.
 * Responsibilities: Resolve the canonical auto-refactor root from `scripts/` or
 *     `scripts/dist/`, parse CLI flags, purge stale corpora, and materialize standard
 *     and large-file synthetic TypeScript corpora with identical configs.
 * Exit Semantics & Design Rationale: Exits 1 when stale corpora cannot be removed under
 *     persistent file locks; falls back to same-volume temp renames for bulk cleanup.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

/** Parsed CLI configuration controlling baseline corpus sizes, parsers, and output modes. */
export interface BenchmarkOptions {
    files: number;
    iterations: number;
    workers: number;
    vsMixed: boolean;
    mixedDist: string;
    skipValidate: boolean;
    update: boolean;
    json: boolean;
    bigFiles: number;
    bigLines: number;
    profileIters: number;
    parser: string;
}

/**
 * Resolve the auto-refactor package root regardless of whether this module runs
 * from `scripts/` or compiled `scripts/dist/`.
 *
 * @param startDir - Directory containing the executing script module.
 * @returns Absolute path to the auto-refactor package root.
 */
export function resolveProjectRoot(startDir: string): string {
    let current = path.resolve(startDir);
    for (;;) {
        if (fs.existsSync(path.join(current, 'package.json'))) {
            return current;
        }
        const parent = path.dirname(current);
        if (parent === current) {
            return path.resolve(startDir, path.basename(startDir) === 'dist' ? '../..' : '..');
        }
        current = parent;
    }
}

/** Canonical auto-refactor package root. */
export const ROOT = resolveProjectRoot(__dirname);

/** Temporary root for Stage 2 standard multi-file benchmark corpora. */
export const CORPUS_STD = path.join(os.tmpdir(), 'ar-bench-standard');

/** Temporary root for Stage 3 large-file benchmark corpora. */
export const CORPUS_BIG = path.join(os.tmpdir(), 'ar-bench-big');

const DEFAULT_MIXED_DIST = path.join(os.tmpdir(), 'ar-mixed-dist');

function extractArg(argv: readonly string[], paramName: string, defaultValue: string): string {
    const matchedArg = argv.find((item) => item.startsWith(`--${paramName}=`));
    return matchedArg ? matchedArg.split('=')[1] : defaultValue;
}

function parseNumericArg(argv: readonly string[], paramName: string, defaultValue: number): number {
    const parsedValue = parseInt(extractArg(argv, paramName, String(defaultValue)), 10);
    return Number.isFinite(parsedValue) && parsedValue > 0 ? parsedValue : defaultValue;
}

/**
 * Parse CLI arguments controlling Stage 1-4 execution and reporting modes.
 *
 * @param argv - Command-line argument vector (without node executable or script path).
 * @returns Normalized baseline benchmark options with defaults applied.
 */
export function parseArgs(argv: readonly string[]): BenchmarkOptions {
    return {
        files: parseNumericArg(argv, 'files', 300),
        iterations: parseNumericArg(argv, 'iterations', 5),
        workers: parseNumericArg(argv, 'workers', 1),
        vsMixed: argv.includes('--vs-mixed'),
        mixedDist: extractArg(argv, 'mixed-dist', DEFAULT_MIXED_DIST),
        skipValidate: argv.includes('--skip-validate'),
        update: argv.includes('--update'),
        json: argv.includes('--json'),
        bigFiles: parseNumericArg(argv, 'big-files', 12),
        bigLines: parseNumericArg(argv, 'big-lines', 2600),
        profileIters: parseNumericArg(argv, 'profile-iters', 10),
        parser: extractArg(argv, 'parser', 'oxc'),
    };
}

function executeSleepSync(durationMs: number): void {
    const end = Date.now() + durationMs;
    while (Date.now() < end) {
        /* busy wait — synchronous retry context (rmSync lock retry) */
    }
}

function removeDirectoryWithRetry(targetPath: string, attempts = 3, delayMs = 300): void {
    let lastErr: unknown = null;
    for (let i = 0; i < attempts; i++) {
        try {
            fs.rmSync(targetPath, { recursive: true, force: true });
            return;
        } catch (err) {
            lastErr = err;
            if (i < attempts - 1) executeSleepSync(delayMs);
        }
    }
    try {
        fs.renameSync(
            targetPath,
            path.join(os.tmpdir(), `ar-stale-${path.basename(targetPath)}-${Date.now()}`),
        );
    } catch (renameErr) {
        throw lastErr || renameErr;
    }
}

/**
 * Clean stale temporary corpus directories before Stage 1 runs.
 *
 * @returns Nothing; exits the process with code 1 if a directory remains locked.
 */
export function cleanStaleCorpora(): void {
    const targets = [
        path.join(ROOT, 'scripts', '.corpus'),
        path.join(ROOT, 'scripts', '.bench-corpus'),
        path.join(ROOT, 'scripts', '.rust-corpus'),
        CORPUS_BIG,
    ];
    for (const target of targets) {
        try {
            removeDirectoryWithRetry(target);
        } catch (err) {
            const reason = err instanceof Error ? err.message : String(err);
            console.error(`[bench-baselines] 清理 ${target} 失败（Windows 文件锁）: ${reason}`);
            process.exit(1);
        }
    }
}

function buildConfig(workers: number): Record<string, unknown> {
    return {
        ['$schema']: './config.schema.json',
        format: 'json',
        failOnIssue: false,
        include: ['**/*.ts', '**/*.js'],
        exclude: ['node_modules', '.git', 'dist'],
        thresholds: {
            magicNumberMin: 2,
            duplicateLiteralThreshold: 3,
            hardcodedStringMinLength: 3,
            fileLinesWarn: 400,
            complexityWarn: 8,
        },
        analyzers: {
            constants: {
                enabled: true,
                options: {
                    magicNumberMin: 2,
                    duplicateLiteralThreshold: 3,
                    hardcodedStringMinLength: 3,
                },
            },
            'large-file': { enabled: true, options: { fileLinesWarn: 50, fileFunctionsWarn: 5 } },
            complexity: { enabled: true, options: { complexityWarn: 5 } },
            'no-console': { enabled: true, options: { severity: 'warning', allowed: ['error'] } },
        },
        customAnalyzers: [
            {
                name: 'no-console',
                module: path.join(ROOT, 'samples', 'dist', 'analyzers', 'no-console.js'),
                enabled: true,
                signals: ['LITERAL'],
                track: 'fast',
                options: { severity: 'warning', allowed: ['error'] },
            },
        ],
        workers,
        respectGitignore: false,
        failOnAnalyzerError: false,
        logLevel: 'info',
    };
}

// Fixture exports are interpolated so line-oriented comment scanners ignore synthetic samples.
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

/**
 * Rebuild the Stage 2 standard multi-file synthetic corpus and write its config.
 *
 * @param dir - Target temporary corpus directory.
 * @param files - Number of template files to generate.
 * @param workers - Worker count stored in `auto-refactor.config.json`.
 * @returns Absolute path to the generated `auto-refactor.config.json`.
 */
export function buildCorpus300(dir: string, files: number, workers: number): string {
    removeDirectoryWithRetry(dir);
    fs.mkdirSync(path.join(dir, 'src'), { recursive: true });
    for (let fileIdx = 0; fileIdx < files; fileIdx++) {
        fs.writeFileSync(
            path.join(dir, `src/bench_${fileIdx}.ts`),
            TEMPLATES[fileIdx % TEMPLATES.length],
        );
    }
    let big = '';
    for (let funcIdx = 0; funcIdx < 30; funcIdx++) {
        big += `export function g${funcIdx}(n: number): number { let s = 0; if (n > ${funcIdx}) s += ${funcIdx}; if (n < ${funcIdx}) s -= ${funcIdx}; return s + ${funcIdx}; }\n`;
    }
    fs.writeFileSync(path.join(dir, 'src/big.ts'), big);
    const configPath = path.join(dir, 'auto-refactor.config.json');
    fs.writeFileSync(configPath, JSON.stringify(buildConfig(workers), null, 2));
    return configPath;
}

function makeBigFunction(fileIndex: number, funcIndex: number, seed: number): string {
    const thresholdA = (funcIndex * 7 + seed) % 1000;
    const thresholdB = (funcIndex * 13 + seed * 3) % 1000;
    const multiplierC = (funcIndex * 17 + seed * 5) % 1000;
    const loopLimit = (funcIndex % 6) + 2;
    const remainderValue = (funcIndex * 11 + seed * 7) % 500;
    return [
        `export function fn${fileIndex}_${funcIndex}(a: number, b: number): number {`,
        `  let acc = ${seed % 1000};`,
        `  if (a > ${thresholdA}) {`,
        `    acc += ${thresholdA};`,
        `    if (b > ${thresholdB}) { acc -= ${thresholdB}; } else { acc += ${thresholdB}; }`,
        `  }`,
        `  for (let step = 0; step < ${loopLimit}; step++) {`,
        `    acc += step * ${multiplierC};`,
        `    if (step > 2) { acc -= ${multiplierC}; }`,
        `  }`,
        `  while (acc > 100000) { acc -= 1000; }`,
        `  return acc + ${remainderValue};`,
        `}`,
        '',
    ].join('\n');
}

/**
 * Rebuild the Stage 3 large-file synthetic corpus and write its config.
 *
 * @param dir - Target temporary corpus directory.
 * @param bigFiles - Number of large files to synthesize.
 * @param bigLines - Approximate target lines per generated file.
 * @param workers - Worker count stored in `auto-refactor.config.json`.
 * @returns Absolute path to the generated `auto-refactor.config.json`.
 */
export function buildBigCorpus(
    dir: string,
    bigFiles: number,
    bigLines: number,
    workers: number,
): string {
    removeDirectoryWithRetry(dir);
    fs.mkdirSync(path.join(dir, 'src'), { recursive: true });
    const funcsPerFile = Math.max(20, Math.round(bigLines / 13));
    for (let fileIdx = 0; fileIdx < bigFiles; fileIdx++) {
        const seed = fileIdx * 7919 + 17;
        let content = '';
        for (let funcIdx = 0; funcIdx < funcsPerFile; funcIdx++) {
            content += makeBigFunction(fileIdx, funcIdx, seed);
        }
        fs.writeFileSync(path.join(dir, `src/big_${fileIdx}.ts`), content);
    }
    const configPath = path.join(dir, 'auto-refactor.config.json');
    fs.writeFileSync(configPath, JSON.stringify(buildConfig(workers), null, 2));
    return configPath;
}
