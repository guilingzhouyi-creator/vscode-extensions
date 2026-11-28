#!/usr/bin/env node
/**
 * Module: Verification Harness — Hot Path Benchmark (self-bootstrapping)
 * File Path: scripts/bench-hot-paths.ts
 * Architecture Role: Records and re-checks the wall time of the engine's own measured hot paths
 *   (source masking, the CMP-* content rules, and a full governance scan) over this repository's
 *   own `src`, so an optimization target is derived by measuring rather than by guessing.
 * Dependencies & Triggers: `npm run hotpath-bench` (and `-- --update` to re-record); requires a
 *   prior `npm run build`, delegates `--ablate` to `./lib/bench-hot-paths-ablate`, reads TS files.
 * Responsibilities: Pre-read the corpus outside every timed region, take the best of N rounds per
 *   hot path, print measured milliseconds, compare against the recorded baseline and fail when any
 *   path regresses beyond the declared tolerance.
 * Exit Semantics & Design Rationale: Exits 0 when every path is within tolerance or when
 *   `--update` re-records; exits 1 on a regression so the ratchet cannot be loosened silently.
 *   Timing happens in-process with the corpus cached and I/O excluded, because including file
 *   reads would let disk noise mask a real code regression. Best-of-N (not mean) is used since the
 *   signal is a floor, and the floor is what an optimization actually moves.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as path from 'path';
import type * as ApiModule from '../dist/api';
import type * as MultilangModule from '../dist/core/ast/multilang';
import type * as CompressionBoundsModule from '../dist/core/governance/rules/compression-bounds';
import type * as GovTypesModule from '../dist/core/governance/types';
import type * as SourceMaskModule from '../dist/core/policy/source-mask';
import type * as TypesModule from '../dist/core/types';
import { runGovernanceRuleAblation } from './lib/bench-hot-paths-ablate';

const loadDistModule = createRequire(__filename);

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

const ROOT = resolveProjectRoot(__dirname);
const BASELINE_PATH = path.join(ROOT, 'bench', 'hot-paths-baseline.json');

/** Rounds per measurement; the best round is reported (the floor is the stable signal). */
const ROUNDS = 7;

const REGRESSION_TOLERANCE: Readonly<Record<string, number>> = {
    'mask-source': 0.12,
    'cmp-rules': 0.12,
    'governance-scan': 0.15,
};

const DEFAULT_TOLERANCE = 0.15;

const CFG_TS: SourceMaskModule.SourceMaskConfig = {
    lineComment: '//',
    blockComment: { open: '/*', close: '*/' },
    quoteChars: '\'"`',
    multilineTemplates: true,
    regexLiterals: true,
};

interface CorpusFile {
    path: string;
    content: string;
}

interface HotPathsBaseline {
    corpusBytes: number;
    paths: Record<string, number>;
}

function collectTsFiles(dirPath: string, outFiles: string[] = []): string[] {
    for (const entry of fs.readdirSync(dirPath, { withFileTypes: true })) {
        const entryPath = path.join(dirPath, entry.name);
        if (entry.isDirectory()) collectTsFiles(entryPath, outFiles);
        else if (entry.name.endsWith('.ts')) outFiles.push(entryPath);
    }
    return outFiles;
}

function measureBestRound(label: string, body: () => void): number {
    body();
    body();
    let fastestMs = Infinity;
    for (let round = 0; round < ROUNDS; round += 1) {
        const startedNs = process.hrtime.bigint();
        body();
        fastestMs = Math.min(fastestMs, Number(process.hrtime.bigint() - startedNs) / 1e6);
    }
    console.log(`  ${label.padEnd(28)} ${fastestMs.toFixed(1)} ms`);
    return Number(fastestMs.toFixed(1));
}

