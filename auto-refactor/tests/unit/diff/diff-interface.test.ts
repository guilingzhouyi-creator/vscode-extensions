/**
 * Module: Unit Test — Diff/Incremental Interface & CLI Changed-Set Contract
 * File Path: tests/unit/diff/diff-interface.test.ts
 * Architecture Role: Locks the incremental interface contract across `scan`, `scanDiff`,
 *   `scanDiffDelta`, `scanAndRender`, and real `dist/index.js scan --diff` subprocess execution.
 * Dependencies & Triggers: Consumes vitest, dist/api, and dist/index.js; executed via
 *   `vitest run` or `npm run validate-diff-interface`.
 * Responsibilities:
 *   1. Assert full scan runs `['dependency-graph', 'suppressions', 'arbitration', 'baseline']`;
 *   2. Assert `scanDiff` keeps suppressions & baseline ratchet while skipping cross-file passes;
 *   3. Assert `scanDiffDelta` is a strict byte-identical filter of `scanDiff`;
 *   4. Assert `scanAndRender({ diff: true })` and `dist/index.js scan --diff` scan only the
 *      changed path (no same-basename over-matching), declare incremental scope, and exit 0.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` workspaces and isolated git
 *   env (`GIT_TERMINAL_PROMPT=0`, global/system config nulled, `commit.gpgsign=false`).
 */

import { execFileSync, spawnSync } from 'child_process';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import { describe, expect, it } from 'vitest';
import type { ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan, scanDiff, scanDiffDelta, scanAndRender } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

type DiffScanOutcome = Awaited<ReturnType<typeof scanDiff>>;

const PKG_ROOT = path.resolve(__dirname, '../../..');
const CLI_ENTRY = path.join(PKG_ROOT, 'dist', 'index.js');

const INTERFACE_CONFIG = {
    include: ['src/**/*.ts', 'other/**/*.ts'],
    analyzers: {
        'dependency-graph': { enabled: true, options: { detectCycles: true } },
        constants: { enabled: true, options: { magicNumberMin: 2 } },
        comments: { enabled: false },
        governance: { enabled: false },
    },
    suppressions: [
        {
            matchAnalyzer: 'constants',
            matchRule: 'magic-number',
            matchFile: 'src/a.ts',
            downgradeTo: 'info',
            reason: 'fixture policy: the sampling constant is deliberate',
        },
    ],
};

const A_OLD = 'export const LIMIT = 42;\n';
const A_NEW =
    "import { OTHER } from './b';\n" +
    'export const LIMIT = 42;\n' +
    'export function scale(x: number): number {\n' +
    '  return x * 42;\n' +
    '}\n' +
    'export const A = OTHER;\n';

function collectIssueTuples(report: ScanReport, fileSuffix: string) {
    const collected = [];
    for (const issue of report.issues) {
        if (!issue.location.file.endsWith(fileSuffix)) continue;
        collected.push({
            rule: issue.rule,
            file: issue.location.file.replace(/\\/g, '/'),
            line: issue.location.start.line,
            severity: issue.severity,
            suppression: issue.suppression ? issue.suppression.reason : null,
            isNew: Boolean(issue.isNew),
        });
    }
    return collected.sort((left, right) =>
        `${left.file}|${left.rule}|${left.line}`.localeCompare(
            `${right.file}|${right.rule}|${right.line}`,
        ),
    );
}

function writeWorkspaceFiles(rootDir: string, files: Record<string, string>): void {
    for (const [relPath, content] of Object.entries(files)) {
        const absPath = path.join(rootDir, relPath);
        fs.mkdirSync(path.dirname(absPath), { recursive: true });
        fs.writeFileSync(absPath, content, 'utf8');
    }
}

