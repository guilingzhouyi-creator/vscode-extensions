/**
 * Module: CLI — Self-Audit Contracts & Scan Config Resolution
 * File Path: src/cli/self-audit-config.ts
 * Architecture Role: Declares the canonical self-audit report types and resolves scanner
 *   configuration and governance score extraction for `self-audit-report` and `run-self-audit`.
 * Dependencies & Triggers: Consumes `node:os`, `node:path`, `../api`, and `./self-audit-git`;
 *   imported by `self-audit-report`, `self-audit-dashboard`, and `run-self-audit`.
 * Responsibilities:
 *   1. Define `SelfAuditOptions`, `SelfAuditBaselineReport`, and context/summary interfaces;
 *   2. Resolve parallel worker count and scanner options via `resolveAuditScanConfig`;
 *   3. Extract and validate native governance scores via `extractGovernanceProjectScore`.
 * Exit Semantics & Design Rationale: Pure contracts and read-only option normalization without
 *   filesystem mutations.
 */

import * as os from 'node:os';
import * as path from 'node:path';
import type { AuditSnapshot, ScanOptions } from '../api';
import type { DebtLedgerResult, DebtTierCounts } from '../core/intelligence/elastic-debt-budget';
import type {
    HierarchicalGovernanceSummary,
    HierarchicalHotspotEntry,
    Issue,
    ScanReport,
} from '../core/types';
import { SELF_AUDIT_ROOT } from './self-audit-git';

const DIR_CACHE = '.auto-refactor-cache';
const DIR_SELF_AUDIT_CACHE = 'self-audit';
const INCLUDE_SRC_TS = 'src/**/*.ts';
const INCLUDE_SCRIPTS_TS = 'scripts/**/*.ts';
const PARSER_OXC = 'oxc';
const LOG_LEVEL_WARN = 'warn';
const DEFAULT_FALLBACK_CPUS = 4;
const MAX_PARALLEL_WORKERS = 16;

/** Polyglot generalization metric payload propagated from `QualityScoreBreakdown`. */
export type PolyglotSummaryValue =
    NonNullable<ScanReport['qualityScore']>['polyglotGeneralization'] | null;

/** Scanner options passed to `scan()`, extending `ScanOptions` with `persistGovernanceSnapshot`. */
export type AuditScanOptions = ScanOptions & {
    readonly persistGovernanceSnapshot?: boolean;
};

/** Options accepted by `runSelfAudit`. */
export interface SelfAuditOptions {
    readonly rootDir?: string;
    readonly persist?: boolean;
    readonly skipTrajectoryWrite?: boolean;
    readonly trajectoryDir?: string | null;
    readonly baselineOutput?: string;
    readonly aasOutput?: string;
    readonly scanOptions?: Partial<ScanOptions>;
    readonly scanRunner?: (scanConfig: ScanOptions) => Promise<ScanReport>;
    readonly sliceDeltaQ?: number;
    readonly check?: boolean;
}

/** Extracted hierarchical governance project score structure. */
export interface GovernanceProjectScore {
    readonly compositeScore: number;
    readonly grade: string;
    readonly eightPillars: HierarchicalGovernanceSummary['eightPillars'];
    readonly tenDimensions: HierarchicalGovernanceSummary['tenDimensions'];
    readonly effectiveCodeDensity: number;
    readonly densityTensorSummary?: HierarchicalGovernanceSummary['densityTensorSummary'];
    readonly domains: HierarchicalGovernanceSummary['domains'];
    readonly polyglotGeneralization?: PolyglotSummaryValue;
}

/** Trajectory summary section embedded in `SelfAuditBaselineReport`. */
export interface SelfAuditTrajectorySummary {
    readonly runEloc: {
        readonly processed: number;
        readonly unique: number;
        readonly changed: number;
        readonly semantic: number;
    };
    readonly lifetime: unknown;
    readonly lifetimeSummary?: unknown;
    readonly isFirstBaseline: boolean;
    readonly gateVerdict?: { readonly pass: boolean };
}

