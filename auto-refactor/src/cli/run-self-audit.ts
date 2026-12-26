/**
 * Module: CLI — Self-Audit Baseline Runner (Reviewer -> Reviewer)
 * File Path: src/cli/run-self-audit.ts
 * Architecture Role: Production-grade self-examination runner that scans `auto-refactor`
 *   with the native eight-pillar, ten-dimension governance model, records trajectory ELOC,
 *   and exports `self-audit-baseline.json` / `self-audit-baseline.aas.json`.
 * Dependencies & Triggers: Consumes `../api`, `self-audit-config`, `self-audit-git`,
 *   `self-audit-report`, and `self-audit-dashboard`; invoked via CLI or audit suites.
 * Responsibilities:
 *   1. Execute `runSelfAudit(options)` with isolated or canonical artifact paths;
 *   2. Record persistent or dry-run trajectory summaries while preserving mtimes under `--check`;
 *   3. Parse CLI mode flags (`--check`, `--dry-run`, `--verify`, `--update`, `--write`,
 *      `--reports-only`, `--root`) and return exit code 0 or 1.
 * Exit Semantics & Design Rationale: Exits 0 on pass and 1 on check-mode regression or scan
 *   failure; exports `runSelfAudit`, `classifyDebtTier`, `BASELINE_OUTPUT`, and
 *   `BASELINE_AAS_OUTPUT` for direct parity with legacy `scripts/run-self-audit.js`.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import {
    buildDebtLedger,
    classifyElasticDebtTier as classifyDebtTier,
    createAuditSnapshot,
    scan,
    type AuditSnapshot,
    type ScanReport,
} from '../api';
import {
    extractGovernanceProjectScore,
    resolveAuditScanConfig,
    type SelfAuditBaselineReport,
    type SelfAuditOptions,
} from './self-audit-config';
import {
    DEFAULT_AUDIT_WRITERS,
    printTerminalDashboard,
    verifyCliCheckMode,
    type AuditConsoleWriters,
} from './self-audit-dashboard';
import {
    BASELINE_AAS_OUTPUT,
    BASELINE_OUTPUT,
    SELF_AUDIT_ROOT,
    collectScannedFiles,
    readJsonFileIfExists,
    type PreviousSelfAuditBaseline,
} from './self-audit-git';
import { buildBaselineReport, writeAuditOutputs } from './self-audit-report';
import { recordRunToTrajectory } from './self-audit-trajectory';

const DIR_REPORTS = 'reports';
const DIR_TRAJECTORY = '.refactor-trajectory';
const FILE_BASELINE = 'self-audit-baseline.json';
const FILE_BASELINE_AAS = 'self-audit-baseline.aas.json';
const FLAG_CHECK = '--check';
const FLAG_DRY_RUN = '--dry-run';
const FLAG_VERIFY = '--verify';
const FLAG_UPDATE = '--update';
const FLAG_WRITE = '--write';
const FLAG_REPORTS_ONLY = '--reports-only';
const FLAG_ROOT = '--root';
const FLAG_BASELINE_OUT = '--baseline-out';
const FLAG_AAS_OUT = '--aas-out';

export { BASELINE_AAS_OUTPUT, BASELINE_OUTPUT, classifyDebtTier };
export type { SelfAuditBaselineReport, SelfAuditOptions };

/** Loads the canonical baseline for an audit's root, independent of its output overrides. */
function loadPreviousBaseline(rootDir: string): PreviousSelfAuditBaseline | null {
    return readJsonFileIfExists<PreviousSelfAuditBaseline>(
        path.join(rootDir, DIR_REPORTS, FILE_BASELINE),
    );
}

function resolveTargetTrajectoryDir(
    options: SelfAuditOptions,
    rootDir: string,
    persist: boolean,
    skipTrajectoryWrite: boolean,
): string | null {
    if (options.trajectoryDir !== undefined) return options.trajectoryDir;
    return persist && !skipTrajectoryWrite ? path.join(rootDir, DIR_TRAJECTORY) : null;
}

interface AuditExecutionScope {
    readonly rootDir: string;
    readonly persist: boolean;
    readonly skipTrajectoryWrite: boolean;
    readonly baselineOutputPath: string;
    readonly aasOutputPath: string;
    readonly trajectoryDir: string | null;
}

