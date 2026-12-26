/**
 * Module: CLI — Self-Audit Report Assembly & Artifact Persistence
 * File Path: src/cli/self-audit-report.ts
 * Architecture Role: Constructs the canonical `SelfAuditBaselineReport` and persists
 *   `self-audit-baseline.json`, `self-audit-baseline.aas.json`, and defect signatures.
 * Dependencies & Triggers: Consumes `../api`, `./self-audit-config`, `./self-audit-git`,
 *   `node:fs`, and `node:path`; orchestrated by `run-self-audit`.
 * Responsibilities:
 *   1. Assemble metrics summary and `SelfAuditBaselineReport` from scan findings;
 *   2. Build file content lookup for AAS v1.0 serialization;
 *   3. Write `self-audit-baseline.json`, `self-audit-baseline.aas.json`, and signatures.
 * Exit Semantics & Design Rationale: Pure transformation and explicit persistence; preserves
 *   zero-mutation semantics when callers omit `persist` or target isolated sandbox paths.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { serializeBaselineSignatures, toAasJson } from '../api';
import type { DebtTierCounts } from '../core/intelligence/elastic-debt-budget';
import type { Issue, ScanReport } from '../core/types';
import type {
    BuildBaselineReportParams,
    GovernanceProjectScore,
    SelfAuditBaselineReport,
    SelfAuditOptions,
    SelfAuditPersistContext,
} from './self-audit-config';
import { TRAJECTORY_DIR, writeBaselineSignatures } from './self-audit-git';

const ENCODING_UTF8 = 'utf8';
const DIR_REPORTS = 'reports';
const FILE_BASELINE = 'self-audit-baseline.json';
const FILE_BASELINE_AAS = 'self-audit-baseline.aas.json';
const DEBT_SAMPLE_LIMIT = 50;
const DIGEST_REVISION_LENGTH = 8;
const JSON_INDENT_SPACES = 2;

function buildMetricsSummary(
    projectScore: GovernanceProjectScore,
    scanReport: ScanReport,
    issues: readonly Issue[],
    debtByTier: DebtTierCounts,
): SelfAuditBaselineReport['metrics'] {
    const suppressedCount = scanReport.summary.suppressedCount ?? 0;
    const technicalDebt = scanReport.qualityScore?.technicalDebt;
    const sqale = technicalDebt
        ? {
              tdr: technicalDebt.technicalDebtRatio,
              remediationMinutes: technicalDebt.totalRemediationMinutes,
              grade: technicalDebt.sqaleGrade,
          }
        : null;
    const polyglot =
        scanReport.qualityScore?.polyglotGeneralization ??
        projectScore.polyglotGeneralization ??
        null;

    return {
        compositeScore: projectScore.compositeScore,
        grade: projectScore.grade,
        autonomyRate: scanReport.autonomy?.compositeAutonomyIndex ?? null,
        sqale,
        polyglotGeneralization: polyglot,
        effectiveCodeDensity: projectScore.effectiveCodeDensity,
        densityTensorSummary: projectScore.densityTensorSummary ?? null,
        totalIssues: issues.length,
        suppressedIssues: suppressedCount,
        unsuppressedIssues: issues.length - suppressedCount,
        bySeverity: scanReport.summary.bySeverity,
        byDebtTier: debtByTier,
    };
}

/**
 * Builds the canonical `SelfAuditBaselineReport` JSON structure.
 *
 * @param params - Collected scan, governance, debt, and trajectory results.
 * @returns Complete self-audit baseline report object.
 */