function readBaseline(): HotPathsBaseline {
    if (!fs.existsSync(BASELINE_PATH)) return { corpusBytes: 0, paths: {} };
    try {
        const raw = JSON.parse(fs.readFileSync(BASELINE_PATH, 'utf8')) as Partial<HotPathsBaseline>;
        return {
            corpusBytes: typeof raw.corpusBytes === 'number' ? raw.corpusBytes : 0,
            paths: raw.paths ?? {},
        };
    } catch {
        console.log('  (baseline unreadable; treating as empty)');
        return { corpusBytes: 0, paths: {} };
    }
}

function loadCorpus(rootDir: string): { corpus: CorpusFile[]; bytes: number } {
    const files = collectTsFiles(path.join(rootDir, 'src'));
    const corpus: CorpusFile[] = [];
    let bytes = 0;
    let totalLines = 0;
    for (const filePath of files) {
        const content = fs.readFileSync(filePath, 'utf8');
        corpus.push({ path: filePath, content });
        bytes += content.length;
        totalLines += content.split('\n').length;
    }
    console.log(
        `\n=== Hot paths over ${files.length} files / ${totalLines} lines / ${bytes} bytes ` +
            `(best of ${ROUNDS}, I/O excluded) ===`,
    );
    return { corpus, bytes };
}

async function runGovernanceScan(
    api: typeof ApiModule,
    rootDir: string,
    benchDir: string,
): Promise<number> {
    fs.mkdirSync(benchDir, { recursive: true });
    const cfgPath = path.join(benchDir, '.hot-paths-config.json');
    fs.writeFileSync(
        cfgPath,
        JSON.stringify({ include: ['src/**/*.ts'], analyzers: { governance: { enabled: true } } }) +
            '\n',
    );

    try {
        await api.scan({
            root: rootDir,
            configFile: cfgPath,
            cache: false,
            logLevel: 'error',
        });
        let scanBestMs = Infinity;
        let issueCount = 0;
        for (let round = 0; round < ROUNDS; round += 1) {
            const startedNs = process.hrtime.bigint();
            const report = await api.scan({
                root: rootDir,
                configFile: cfgPath,
                cache: false,
                logLevel: 'error',
            });
            scanBestMs = Math.min(scanBestMs, Number(process.hrtime.bigint() - startedNs) / 1e6);
            issueCount = report.issues.length;
        }
        console.log(
            `  ${'governance-scan'.padEnd(28)} ${scanBestMs.toFixed(1)} ms  (${issueCount} issues)`,
        );
        return Number(scanBestMs.toFixed(1));
    } finally {
        try {
            fs.unlinkSync(cfgPath);
        } catch (err) {
            void err;
        }
    }
}

function evaluateAgainstBaseline(
    results: Record<string, number>,
    bytes: number,
    update: boolean,
): void {
    const previous = readBaseline();
    const prevPaths = previous.paths;
    const currentMb = bytes / (1024 * 1024);
    const previousMb = (previous.corpusBytes > 0 ? previous.corpusBytes : bytes) / (1024 * 1024);

    console.log('\n=== Baseline comparison (Throughput-Normalized) ===');
    const regressions: string[] = [];
    const unbaselined: string[] = [];
    for (const [pathName, valueMs] of Object.entries(results)) {
        const beforeMs = prevPaths[pathName];
        if (beforeMs === undefined) {
            unbaselined.push(pathName);
            console.log(`  ${pathName.padEnd(28)} no baseline recorded`);
            continue;
        }
        const currentThroughput = currentMb / (valueMs / 1000);
        const beforeThroughput = previousMb / (beforeMs / 1000);
        const throughputDelta = ((currentThroughput - beforeThroughput) / beforeThroughput) * 100;
        const tolerance = (REGRESSION_TOLERANCE[pathName] ?? DEFAULT_TOLERANCE) * 100;
        const sign = throughputDelta >= 0 ? '+' : '';
        const isRegression = throughputDelta < -tolerance;
        const mark = isRegression ? 'REGRESSION' : 'ok';
        console.log(
            `  ${pathName.padEnd(28)} ${beforeThroughput.toFixed(1)} -> ${currentThroughput.toFixed(1)} MB/s (${sign}${throughputDelta.toFixed(1)}%) [${beforeMs} -> ${valueMs} ms] ${mark}`,
        );
        if (isRegression) {
            regressions.push(
                `${pathName} (throughput drop ${throughputDelta.toFixed(1)}% < -${tolerance.toFixed(0)}%)`,
            );
        }
    }

    if (update) {
        fs.writeFileSync(
            BASELINE_PATH,
            `${JSON.stringify({ generatedAt: new Date().toISOString(), corpusBytes: bytes, paths: results }, null, 2)}\n`,
        );
        console.log(`\nRecorded baseline -> ${path.relative(ROOT, BASELINE_PATH)}`);
        return;
    }

    if (unbaselined.length > 0) {
        console.error(
            `\nFAIL: unbaselined hot path(s) cannot be ratcheted: ${unbaselined.join(', ')}`,
        );
        console.error('Re-run with `--update` to establish baseline entries.');
        process.exit(1);
    }

    if (regressions.length > 0) {
        console.error(
            `\nFAIL: ${regressions.join('; ')} — regressed beyond the per-path tolerance ` +
                `versus the recorded baseline.`,
        );
        console.error('Re-run with `--update` only after confirming the change is intended.');
        process.exit(1);
    }
    console.log('\nAll hot paths within their per-path tolerance of the baseline.');
}

