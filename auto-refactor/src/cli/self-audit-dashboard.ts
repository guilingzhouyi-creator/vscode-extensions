/**
 * Module: CLI — Self-Audit Terminal Dashboard & Check-Mode Gates
 * File Path: src/cli/self-audit-dashboard.ts
 * Architecture Role: Formats the human-readable eight-pillar, ten-dimension, debt-ledger,
 *   and trajectory dashboard, and enforces `--check` regression gates against a prior baseline.
 * Dependencies & Triggers: Consumes `evaluateElasticDebtBudget` from `../api`, constants from
 *   `./self-audit-git`, and report types from `./self-audit-report`.
 * Responsibilities:
 *   1. Render progress bars, pillar radar, ten-dimensional indices, hotspots, and trajectory;
 *   2. Enforce composite score, ten-dimension, and elastic debt thresholds in `--check` mode;
 *   3. Return boolean pass/fail verdicts without calling `process.exit` inside helpers.
 * Exit Semantics & Design Rationale: Pure formatting and threshold evaluation; keeps stdout/stderr
 *   injectable so CLI regression checks can be unit tested deterministically in-process.
 */

import * as path from 'node:path';
import { evaluateElasticDebtBudget } from '../api';
import { BASELINE_OUTPUT, SELF_AUDIT_ROOT, type PreviousSelfAuditBaseline } from './self-audit-git';
import type { SelfAuditBaselineReport } from './self-audit-config';

const BANNER_DIVIDER = '================================================================';
const DEFAULT_MAX_SCORE = 100.0;
const DIGEST_REVISION_LENGTH = 8;
const PILLAR_LABEL_WIDTH = 16;
const DIMENSION_LABEL_WIDTH = 24;
const PROGRESS_BAR_SEGMENTS = 20;
const PROGRESS_BAR_MAX = 100;
const HOTSPOTS_DISPLAY_LIMIT = 5;
const MILLISECONDS_PER_SECOND = 1000;
const PERCENT_MULTIPLIER = 100;
const MINUTES_PER_HOUR = 60;
const COMPOSITE_REGRESSION_TOLERANCE = 0.05;
const DIMENSION_REGRESSION_TOLERANCE = 3.0;

/** Output callbacks used by dashboard rendering and `--check` gate verification. */
export interface AuditConsoleWriters {
    readonly stdout: (line: string) => void;
    readonly stderr: (line: string) => void;
}

/** Options controlling terminal dashboard rendering. */
export interface DashboardPrintOptions {
    readonly isCheckMode?: boolean;
    readonly baselinePath?: string;
    readonly rootDir?: string;
    readonly writers?: AuditConsoleWriters;
}

/** Default stdout/stderr writers backed by `process.stdout` and `process.stderr`. */
export const DEFAULT_AUDIT_WRITERS: AuditConsoleWriters = {
    stdout: (line: string) => {
        process.stdout.write(`${line}\n`);
    },
    stderr: (line: string) => {
        process.stderr.write(`${line}\n`);
    },
};

function formatProgressBar(
    metricScore: number,
    maxScore: number = PROGRESS_BAR_MAX,
    barWidth: number = PROGRESS_BAR_SEGMENTS,
): string {
    const safeScore = Math.min(Math.max(0, metricScore), maxScore);
    const barLen = Math.round((safeScore / maxScore) * barWidth);
    return '█'.repeat(barLen) + '░'.repeat(Math.max(0, barWidth - barLen));
}

function printPillarsRadar(
    pillars: Record<string, number> | undefined,
    stdout: (line: string) => void,
): void {
    if (!pillars) return;
    stdout('--- [Eight Strategic Pillars Health Radar] ---');
    for (const [pillarName, scoreValue] of Object.entries(pillars)) {
        const progressBar = formatProgressBar(scoreValue);
        const formattedPillarName = (
            pillarName.charAt(0).toUpperCase() + pillarName.slice(1)
        ).padEnd(PILLAR_LABEL_WIDTH, ' ');
        stdout(`  ${formattedPillarName} : [${progressBar}] ${scoreValue.toFixed(1)}`);
    }
}

function printMicroDimensions(
    dimensions: Record<string, number> | undefined,
    stdout: (line: string) => void,
): void {
    if (!dimensions) return;
    stdout('\n--- [Ten-Dimensional Micro-Quality Indices] ---');
    for (const [dimensionKey, scoreValue] of Object.entries(dimensions)) {
        const numericScore = typeof scoreValue === 'number' ? scoreValue : DEFAULT_MAX_SCORE;
        const progressBar = formatProgressBar(numericScore);
        const formattedDimensionName = dimensionKey.padEnd(DIMENSION_LABEL_WIDTH, ' ');
        stdout(`  ${formattedDimensionName} : [${progressBar}] ${numericScore.toFixed(1)}`);
    }
}