function resolveAuditExecutionScope(options: SelfAuditOptions): AuditExecutionScope {
    const rootDir = path.resolve(options.rootDir ?? SELF_AUDIT_ROOT);
    const persist = options.persist !== false;
    const skipTrajectoryWrite = Boolean(options.skipTrajectoryWrite);
    return {
        rootDir,
        persist,
        skipTrajectoryWrite,
        baselineOutputPath:
            options.baselineOutput ?? path.join(rootDir, DIR_REPORTS, FILE_BASELINE),
        aasOutputPath: options.aasOutput ?? path.join(rootDir, DIR_REPORTS, FILE_BASELINE_AAS),
        trajectoryDir: resolveTargetTrajectoryDir(options, rootDir, persist, skipTrajectoryWrite),
    };
}

interface FinalizeReportContext {
    readonly scope: AuditExecutionScope;
    readonly options: SelfAuditOptions;
    readonly startTime: number;
    readonly scanDurationMs: number;
    readonly snapshot: AuditSnapshot;
    readonly scanReport: ScanReport;
    readonly prevBaseline: PreviousSelfAuditBaseline | null;
}

async function finalizeSelfAuditReport(
    ctx: FinalizeReportContext,
): Promise<SelfAuditBaselineReport> {
    const issues = (Array.isArray(ctx.scanReport.issues) ? ctx.scanReport.issues : []).filter(
        (issue) => !issue.clusteredInto,
    );
    const { debtByTier, criticalItems, highItems } = buildDebtLedger(issues);
    const projectScore = extractGovernanceProjectScore(ctx.scanReport.governance);
    const scannedFilesList =
        ctx.scope.persist || Boolean(ctx.scope.trajectoryDir)
            ? collectScannedFiles(ctx.scanReport.fileMetrics, ctx.scope.rootDir)
            : [];
    const trajectoryRes = await recordRunToTrajectory({
        rootDir: ctx.scope.rootDir,
        snapshot: ctx.snapshot,
        projectScore,
        debtByTier,
        scannedFilesList,
        startTime: ctx.startTime,
        prevBaseline: ctx.prevBaseline,
        issues,
        trajectoryDir: ctx.scope.trajectoryDir,
        aasOutputPath: ctx.scope.aasOutputPath,
        persist: ctx.scope.persist && !ctx.scope.skipTrajectoryWrite,
        sliceDeltaQ: ctx.options.sliceDeltaQ,
    });
    const baselineReport = buildBaselineReport({
        rootDir: ctx.scope.rootDir,
        snapshot: ctx.snapshot,
        projectScore,
        filesScanned: ctx.scanReport.summary.filesScanned,
        durationMs: ctx.scanDurationMs,
        issues,
        scanReport: ctx.scanReport,
        debtByTier,
        criticalItems,
        highItems,
        topHotspots: ctx.scanReport.governance?.topHotspots ?? [],
        trajectoryRes,
    });
    if (ctx.scope.persist) {
        const persistCtx = {
            rootDir: ctx.scope.rootDir,
            snapshot: ctx.snapshot,
            scanReport: ctx.scanReport,
            issues,
            scannedFilesList,
            trajectoryDir: ctx.scope.trajectoryDir,
            skipTrajectoryWrite: ctx.scope.skipTrajectoryWrite,
        };
        const outOpts = {
            ...ctx.options,
            baselineOutput: ctx.scope.baselineOutputPath,
            aasOutput: ctx.scope.aasOutputPath,
        };
        writeAuditOutputs(persistCtx, baselineReport, outOpts);
    }
    return baselineReport;
}

/**
 * Runs the full self-audit pipeline over `auto-refactor` (or `options.rootDir`).
 *
 * Requires external synchronization when concurrent callers share target baseline paths.
 *
 * @param options - Optional execution, persistence, and destination overrides.
 * @returns Complete `SelfAuditBaselineReport` matching legacy `run-self-audit.js` schema.
 */
