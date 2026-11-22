#!/usr/bin/env node
/**
 * Module: Verification Harness — Diff Interface A/B & Equivalence Benchmark
 * File Path: scripts/bench-diff.ts
 * Architecture Role: Standalone entry point that both times and gates the scan,
 *     scanDiff and scanDiffDelta interfaces exposed by the built dist/api.
 * Dependencies & Triggers: `npm run bench-diff` or manual
 *     `node scripts/dist/bench-diff.js [lines]` (default 1500) on a built dist; loads
 *     dist/api plus the editDiff and utf8 helpers from canonical `<root>/dist`, and
 *     writes a throwaway corpus under `scripts/.bench-diff-corpus`.
 * Responsibilities: Generate a large file plus small unchanged files and a JSON config;
 *     time a cold scan against scanDiff kind:'full', kind:'ranges' (editRanges supplied
 *     so Myers is skipped) and scanDiffDelta; compare their sorted issue lists
 *     byte-for-byte; and print the Myers-vs-ranges normalization micro costs.
 * Exit Semantics & Design Rationale: process.exit(0) only when both the full and ranges
 *     reports match the cold scan; otherwise, or on any rejection, log and exit 1.
 *     Equivalence is the hard gate while the timing output stays informational.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import type * as ApiModule from '../dist/api';
import type * as EditDiffModule from '../dist/core/diff/edit-diff';
import type * as Utf8Module from '../dist/core/ast/utf8';

const DEFAULT_LINES = 1500;
const LINES = parseInt(process.argv[2] ?? '', 10) || DEFAULT_LINES;

const loadModule = createRequire(__filename);

/**
 * Resolve the auto-refactor package root regardless of whether this script runs
 * directly from `scripts/` or as compiled output under `scripts/dist/`.
 */
