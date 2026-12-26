/**
 * Module: Unit Tests — Self-Audit Baseline Runner CLI
 * File Path: tests/unit/cli/run-self-audit.test.ts
 * Architecture Role: Verifies exports, report/AAS/trajectory persistence, `--check` read-only
 *   mtime preservation, `--reports-only` trajectory skip, and regression failure exit codes
 *   for `src/cli/run-self-audit.ts`.
 * Dependencies & Triggers: Consumes `../../../src/cli/run-self-audit` and
 *   `../../../src/cli/self-audit-dashboard`; executed by Vitest in isolated sandboxes.
 * Responsibilities:
 *   1. Assert legacy exports (`BASELINE_OUTPUT`, `BASELINE_AAS_OUTPUT`, `classifyDebtTier`, `runSelfAudit`);
 *   2. Verify full persistence vs `--check` zero-mutation mtimes vs `--reports-only`;
 *   3. Verify `--check` exit code 1 on composite, dimension, and debt budget regressions.
 * Exit Semantics & Design Rationale: Uses temporary sandboxes with `cache: false` and small
 *   fixture files so self-audit integration executes quickly without mutating repo artifacts.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TrajectoryAccumulator, type ScanOptions } from '../../../src/api';
import {
    BASELINE_AAS_OUTPUT,
    BASELINE_OUTPUT,
    classifyDebtTier,
    runSelfAudit,
    runSelfAuditCli,
    type SelfAuditBaselineReport,
} from '../../../src/cli/run-self-audit';
import { verifyCliCheckMode } from '../../../src/cli/self-audit-dashboard';
import type { ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const distApi = requireFromHere('../../../dist/api') as {
    readonly scan: (config: ScanOptions) => Promise<ScanReport>;
};

const tempDirs: string[] = [];

function createTempAuditRoot(): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'run-self-audit-test-'));
    tempDirs.push(dir);
    fs.mkdirSync(path.join(dir, 'src'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'scripts'), { recursive: true });
    fs.writeFileSync(
        path.join(dir, 'src', 'sample-service.ts'),
        [
            '/**',
            ' * Module: Sample — Deterministic Fixture',
            ' * File Path: src/sample-service.ts',
            ' * Architecture Role: Provides deterministic arithmetic helper for audit test.',
            ' * Dependencies & Triggers: None.',
            ' * Responsibilities: Multiply two numbers safely.',
            ' * Exit Semantics & Design Rationale: Pure function.',
            ' */',
            'export function computeScaledScore(baseScore: number, factor: number): number {',
            '    return baseScore * factor;',
            '}',
            '',
        ].join('\n'),
        'utf8',
    );
    return dir;
}

afterEach(() => {
    vi.restoreAllMocks();
    while (tempDirs.length > 0) {
        const dir = tempDirs.pop();
        if (dir) fs.rmSync(dir, { recursive: true, force: true });
    }
});