export async function runSelfAudit(
    options: SelfAuditOptions = {},
): Promise<SelfAuditBaselineReport> {
    const startTime = Date.now();
    const scope = resolveAuditExecutionScope(options);
    if (scope.persist) fs.mkdirSync(path.dirname(scope.baselineOutputPath), { recursive: true });

    const prevBaseline = loadPreviousBaseline(scope.rootDir);
    const snapshot = createAuditSnapshot();
    const executeScan = options.scanRunner ?? scan;
    const scanReport: ScanReport = await executeScan(
        resolveAuditScanConfig(options, scope.rootDir),
    );
    const scanDurationMs = Date.now() - startTime;
    return finalizeSelfAuditReport({
        scope,
        options,
        startTime,
        scanDurationMs,
        snapshot,
        scanReport,
        prevBaseline,
    });
}

function parsePathFlagOption(args: readonly string[], flagName: string): string | undefined {
    const prefix = `${flagName}=`;
    for (let i = 0; i < args.length; i++) {
        const token = args[i];
        if (token.startsWith(prefix) && token.length > prefix.length) {
            return path.resolve(token.slice(prefix.length));
        }
        if (token === flagName && args[i + 1]) {
            return path.resolve(args[i + 1]);
        }
    }
    return undefined;
}

function parseSelfAuditCliFlags(args: readonly string[], optionsOverride: SelfAuditOptions) {
    const isCheckMode =
        args.includes(FLAG_CHECK) || args.includes(FLAG_DRY_RUN) || args.includes(FLAG_VERIFY);
    const isUpdateMode = args.includes(FLAG_UPDATE) || args.includes(FLAG_WRITE);
    const isReportsOnly = args.includes(FLAG_REPORTS_ONLY);
    const rootDir =
        optionsOverride.rootDir ?? parsePathFlagOption(args, FLAG_ROOT) ?? SELF_AUDIT_ROOT;
    const baselineOutput =
        optionsOverride.baselineOutput ?? parsePathFlagOption(args, FLAG_BASELINE_OUT);
    const aasOutput = optionsOverride.aasOutput ?? parsePathFlagOption(args, FLAG_AAS_OUT);
    const baselinePath = path.join(rootDir, DIR_REPORTS, FILE_BASELINE);
    return {
        isCheckMode,
        isUpdateMode,
        isReportsOnly,
        rootDir,
        baselinePath,
        ...(baselineOutput ? { baselineOutput } : {}),
        ...(aasOutput ? { aasOutput } : {}),
    };
}

/**
 * Executes the self-audit CLI command in-process.
 *
 * Requires external synchronization when concurrent callers share target baseline paths.
 *
 * @param args - CLI tokens (`--check`, `--dry-run`, `--verify`, `--update`, `--write`,
 *   `--reports-only`, `--root`).
 * @param writers - Optional stdout/stderr callbacks for isolated testing.
 * @param optionsOverride - Optional test overrides merged into `runSelfAudit`.
 * @returns Exit code 0 on pass or 1 on regression/runtime failure.
 */
export async function runSelfAuditCli(
    args: readonly string[],
    writers: AuditConsoleWriters = DEFAULT_AUDIT_WRITERS,
    optionsOverride: SelfAuditOptions = {},
): Promise<number> {
    const flags = parseSelfAuditCliFlags(args, optionsOverride);
    try {
        const auditReport = await runSelfAudit({
            persist: flags.isUpdateMode || flags.isReportsOnly || !flags.isCheckMode,
            skipTrajectoryWrite: flags.isReportsOnly,
            check: flags.isCheckMode,
            rootDir: flags.rootDir,
            ...(flags.baselineOutput ? { baselineOutput: flags.baselineOutput } : {}),
            ...(flags.aasOutput ? { aasOutput: flags.aasOutput } : {}),
            ...optionsOverride,
        });
        printTerminalDashboard(auditReport, {
            isCheckMode: flags.isCheckMode,
            baselinePath: flags.baselinePath,
            rootDir: flags.rootDir,
            writers,
        });
        if (flags.isCheckMode) {
            const prevBaseline = loadPreviousBaseline(flags.rootDir);
            if (!verifyCliCheckMode(auditReport, prevBaseline, writers)) return 1;
        }
        return 0;
    } catch (error: unknown) {
        const message = error instanceof Error ? error.message : String(error);
        writers.stderr(`Self-audit execution failed: ${message}`);
        return 1;
    }
}

if (require.main === module) {
    runSelfAuditCli(process.argv.slice(2)).then(
        (exitCode) => process.exit(exitCode),
        (error: unknown) => {
            process.stderr.write(`Self-audit execution failed: ${String(error)}\n`);
            process.exit(1);
        },
    );
}