function buildRuleContexts(
    corpus: readonly CorpusFile[],
    maskMod: typeof SourceMaskModule,
): GovTypesModule.RuleEvaluationContext[] {
    return corpus.map((entry) => ({
        node: null as unknown as MultilangModule.NormalizedNode,
        ctx: {} as unknown as TypesModule.AnalyzerContext,
        depth: 0,
        className: null,
        binding: null,
        capabilities: {
            languageId: 'typescript',
        } as unknown as GovTypesModule.LanguageCapabilities,
        filePath: entry.path,
        content: entry.content,
        lines: entry.content.split('\n'),
        masked: maskMod.maskSourceText(entry.content, CFG_TS).masked,
    }));
}

async function main(): Promise<void> {
    const update = process.argv.includes('--update');
    const maskMod = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'policy', 'source-mask'),
    ) as typeof SourceMaskModule;
    const api = loadDistModule(path.join(ROOT, 'dist', 'api')) as typeof ApiModule;
    const rules = loadDistModule(
        path.join(ROOT, 'dist', 'core', 'governance', 'rules', 'compression-bounds'),
    ) as typeof CompressionBoundsModule;
    const benchDir = path.join(ROOT, 'bench');
    fs.mkdirSync(benchDir, { recursive: true });

    if (process.argv.includes('--ablate')) {
        await runGovernanceRuleAblation({
            api,
            projectRoot: ROOT,
            cfgDir: benchDir,
            apiOpts: { root: ROOT, cache: false, logLevel: 'error' },
            rounds: ROUNDS,
        });
        return;
    }

    const { corpus, bytes } = loadCorpus(ROOT);
    const results: Record<string, number> = {};

    results['mask-source'] = measureBestRound('mask-source', () => {
        for (const entry of corpus) maskMod.maskSourceText(entry.content, CFG_TS);
    });

    const ruleContexts = buildRuleContexts(corpus, maskMod);
    results['cmp-rules'] = measureBestRound('cmp-rules', () => {
        for (const ruleCtx of ruleContexts) {
            rules.GiantExpressionRule.checkFile?.(ruleCtx);
            rules.SingleLineMultiSemanticRule.checkFile?.(ruleCtx);
            rules.CallbackDepthRule.checkFile?.(ruleCtx);
            rules.CognitiveDensityRule.checkFile?.(ruleCtx);
        }
    });

    results['governance-scan'] = await runGovernanceScan(api, ROOT, benchDir);
    evaluateAgainstBaseline(results, bytes, update);
}

main().catch((error: unknown) => {
    console.error(error);
    process.exit(1);
});