function printDebtHotspots(
    metrics: SelfAuditBaselineReport['metrics'],
    topHotspots: SelfAuditBaselineReport['topHotspots'],
    stdout: (line: string) => void,
): void {
    stdout('\n--- [Technical Debt Ledger Breakdown] ---');
    stdout(`  Critical Debt : ${metrics.byDebtTier.critical}`);
    stdout(`  High Debt     : ${metrics.byDebtTier.high}`);
    stdout(`  Medium Debt   : ${metrics.byDebtTier.medium}`);
    stdout(`  Low Debt      : ${metrics.byDebtTier.low}`);

    stdout('\n--- [Top 5 Technical Debt Hotspots for Self-Refactoring Refactoring] ---');
    for (const [index, hotspot] of topHotspots.slice(0, HOTSPOTS_DISPLAY_LIMIT).entries()) {
        stdout(
            `  ${index + 1}. ${hotspot.filePath} (${hotspot.totalIssues} issues, ` +
                `critical=${hotspot.criticalCount}, high=${hotspot.highCount}, ` +
                `score=${hotspot.compositeScore})`,
        );
    }
}

function printTrajectoryLedger(
    trajectory: SelfAuditBaselineReport['trajectory'],
    stdout: (line: string) => void,
): void {
    const lifetime = trajectory.lifetime as
        | {
              totalRuns: number;
              eloc: { processedTotal: number; uniqueTotal: number };
              gatePassRate: number;
          }
        | null
        | undefined;
    if (!lifetime) return;
    stdout('\n--- [Cumulative ELOC & Long-Term Trajectory Ledger] ---');
    stdout(`  Run Processed ELOC    : ${trajectory.runEloc.processed.toLocaleString()} lines`);
    stdout(`  Lifetime Total Runs   : ${lifetime.totalRuns}`);
    stdout(
        `  Lifetime Processed    : ${lifetime.eloc.processedTotal.toLocaleString()} lines (Additive Accumulation)`,
    );
    stdout(
        `  Lifetime Unique (AST) : ${lifetime.eloc.uniqueTotal.toLocaleString()} lines (Deduplicated Coverage)`,
    );
    stdout(`  Lifetime Gate Pass %  : ${lifetime.gatePassRate.toFixed(1)}%`);
}

function printHeaderMetrics(report: SelfAuditBaselineReport, stdout: (line: string) => void): void {
    const elapsedSec = (report.scope.durationMs / MILLISECONDS_PER_SECOND).toFixed(2);
    const shortDigest = report.rulesDigest.slice(0, DIGEST_REVISION_LENGTH);
    const densityPercent = report.metrics.effectiveCodeDensity * PERCENT_MULTIPLIER;
    stdout(`Snapshot ID    : ${report.snapshotId}`);
    stdout(`Engine Version : ${report.versions.engineVersion}`);
    stdout(`Rule Version   : ${report.versions.ruleVersion} (${shortDigest})`);
    stdout(`Files Scanned  : ${report.scope.filesScanned} files in ${elapsedSec}s`);
    stdout(`Total Issues   : ${report.metrics.totalIssues}`);
    stdout(
        `Composite Score: ${report.metrics.compositeScore} / 100.0 (Grade: ${report.metrics.grade})`,
    );
    stdout(`Code Density   : ${densityPercent.toFixed(1)}%`);
    if (report.metrics.sqale) {
        const sqaleSummary = report.metrics.sqale;
        const remediationHours = sqaleSummary.remediationMinutes / MINUTES_PER_HOUR;
        stdout(
            `SQALE TDR      : ${(sqaleSummary.tdr * PERCENT_MULTIPLIER).toFixed(1)}% [Grade: ${sqaleSummary.grade}] ` +
                `(Remediation: ${remediationHours.toFixed(1)}h / ${sqaleSummary.remediationMinutes}min)`,
        );
    }
    if (report.metrics.densityTensorSummary) {
        const tensor = report.metrics.densityTensorSummary;
        const tsprPct = (tensor.averageTspr * PERCENT_MULTIPLIER).toFixed(0);
        const porPct = (tensor.averagePor * PERCENT_MULTIPLIER).toFixed(0);
        const colPct = (tensor.averageColumnDensity * PERCENT_MULTIPLIER).toFixed(0);
        const mDist =
            tensor.averageMahalanobisDistance !== undefined
                ? ` | Mahalanobis: ${tensor.averageMahalanobisDistance.toFixed(2)}`
                : '';
        stdout(
            `5D Tensor      : TSPR ${tsprPct}% | POR ${porPct}% | ColDensity ${colPct}%${mDist}`,
        );
    }
}

/**
 * Prints the formatted self-audit executive dashboard to stdout.
 *
 * @param report - Generated baseline report.
 * @param options - Optional mode, output path, root, and console writer overrides.
 */
