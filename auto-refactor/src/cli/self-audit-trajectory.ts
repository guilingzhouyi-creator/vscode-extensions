/**
 * Module: CLI — Self-Audit Trajectory Ledger Recording
 * File Path: src/cli/self-audit-trajectory.ts
 * Architecture Role: Computes structural debt deltas and records self-audit ELOC and
 *   ten-dimensional quality trajectories into `.refactor-trajectory`.
 * Dependencies & Triggers: Consumes `../api`, `./self-audit-config`, `./self-audit-git`,
 *   `node:path`; called by `run-self-audit`.
 * Responsibilities:
 *   1. Return zero-mutation trajectory summaries when `--check` mode disables persistence;
 *   2. Compute structural debt delta against prior `baseline-signatures.json` / AAS reports;
 *   3. Record persistent `AuditRunOptions` into `TrajectoryAccumulator`.
 * Exit Semantics & Design Rationale: Isolates `TrajectoryAccumulator` and debt-delta I/O so
 *   report serialization stays decoupled and well within single-file ELOC budgets.
 */

import * as path from 'node:path';
import {
    ALL_QUALITY_DIMENSIONS,
    TrajectoryAccumulator,
    calculateStructuralDebtDelta,
    type AuditSnapshot,
    type ElocCounters,
} from '../api';
import type { DebtTierCounts } from '../core/intelligence/elastic-debt-budget';
import type { Issue } from '../core/types';
import type { GovernanceProjectScore, SelfAuditTrajectorySummary } from './self-audit-config';
import {
    estimateChangedEloc,
    getGitRevision,
    readExistingBaselineSignatures,
    type PreviousSelfAuditBaseline,
} from './self-audit-git';

const DIR_TRAJECTORY = '.refactor-trajectory';
const FILE_BASELINE_SIGNATURES = 'baseline-signatures.json';
const MODULE_NAME_AUTO_CORE = 'auto-refactor-core';
const AGENT_NAME_SELF_AUDIT = 'self-audit-engine';
const DEFAULT_MAX_SCORE = 100.0;
const DIGEST_REVISION_LENGTH = 8;

/** Parameters passed to `recordRunToTrajectory`. */
export interface TrajectoryRecordParams {
    readonly rootDir: string;
    readonly snapshot: AuditSnapshot;
    readonly projectScore: GovernanceProjectScore;
    readonly debtByTier: DebtTierCounts;
    readonly scannedFilesList: Array<{ filePath: string; content: string }>;
    readonly startTime: number;
    readonly prevBaseline: PreviousSelfAuditBaseline | null;
    readonly issues: readonly Issue[];
    readonly trajectoryDir: string | null;
    readonly aasOutputPath: string;
    readonly persist: boolean;
    readonly sliceDeltaQ?: number;
}

function buildDryRunTrajectorySummary(
    diffCounters: Partial<ElocCounters> | undefined,
    prevBaseline: PreviousSelfAuditBaseline | null,
): SelfAuditTrajectorySummary {
    const prevLifetime = prevBaseline?.trajectory?.lifetime ?? null;
    return {
        runEloc: {
            processed: diffCounters?.processed ?? 0,
            unique: diffCounters?.unique ?? 0,
            changed: diffCounters?.changed ?? 0,
            semantic: diffCounters?.semantic ?? 0,
        },
        lifetime: prevLifetime,
        lifetimeSummary: prevLifetime,
        isFirstBaseline: Boolean(prevBaseline?.trajectory?.isFirstBaseline),
        gateVerdict: { pass: true },
    };
}

/**
 * Records an audit run into `.refactor-trajectory` or returns a zero-mutation summary.
 *
 * Requires external synchronization when concurrent callers write to the same `trajectoryDir`.
 *
 * @param params - Audit metrics, scanned file contents, and persistence flags.
 * @returns Recorded or dry-run `SelfAuditTrajectorySummary`.
 */
export async function recordRunToTrajectory(
    params: TrajectoryRecordParams,
): Promise<SelfAuditTrajectorySummary> {
    const diffCounters = estimateChangedEloc(params.rootDir);
    if (!params.persist && !params.trajectoryDir) {
        return buildDryRunTrajectorySummary(diffCounters, params.prevBaseline);
    }

    const trajectoryDir = params.trajectoryDir ?? path.join(params.rootDir, DIR_TRAJECTORY);
    const trajectoryAccumulator = new TrajectoryAccumulator(trajectoryDir, params.rootDir);
    const scoreVector = ALL_QUALITY_DIMENSIONS.map(
        (dim) => params.projectScore.tenDimensions[dim] ?? DEFAULT_MAX_SCORE,
    );
    const prevFilesMap = readExistingBaselineSignatures(
        path.join(trajectoryDir, FILE_BASELINE_SIGNATURES),
        params.aasOutputPath,
    );
    const debtDelta = calculateStructuralDebtDelta({
        prevFilesMap,
        currentIssues: [...params.issues],
        currentDebtByTier: params.debtByTier,
        prevBaseline: params.prevBaseline ?? undefined,
    });
    const beforeScore =
        params.prevBaseline?.metrics?.compositeScore ?? params.projectScore.compositeScore;
    const ruleSig = params.snapshot.rulesDigest.slice(0, DIGEST_REVISION_LENGTH);
    const revision = getGitRevision(params.rootDir) ?? ruleSig;

    const auditRunResult = await trajectoryAccumulator.recordAuditRun({
        runId: `run-${params.snapshot.snapshotId}`,
        revision,
        sig: ruleSig,
        module: MODULE_NAME_AUTO_CORE,
        agent: AGENT_NAME_SELF_AUDIT,
        timestamp: params.startTime,
        scannedFiles: params.scannedFilesList,
        beforeScore,
        afterScore: params.projectScore.compositeScore,
        scoreVector,
        addedDebtPoints: debtDelta.addedDebtPoints,
        resolvedDebtPoints: debtDelta.resolvedDebtPoints,
        regressionFindingsCount: debtDelta.regressionFindingsCount,
        diffCounters,
        sliceDeltaQ: params.sliceDeltaQ,
    });

    return {
        runEloc: auditRunResult.runEloc,
        lifetime: auditRunResult.lifetimeSummary,
        lifetimeSummary: auditRunResult.lifetimeSummary,
        isFirstBaseline: auditRunResult.isFirstBaseline,
    };
}