function removeOwnedDir(targetDir: string, prefix: string): void {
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

function cleanGitFixtureEnv(nullConfig: string): NodeJS.ProcessEnv {
    const env: NodeJS.ProcessEnv = { ...process.env };
    for (const key of [
        'GIT_DIR',
        'GIT_WORK_TREE',
        'GIT_INDEX_FILE',
        'GIT_COMMON_DIR',
        'GIT_OBJECT_DIRECTORY',
        'GIT_ALTERNATE_OBJECT_DIRECTORIES',
        'GIT_PREFIX',
        'GIT_QUARANTINE_PATH',
    ]) {
        delete env[key];
    }
    env.GIT_TERMINAL_PROMPT = '0';
    env.GIT_CONFIG_GLOBAL = nullConfig;
    env.GIT_CONFIG_SYSTEM = nullConfig;
    return env;
}

function runIsolatedGit(gitRoot: string, args: string[]): string {
    const nullConfig = process.platform === 'win32' ? 'NUL' : '/dev/null';
    return execFileSync('git', args, {
        cwd: gitRoot,
        stdio: 'pipe',
        encoding: 'utf8',
        timeout: 20000,
        env: cleanGitFixtureEnv(nullConfig),
    });
}

function setupCliDiffGitRepo(): string {
    const osBase = fs.realpathSync(os.tmpdir());
    const gitRoot = fs.mkdtempSync(path.join(osBase, 'ar-diffcli-'));
    writeWorkspaceFiles(gitRoot, {
        'auto-refactor.config.json': JSON.stringify(INTERFACE_CONFIG, null, 2),
        'src/a.ts': A_OLD,
        'src/new.ts': 'export const FRESH = 7;\n',
        'other/a.ts': 'export const SAME_NAME = 8;\n',
    });
    runIsolatedGit(gitRoot, ['init', '-q', '.']);
    runIsolatedGit(gitRoot, ['add', '-A']);
    runIsolatedGit(gitRoot, [
        '-c',
        'commit.gpgsign=false',
        '-c',
        'user.email=fixture@example.com',
        '-c',
        'user.name=fixture',
        'commit',
        '-qm',
        'init',
    ]);
    writeWorkspaceFiles(gitRoot, { 'src/a.ts': 'export const LIMIT = 99;\n' });
    return gitRoot;
}

function hasIncrementalWarning(report: ScanReport): boolean {
    for (const warning of report.summary.warnings ?? []) {
        if (warning.includes('incremental scope')) return true;
    }
    return false;
}

function assertSingleChangedPathReport(reportPath: string, expectedFile: string): void {
    const parsed = JSON.parse(fs.readFileSync(reportPath, 'utf8')) as ScanReport;
    const files = [];
    for (const metric of parsed.fileMetrics ?? []) {
        files.push(metric.file);
    }
    expect(files).toEqual([expectedFile]);
    expect(parsed.summary.filesScanned).toBe(files.length);
    expect(parsed.summary.postScanPasses).toEqual(['suppressions', 'arbitration']);
    expect(hasIncrementalWarning(parsed)).toBe(true);
}

function assertDiffAndDeltaParity(diff: DiffScanOutcome, delta: DiffScanOutcome): void {
    expect(diff.report.summary.postScanPasses).toEqual(['suppressions', 'arbitration', 'baseline']);
    expect(hasIncrementalWarning(diff.report)).toBe(true);

    const cycleIssues = [];
    const suppressed = [];
    for (const issue of diff.report.issues) {
        if (issue.rule === 'import-cycle') cycleIssues.push(issue);
        if (issue.rule === 'magic-number' && issue.location.file.endsWith('src/a.ts')) {
            suppressed.push(issue);
        }
    }
    expect(cycleIssues).toHaveLength(0);
    expect(suppressed.length).toBeGreaterThan(0);
    expect(suppressed[0].suppression).toBeDefined();
    expect(suppressed[0].severity).toBe('info');
    expect(diff.report.summary.ratchetBaselineUsed).toBe(true);

    expect(collectIssueTuples(delta.report, 'src/a.ts')).toEqual(
        collectIssueTuples(diff.report, 'src/a.ts'),
    );
    expect(delta.report.summary.postScanPasses).toEqual([
        'suppressions',
        'arbitration',
        'baseline',
    ]);
}

describe('Diff/Incremental Interface Contract (postScanPasses, suppressions, baseline)', () => {
    it('aligns full, scanDiff, and scanDiffDelta passes, suppressions, and baseline ratchet', async () => {
        const osBase = fs.realpathSync(os.tmpdir());
        const workspaceDir = fs.mkdtempSync(path.join(osBase, 'ar-diffif-'));
        const configPath = path.join(workspaceDir, 'auto-refactor.config.json');
        const baselinePath = path.join(workspaceDir, 'baseline.json');
        const options = {
            root: workspaceDir,
            configFile: configPath,
            logLevel: 'silent' as const,
            cache: false,
            daemon: 'off' as const,
            baseline: baselinePath,
            baselineGranularity: 'grouped' as const,
        };

        try {
            writeWorkspaceFiles(workspaceDir, {
                'auto-refactor.config.json': JSON.stringify(INTERFACE_CONFIG, null, 2),
                'src/a.ts': A_NEW,
                'src/b.ts': "import { A } from './a';\nexport const OTHER = A + 1;\n",
            });
            await scan({ ...options, updateBaseline: baselinePath });
            expect(fs.existsSync(baselinePath)).toBe(true);

            const full = await scan(options);
            expect(full.summary.postScanPasses).toEqual([
                'dependency-graph',
                'suppressions',
                'arbitration',
                'baseline',
            ]);
            expect(full.issues.filter((issue) => issue.rule === 'import-cycle')).toHaveLength(1);
            expect(full.summary.ratchetBaselineUsed).toBe(true);

            const diffs = [
                {
                    kind: 'full' as const,
                    filePath: 'src/a.ts',
                    oldContent: A_OLD,
                    newContent: A_NEW,
                },
            ];
            const diff = await scanDiff(diffs, options);
            const delta = await scanDiffDelta(diffs, options);
            assertDiffAndDeltaParity(diff, delta);
        } finally {
            removeOwnedDir(workspaceDir, 'ar-diffif-');
        }
    });
});

describe('CLI --diff Changed-Set Mode', () => {
    it('scans only the exact changed path without basename collision across scanAndRender and CLI', async () => {
        const gitRoot = setupCliDiffGitRepo();
        const apiReportPath = path.join(gitRoot, 'api-report.json');
        const cliReportPath = path.join(gitRoot, 'cli-report.json');
        const configPath = path.join(gitRoot, 'auto-refactor.config.json');

        try {
            const exitCode = await scanAndRender({
                root: gitRoot,
                configFile: configPath,
                format: 'json',
                out: apiReportPath,
                logLevel: 'silent',
                cache: false,
                daemon: 'off',
                diff: true,
            });
            expect(exitCode).toBe(0);
            assertSingleChangedPathReport(apiReportPath, 'src/a.ts');

            const cliProc = spawnSync(
                process.execPath,
                [
                    CLI_ENTRY,
                    'scan',
                    '--root',
                    gitRoot,
                    '--config',
                    configPath,
                    '--diff',
                    '--no-cache',
                    '--format',
                    'json',
                    '--out',
                    cliReportPath,
                ],
                { cwd: PKG_ROOT, encoding: 'utf8', timeout: 20000 },
            );
            expect(cliProc.status).toBe(0);
            assertSingleChangedPathReport(cliReportPath, 'src/a.ts');
        } finally {
            removeOwnedDir(gitRoot, 'ar-diffcli-');
        }
    });
});