describe('run-self-audit TS implementation', () => {
    it('preserves canonical export paths, debt tier classifier, and full report schema', async () => {
        expect(path.basename(BASELINE_OUTPUT)).toBe('self-audit-baseline.json');
        expect(path.basename(BASELINE_AAS_OUTPUT)).toBe('self-audit-baseline.aas.json');
        expect(classifyDebtTier({ rule: 'SEC-VUL-001', severity: 'error' })).toBe('critical');

        const sandbox = createTempAuditRoot();
        const baselinePath = path.join(sandbox, 'reports', 'self-audit-baseline.json');
        const aasPath = path.join(sandbox, 'reports', 'self-audit-baseline.aas.json');
        const trajectoryDir = path.join(sandbox, '.refactor-trajectory');

        const report = await runSelfAudit({
            rootDir: sandbox,
            baselineOutput: baselinePath,
            aasOutput: aasPath,
            trajectoryDir,
            persist: true,
            scanRunner: distApi.scan,
            scanOptions: { cache: false, workers: 1, daemon: 'off' },
        });

        expect(report.snapshotId).toMatch(/^snapshot-/);
        expect(report.rulesDigest).toHaveLength(64);
        expect(report.configDigest).toHaveLength(64);
        expect(report.scope.filesScanned).toBeGreaterThanOrEqual(1);
        expect(report.metrics.compositeScore).toBeGreaterThan(0);
        expect(Object.keys(report.tenDimensions)).toHaveLength(10);
        expect(fs.existsSync(baselinePath)).toBe(true);
        expect(fs.existsSync(aasPath)).toBe(true);
        expect(fs.existsSync(path.join(trajectoryDir, 'baseline-signatures.json'))).toBe(true);

        const aasDoc = JSON.parse(fs.readFileSync(aasPath, 'utf8')) as {
            schema: string;
            tool: string;
        };
        expect(aasDoc.schema).toBe('aas-v1');
        expect(aasDoc.tool).toBe('auto-refactor');
    });

    it('preserves baseline and trajectory mtimes in --check mode and skips trajectory in --reports-only', async () => {
        const sandbox = createTempAuditRoot();
        const baselinePath = path.join(sandbox, 'reports', 'self-audit-baseline.json');
        const aasPath = path.join(sandbox, 'reports', 'self-audit-baseline.aas.json');
        const signaturesPath = path.join(
            sandbox,
            '.refactor-trajectory',
            'baseline-signatures.json',
        );
        const scanOverrides = { cache: false, workers: 1, daemon: 'off' as const };

        const initCode = await runSelfAuditCli(
            ['--update', '--root', sandbox],
            { stdout: () => undefined, stderr: () => undefined },
            { scanRunner: distApi.scan, scanOptions: scanOverrides },
        );
        expect(initCode).toBe(0);

        const initialBaselineStat = fs.statSync(baselinePath).mtimeMs;
        const initialAasStat = fs.statSync(aasPath).mtimeMs;
        const initialSigStat = fs.statSync(signaturesPath).mtimeMs;

        await new Promise((resolve) => setTimeout(resolve, 30));

        const alternateBaselinePath = path.join(sandbox, 'reports', 'alternate-baseline.json');
        const alternateBaseline = JSON.stringify({ metrics: { compositeScore: 1000 } });
        fs.writeFileSync(alternateBaselinePath, alternateBaseline);
        const checkOut: string[] = [];
        const checkErr: string[] = [];
        const checkCode = await runSelfAuditCli(
            ['--check', '--root', sandbox],
            {
                stdout: (line) => checkOut.push(line),
                stderr: (line) => checkErr.push(line),
            },
            {
                scanRunner: distApi.scan,
                scanOptions: scanOverrides,
                baselineOutput: alternateBaselinePath,
            },
        );
        expect(checkCode).toBe(0);
        expect(fs.readFileSync(alternateBaselinePath, 'utf8')).toBe(alternateBaseline);
        expect(checkErr).toEqual([]);
        expect(checkOut.join('\n')).toContain(
            '✔ Baseline Verified in Read-Only Mode (Zero Disk Mutation)',
        );
        expect(checkOut.join('\n')).toContain(
            '✔ [Check] Self-audit baseline verification passed with zero disk mutation.',
        );
        expect(fs.statSync(baselinePath).mtimeMs).toBe(initialBaselineStat);
        expect(fs.statSync(aasPath).mtimeMs).toBe(initialAasStat);
        expect(fs.statSync(signaturesPath).mtimeMs).toBe(initialSigStat);

        await new Promise((resolve) => setTimeout(resolve, 30));

        const reportsOnlyCode = await runSelfAuditCli(
            ['--reports-only', '--root', sandbox],
            { stdout: () => undefined, stderr: () => undefined },
            { scanRunner: distApi.scan, scanOptions: scanOverrides },
        );
        expect(reportsOnlyCode).toBe(0);
        expect(fs.statSync(baselinePath).mtimeMs).toBeGreaterThan(initialBaselineStat);
        expect(fs.statSync(aasPath).mtimeMs).toBeGreaterThan(initialAasStat);
        expect(fs.statSync(signaturesPath).mtimeMs).toBe(initialSigStat);
    });

    it('exits non-zero when --check detects composite, dimension, or debt regression', async () => {
        const sandbox = createTempAuditRoot();
        const report = await runSelfAudit({
            rootDir: sandbox,
            persist: false,
            scanRunner: distApi.scan,
            scanOptions: { cache: false, workers: 1, daemon: 'off' },
        });

        const scoreErr: string[] = [];
        expect(
            verifyCliCheckMode(
                report,
                { metrics: { compositeScore: report.metrics.compositeScore + 0.5 } },
                { stdout: () => undefined, stderr: (line) => scoreErr.push(line) },
            ),
        ).toBe(false);
        expect(scoreErr[0]).toContain('❌ Quality regression:');

        const dimErr: string[] = [];
        expect(
            verifyCliCheckMode(
                report,
                { tenDimensions: { semanticPurity: report.tenDimensions.semanticPurity + 5 } },
                { stdout: () => undefined, stderr: (line) => dimErr.push(line) },
            ),
        ).toBe(false);
        expect(dimErr[0]).toContain('❌ Dimension regression in [semanticPurity]:');

        const debtBreachReport: SelfAuditBaselineReport = {
            ...report,
            metrics: {
                ...report.metrics,
                byDebtTier: { critical: 100, high: 0, medium: 0, low: 0 },
            },
        };
        const debtErr: string[] = [];
        expect(
            verifyCliCheckMode(debtBreachReport, null, {
                stdout: () => undefined,
                stderr: (line) => debtErr.push(line),
            }),
        ).toBe(false);
        expect(debtErr[0]).toContain('❌ Technical debt breached elastic budget thresholds:');
    });

    it('reads canonical baseline over custom baselineOutput and excludes trajectory write time from durationMs', async () => {
        const sandbox = createTempAuditRoot();
        const canonicalPath = path.join(sandbox, 'reports', 'self-audit-baseline.json');
        fs.mkdirSync(path.dirname(canonicalPath), { recursive: true });
        fs.writeFileSync(
            canonicalPath,
            JSON.stringify({
                metrics: { compositeScore: 88.5 },
                trajectory: { lifetime: { totalRuns: 42 }, isFirstBaseline: false },
            }),
            'utf8',
        );

        const customBaselinePath = path.join(sandbox, 'custom', 'override-baseline.json');
        fs.mkdirSync(path.dirname(customBaselinePath), { recursive: true });
        fs.writeFileSync(
            customBaselinePath,
            JSON.stringify({
                metrics: { compositeScore: 12.0 },
                trajectory: { lifetime: { totalRuns: 999 }, isFirstBaseline: true },
            }),
            'utf8',
        );

        let nowTick = 1_750_000_000_000;
        vi.spyOn(Date, 'now').mockImplementation(() => nowTick);
        const cachedScan = await distApi.scan({
            root: sandbox,
            include: ['src/**/*.ts', 'scripts/*.js'],
            parser: 'oxc',
            cache: false,
            workers: 1,
            daemon: 'off',
            persistGovernanceSnapshot: false,
        } as ScanOptions);

        const dryReport = await runSelfAudit({
            rootDir: sandbox,
            baselineOutput: customBaselinePath,
            persist: false,
            scanRunner: async () => {
                nowTick += 17;
                return cachedScan;
            },
        });
        expect(dryReport.scope.durationMs).toBe(17);
        expect(dryReport.trajectory.lifetime).toEqual({ totalRuns: 42 });
        expect(dryReport.trajectory.isFirstBaseline).toBe(false);

        const origRecord = TrajectoryAccumulator.prototype.recordAuditRun;
        vi.spyOn(TrajectoryAccumulator.prototype, 'recordAuditRun').mockImplementationOnce(
            async function (this: TrajectoryAccumulator, ...args) {
                nowTick += 500;
                return origRecord.apply(this, args);
            },
        );

        nowTick = 1_750_000_001_000;
        const persistReport = await runSelfAudit({
            rootDir: sandbox,
            baselineOutput: customBaselinePath,
            aasOutput: path.join(sandbox, 'custom', 'override.aas.json'),
            trajectoryDir: path.join(sandbox, 'custom', 'trajectory'),
            persist: true,
            scanRunner: async () => {
                nowTick += 23;
                return cachedScan;
            },
        });
        expect(persistReport.scope.durationMs).toBe(23);
    });
});