/** Complete baseline report written to `reports/self-audit-baseline.json`. */
export interface SelfAuditBaselineReport {
    readonly snapshotId: string;
    readonly timestamp: string;
    readonly cai: number | null;
    readonly autonomy: ScanReport['autonomy'] | null;
    readonly polyglotGeneralization: PolyglotSummaryValue;
    readonly versions: AuditSnapshot['versions'];
    readonly rulesDigest: string;
    readonly configDigest: string;
    readonly scope: {
        readonly root: string;
        readonly filesScanned: number;
        readonly durationMs: number;
    };
    readonly metrics: {
        readonly compositeScore: number;
        readonly grade: string;
        readonly autonomyRate: number | null;
        readonly sqale: {
            readonly tdr: number;
            readonly remediationMinutes: number;
            readonly grade: string;
        } | null;
        readonly polyglotGeneralization: PolyglotSummaryValue;
        readonly effectiveCodeDensity: number;
        readonly densityTensorSummary: HierarchicalGovernanceSummary['densityTensorSummary'] | null;
        readonly totalIssues: number;
        readonly suppressedIssues: number;
        readonly unsuppressedIssues: number;
        readonly bySeverity: ScanReport['summary']['bySeverity'];
        readonly byDebtTier: DebtTierCounts;
    };
    readonly eightPillars: {
        readonly pillars: HierarchicalGovernanceSummary['eightPillars']['pillars'];
        readonly compositeScore: number;
        readonly weights: HierarchicalGovernanceSummary['eightPillars']['weights'];
        readonly ceilingsApplied: HierarchicalGovernanceSummary['eightPillars']['ceilingsApplied'];
    };
    readonly tenDimensions: HierarchicalGovernanceSummary['tenDimensions'];
    readonly topHotspots: readonly HierarchicalHotspotEntry[];
    readonly technicalDebtLedger: {
        readonly summary: DebtTierCounts;
        readonly criticalItems: DebtLedgerResult['criticalItems'];
        readonly highItems: DebtLedgerResult['highItems'];
    };
    readonly hierarchicalBreakdown: {
        readonly domains: Array<{
            readonly domainName: string;
            readonly compositeScore: number;
            readonly pillars: HierarchicalGovernanceSummary['domains'][number]['pillars'];
            readonly moduleCount: number;
        }>;
    };
    readonly trajectory: {
        readonly runEloc: SelfAuditTrajectorySummary['runEloc'];
        readonly lifetime: unknown;
        readonly isFirstBaseline: boolean;
    };
}

/** Parameters required by `buildBaselineReport`. */
export interface BuildBaselineReportParams {
    readonly rootDir: string;
    readonly snapshot: AuditSnapshot;
    readonly projectScore: GovernanceProjectScore;
    readonly filesScanned: number;
    readonly durationMs: number;
    readonly issues: readonly Issue[];
    readonly scanReport: ScanReport;
    readonly debtByTier: DebtTierCounts;
    readonly criticalItems: DebtLedgerResult['criticalItems'];
    readonly highItems: DebtLedgerResult['highItems'];
    readonly topHotspots: readonly HierarchicalHotspotEntry[];
    readonly trajectoryRes: SelfAuditTrajectorySummary;
}

/** Audit execution state required when flushing baseline, AAS, and signature files. */
export interface SelfAuditPersistContext {
    readonly rootDir: string;
    readonly snapshot: AuditSnapshot;
    readonly scanReport: ScanReport;
    readonly issues: readonly Issue[];
    readonly scannedFilesList: Array<{ filePath: string; content: string }>;
    readonly trajectoryDir: string | null;
    readonly skipTrajectoryWrite: boolean;
}

/**
 * Resolves scanner options for self-audit runs, disabling snapshot persistence in check mode.
 *
 * @param options - Caller-supplied self-audit options.
 * @param rootDir - Workspace root directory.
 * @returns Configured `AuditScanOptions` object.
 */
export function resolveAuditScanConfig(
    options: SelfAuditOptions,
    rootDir: string = SELF_AUDIT_ROOT,
): AuditScanOptions {
    const cpus = os.cpus();
    const cpusLen = Array.isArray(cpus) ? cpus.length : DEFAULT_FALLBACK_CPUS;
    const workers = Math.max(1, Math.min(MAX_PARALLEL_WORKERS, cpusLen));
    return {
        root: rootDir,
        include: [INCLUDE_SRC_TS, INCLUDE_SCRIPTS_TS],
        parser: PARSER_OXC,
        workers,
        cache: true,
        cacheDir: path.join(rootDir, DIR_CACHE, DIR_SELF_AUDIT_CACHE),
        logLevel: LOG_LEVEL_WARN,
        persistGovernanceSnapshot:
            options.persist !== false && !options.skipTrajectoryWrite && !options.trajectoryDir,
        ...options.scanOptions,
    };
}

/**
 * Extracts and validates native eight-pillar governance fields from `ScanReport`.
 *
 * @param governance - Optional `scanReport.governance` payload.
 * @returns Normalized `GovernanceProjectScore`.
 */
export function extractGovernanceProjectScore(
    governance: HierarchicalGovernanceSummary | undefined,
): GovernanceProjectScore {
    if (!governance) {
        throw new Error('ScanReport is missing native governance breakdown.');
    }
    return {
        compositeScore: governance.hierarchicalCompositeScore,
        grade: governance.grade,
        eightPillars: governance.eightPillars,
        tenDimensions: governance.tenDimensions,
        effectiveCodeDensity: governance.effectiveCodeDensity,
        densityTensorSummary: governance.densityTensorSummary,
        domains: governance.domains,
    };
}