function resolveProjectRoot(startDir: string): string {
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

const PROJECT_ROOT = resolveProjectRoot(__dirname);
const CORPUS_ROOT = path.join(PROJECT_ROOT, 'scripts', '.bench-diff-corpus');
const CACHE_DIR = path.join(os.tmpdir(), 'ar-bench-diff-cache');
const CONFIG_PATH = path.join(CORPUS_ROOT, 'auto-refactor.config.json');
const BIG_FILE_PATH = path.join(CORPUS_ROOT, 'src', 'big.ts');

interface LoadedModules {
    api: typeof ApiModule;
    editDiff: typeof EditDiffModule;
    utf8: typeof Utf8Module;
}

interface DiffComparisonInput {
    api: typeof ApiModule;
    base: string;
    edited: string;
    edits: EditDiffModule.EditRange[];
    micro: { tMyers: number; tNorm: number };
}

function loadDistModules(): LoadedModules {
    return {
        api: loadModule(path.join(PROJECT_ROOT, 'dist', 'api')) as typeof ApiModule,
        editDiff: loadModule(
            path.join(PROJECT_ROOT, 'dist', 'core', 'diff', 'edit-diff'),
        ) as typeof EditDiffModule,
        utf8: loadModule(
            path.join(PROJECT_ROOT, 'dist', 'core', 'ast', 'utf8'),
        ) as typeof Utf8Module,
    };
}

function buildBigSource(lines: number): string {
    let source = '';
    for (let i = 0; i < lines; i++) {
        const literalNumber = 100 + (i % 7);
        source += `export function fn${i}(x: number): number {\n`;
        source += `  const LIMIT${i} = ${literalNumber};\n`;
        source += `  if (x > ${50 + i}) return ${literalNumber};\n`;
        source += `  if (x < ${-50 - i}) return ${-literalNumber};\n`;
        source += `  return x + ${literalNumber};\n`;
        source += `}\n`;
    }
    source += `export const TAG = 'shared-token-value';\n`;
    for (let i = 0; i < 12; i++) {
        source += `export const TOKEN${i} = 'shared-token-value';\n`;
    }
    return source;
}

function normalizeIssues(report: ApiModule.ScanReport): string {
    return JSON.stringify(
        report.issues
            .map((item) => ({
                id: item.id,
                message: item.message,
                location: item.location,
                detail: item.detail,
            }))
            .sort((a, b) => (a.id < b.id ? -1 : 1)),
    );
}

function buildBenchConfig(): Record<string, unknown> {
    return {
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
            complexityWarn: 8,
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
    };
}

function prepareCorpus(lines: number): { base: string; edited: string } {
    fs.rmSync(CORPUS_ROOT, { recursive: true, force: true });
    fs.rmSync(CACHE_DIR, { recursive: true, force: true });
    fs.mkdirSync(path.join(CORPUS_ROOT, 'src'), { recursive: true });
    fs.writeFileSync(CONFIG_PATH, JSON.stringify(buildBenchConfig(), null, 2));

    const base = buildBigSource(lines);
    const edited = base.replaceAll('  const LIMIT0 = 100;', '  const LIMIT0 = 777;');
    fs.writeFileSync(BIG_FILE_PATH, base);
    fs.writeFileSync(path.join(CORPUS_ROOT, 'src', 'a.ts'), 'export const A = 1;\n');
    fs.writeFileSync(path.join(CORPUS_ROOT, 'src', 'b.ts'), "export const B = 'hello world';\n");
    return { base, edited };
}

function buildDiffScanOptions(): ApiModule.ScanDiffOptions {
    return {
        root: CORPUS_ROOT,
        configFile: CONFIG_PATH,
        format: 'json',
        logLevel: 'silent',
        daemon: 'off',
        cache: false,
    };
}

function measureMicroCosts(
    modules: LoadedModules,
    base: string,
    edited: string,
): { edits: EditDiffModule.EditRange[]; tMyers: number; tNorm: number } {
    const myersStartNs = process.hrtime.bigint();
    const edits = modules.editDiff.computeEditRanges(base, edited);
    const tMyers = Number(process.hrtime.bigint() - myersStartNs) / 1e6;
    const buf = Buffer.from(edited, 'utf8');
    const normStartNs = process.hrtime.bigint();
    modules.utf8.normalizeEditRanges(edits, buf);
    const tNorm = Number(process.hrtime.bigint() - normStartNs) / 1e6;
    return { edits, tMyers, tNorm };
}

async function runDiffComparison(input: DiffComparisonInput): Promise<boolean> {
    const { api, base, edited, edits, micro } = input;
    const coldStartMs = Date.now();
    const cold = await api.scan({
        root: CORPUS_ROOT,
        configFile: CONFIG_PATH,
        format: 'json',
        logLevel: 'silent',
    });
    const coldMs = Date.now() - coldStartMs;

    fs.writeFileSync(BIG_FILE_PATH, edited);
    const diffOpts = buildDiffScanOptions();

    const fullStartMs = Date.now();
    const dFull = await api.scanDiff(
        [{ kind: 'full', filePath: 'src/big.ts', oldContent: base, newContent: edited }],
        diffOpts,
    );
    const fullMs = Date.now() - fullStartMs;

    const rangesStartMs = Date.now();
    const dRanges = await api.scanDiff(
        [{ kind: 'ranges', filePath: 'src/big.ts', newContent: edited, editRanges: edits }],
        diffOpts,
    );
    const rangesMs = Date.now() - rangesStartMs;

    const deltaStartMs = Date.now();
    await api.scanDiffDelta(
        [{ kind: 'full', filePath: 'src/big.ts', oldContent: base, newContent: edited }],
        diffOpts,
    );
    const deltaMs = Date.now() - deltaStartMs;

    const coldNorm = normalizeIssues(cold);
    const byteEqFull = normalizeIssues(dFull.report) === coldNorm;
    const byteEqRanges = normalizeIssues(dRanges.report) === coldNorm;

    console.log(
        `big-file lines=${LINES} (myers=${micro.tMyers.toFixed(2)}ms ranges-normalize=${micro.tNorm.toFixed(3)}ms)`,
    );
    console.log(
        `cold=${coldMs}ms  scanDiff-full=${fullMs}ms  scanDiff-ranges=${rangesMs}ms  scanDiffDelta=${deltaMs}ms`,
    );
    console.log(
        `full vs cold=${(coldMs / fullMs).toFixed(2)}x  ranges vs cold=${(coldMs / rangesMs).toFixed(2)}x  delta vs full=${(fullMs / deltaMs).toFixed(2)}x`,
    );
    console.log(
        `byteEq-full=${byteEqFull} byteEq-ranges=${byteEqRanges}  full.stats=${JSON.stringify({ diffFiles: dFull.stats.diffFiles, diffIncremental: dFull.stats.diffIncremental, diffFull: dFull.stats.diffFull, rangesProvided: dRanges.stats.rangesProvided })}`,
    );

    return byteEqFull && byteEqRanges;
}

async function main(): Promise<void> {
    const modules = loadDistModules();
    const { base, edited } = prepareCorpus(LINES);
    const micro = measureMicroCosts(modules, base, edited);

    process.env.AR_INCREMENTAL = '1';
    process.env.AR_INCREMENTAL_MIN_LINES = '1';

    try {
        const isEquivalent = await runDiffComparison({
            api: modules.api,
            base,
            edited,
            edits: micro.edits,
            micro,
        });
        process.exit(isEquivalent ? 0 : 1);
    } finally {
        delete process.env.AR_INCREMENTAL;
        delete process.env.AR_INCREMENTAL_MIN_LINES;
    }
}

main().catch((error: unknown) => {
    console.error(error);
    process.exit(1);
});