export function buildBaselineReport(params: BuildBaselineReportParams): SelfAuditBaselineReport {
    const polyglot =
        params.scanReport.qualityScore?.polyglotGeneralization ??
        params.projectScore.polyglotGeneralization ??
        null;
    return {
        snapshotId: params.snapshot.snapshotId,
        timestamp: new Date().toISOString(),
        cai: params.scanReport.autonomy?.compositeAutonomyIndex ?? null,
        autonomy: params.scanReport.autonomy ?? null,
        polyglotGeneralization: polyglot,
        versions: params.snapshot.versions,
        rulesDigest: params.snapshot.rulesDigest,
        configDigest: params.snapshot.configDigest,
        scope: {
            root: params.rootDir,
            filesScanned: params.filesScanned,
            durationMs: params.durationMs,
        },
        metrics: buildMetricsSummary(
            params.projectScore,
            params.scanReport,
            params.issues,
            params.debtByTier,
        ),
        eightPillars: {
            pillars: params.projectScore.eightPillars.pillars,
            compositeScore: params.projectScore.compositeScore,
            weights: params.projectScore.eightPillars.weights,
            ceilingsApplied: params.projectScore.eightPillars.ceilingsApplied,
        },
        tenDimensions: params.projectScore.tenDimensions,
        topHotspots: params.topHotspots,
        technicalDebtLedger: {
            summary: params.debtByTier,
            criticalItems: params.criticalItems.slice(0, DEBT_SAMPLE_LIMIT),
            highItems: params.highItems.slice(0, DEBT_SAMPLE_LIMIT),
        },
        hierarchicalBreakdown: {
            domains: params.projectScore.domains.map((domainEntry) => {
                const rawModules = (domainEntry as { readonly modules?: unknown[] }).modules;
                return {
                    domainName: domainEntry.domainName,
                    compositeScore: domainEntry.compositeScore,
                    pillars: domainEntry.pillars,
                    moduleCount:
                        typeof domainEntry.moduleCount === 'number'
                            ? domainEntry.moduleCount
                            : (rawModules?.length ?? 0),
                };
            }),
        },
        trajectory: {
            runEloc: params.trajectoryRes.runEloc,
            lifetime: params.trajectoryRes.lifetimeSummary ?? params.trajectoryRes.lifetime,
            isFirstBaseline: params.trajectoryRes.isFirstBaseline,
        },
    };
}

function buildFileContentLookup(
    scannedFilesList: ReadonlyArray<{ filePath: string; content: string }>,
    rootDir: string,
): Map<string, string> {
    const fileContentMap = new Map<string, string>();
    for (const entry of scannedFilesList) {
        if (!entry.filePath || typeof entry.content !== 'string') continue;
        const rawNormalized = entry.filePath.replace(/\\/g, '/');
        fileContentMap.set(rawNormalized, entry.content);
        const relPath = path.isAbsolute(entry.filePath)
            ? path.relative(rootDir, entry.filePath).replace(/\\/g, '/')
            : rawNormalized;
        fileContentMap.set(relPath, entry.content);
    }
    return fileContentMap;
}

/**
 * Writes `self-audit-baseline.json`, `self-audit-baseline.aas.json`, and baseline signatures.
 *
 * @param auditContext - Execution context holding scan findings and paths.
 * @param baselineReport - Generated baseline report.
 * @param options - Optional destination overrides.
 */
export function writeAuditOutputs(
    auditContext: SelfAuditPersistContext,
    baselineReport: SelfAuditBaselineReport,
    options: SelfAuditOptions = {},
): void {
    const baselineOutput =
        options.baselineOutput ?? path.join(auditContext.rootDir, DIR_REPORTS, FILE_BASELINE);
    const aasOutput =
        options.aasOutput ?? path.join(auditContext.rootDir, DIR_REPORTS, FILE_BASELINE_AAS);
    const trajectoryDir = auditContext.trajectoryDir ?? TRAJECTORY_DIR;

    fs.mkdirSync(path.dirname(baselineOutput), { recursive: true });
    fs.writeFileSync(
        baselineOutput,
        `${JSON.stringify(baselineReport, null, JSON_INDENT_SPACES)}\n`,
        ENCODING_UTF8,
    );

    const fileContentMap = buildFileContentLookup(
        auditContext.scannedFilesList,
        auditContext.rootDir,
    );
    const aasContent = toAasJson(auditContext.scanReport, {
        baseDir: auditContext.rootDir,
        includeDimensionDetails: true,
        fileReader: (relativeFilePath: string) =>
            fileContentMap.get(String(relativeFilePath).replace(/\\/g, '/')),
    });
    fs.mkdirSync(path.dirname(aasOutput), { recursive: true });
    fs.writeFileSync(aasOutput, `${aasContent}\n`, ENCODING_UTF8);

    if (!auditContext.skipTrajectoryWrite) {
        const newSignaturesMap = serializeBaselineSignatures(auditContext.issues);
        const rev = auditContext.snapshot.rulesDigest.slice(0, DIGEST_REVISION_LENGTH);
        writeBaselineSignatures(newSignaturesMap, rev, trajectoryDir);
    }
}