export function printTerminalDashboard(
    report: SelfAuditBaselineReport,
    options: DashboardPrintOptions = {},
): void {
    const isCheckMode = options.isCheckMode ?? false;
    const baselinePath = options.baselinePath ?? BASELINE_OUTPUT;
    const rootDir = options.rootDir ?? SELF_AUDIT_ROOT;
    const { stdout } = options.writers ?? DEFAULT_AUDIT_WRITERS;
    stdout(BANNER_DIVIDER);
    stdout('       AUTO-REFACTOR SYSTEM SELF-AUDIT BASELINE       ');
    stdout(`${BANNER_DIVIDER}\n`);
    printHeaderMetrics(report, stdout);
    stdout('');
    printPillarsRadar(report.eightPillars.pillars, stdout);
    printMicroDimensions(report.tenDimensions, stdout);
    printDebtHotspots(report.metrics, report.topHotspots, stdout);
    printTrajectoryLedger(report.trajectory, stdout);
    stdout(`\n${BANNER_DIVIDER}`);
    if (isCheckMode) {
        stdout('✔ Baseline Verified in Read-Only Mode (Zero Disk Mutation)');
    } else {
        stdout(`✔ Baseline Report Saved to: ${path.relative(rootDir, baselinePath)}`);
    }
    stdout(`${BANNER_DIVIDER}\n`);
}

function checkCompositeRegression(
    report: SelfAuditBaselineReport,
    prevBaseline: PreviousSelfAuditBaseline | null,
    stderr: (line: string) => void,
): boolean {
    const prevScore = prevBaseline?.metrics?.compositeScore;
    if (
        typeof prevScore === 'number' &&
        report.metrics.compositeScore < prevScore - COMPOSITE_REGRESSION_TOLERANCE
    ) {
        stderr(`❌ Quality regression: ${report.metrics.compositeScore} < baseline ${prevScore}`);
        return false;
    }
    return true;
}

function checkDimensionRegression(
    report: SelfAuditBaselineReport,
    prevBaseline: PreviousSelfAuditBaseline | null,
    stderr: (line: string) => void,
): boolean {
    if (!prevBaseline?.tenDimensions) return true;
    const currentDims = report.tenDimensions as Record<string, number>;
    for (const [dim, prevScore] of Object.entries(prevBaseline.tenDimensions)) {
        const currScore = currentDims[dim];
        if (
            typeof prevScore === 'number' &&
            typeof currScore === 'number' &&
            currScore < prevScore - DIMENSION_REGRESSION_TOLERANCE
        ) {
            stderr(
                `❌ Dimension regression in [${dim}]: ${currScore.toFixed(1)} < ${prevScore.toFixed(1)}`,
            );
            return false;
        }
    }
    return true;
}

function checkDebtBoundaries(
    report: SelfAuditBaselineReport,
    prevBaseline: PreviousSelfAuditBaseline | null,
    writers: AuditConsoleWriters,
): boolean {
    const tiers = report.metrics.byDebtTier;
    const evaluation = evaluateElasticDebtBudget(tiers, {
        totalFiles: report.scope.filesScanned,
        compositeScore: report.metrics.compositeScore,
        baselineDebt: prevBaseline?.metrics?.byDebtTier,
    });
    if (!evaluation.isWithinBudget) {
        const violations = evaluation.violations.map((entry) => entry.message).join('; ');
        writers.stderr(`❌ Technical debt breached elastic budget thresholds: ${violations}`);
        return false;
    }
    if (tiers.critical > 0 || tiers.high > 0) {
        writers.stdout(
            `ℹ️ [Debt Gate] Elastic allowance active: critical=${tiers.critical}/` +
                `${evaluation.dynamicLimits.critical}, high=${tiers.high}/` +
                `${evaluation.dynamicLimits.high} (verdict: ${evaluation.verdict})`,
        );
    }
    return true;
}

/**
 * Evaluates `--check` quality, dimension, and elastic debt regression gates.
 *
 * @param report - Current audit baseline report.
 * @param prevBaseline - Previously persisted baseline report, or `null` when absent.
 * @param writers - Output callbacks for pass/fail diagnostics.
 * @returns True when all regression checks pass; false on violation.
 */
export function verifyCliCheckMode(
    report: SelfAuditBaselineReport,
    prevBaseline: PreviousSelfAuditBaseline | null,
    writers: AuditConsoleWriters = DEFAULT_AUDIT_WRITERS,
): boolean {
    if (!checkCompositeRegression(report, prevBaseline, writers.stderr)) return false;
    if (!checkDimensionRegression(report, prevBaseline, writers.stderr)) return false;
    if (!checkDebtBoundaries(report, prevBaseline, writers)) return false;
    writers.stdout('✔ [Check] Self-audit baseline verification passed with zero disk mutation.');
    return true;
}
