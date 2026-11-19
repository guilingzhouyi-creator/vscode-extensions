/**
 * Module: Core Engine - Regression Trajectory Detector
 * File Path: src/core/trajectory/regression-trajectory-detector.ts
 * Architecture Role: Detects flip-flop revisions, cyclic oscillations, and re-emerged anti-patterns
 *   in code evolution trajectories; emits blocking governance rule GOV-TRJ-001.
 * Dependencies & Triggers: Consumes FileRevision and ChangeTrajectory from types; emits Issue from
 *   ../types; consumed by praxis/trajectoryLearningService and scanner pipelines.
 * Responsibilities: Track code revision histories, detect flip-flop modifications, identify
 *   re-introduced structural debt, and produce actionable governance issues.
 * Exit Semantics & Design Rationale: Deterministic analysis; never throws, handles empty or single
 *   revisions safely by returning empty issue collections.
 */

import type { Issue } from '../types';
import type { FileRevision, TrajectoryComparison } from './types';
import { scoreDelta } from '../scoring/scorer-formulas';
import { sha256Hex } from '../cache-key';

const QUALITY_COLLAPSE_THRESHOLD = -10.0;

/**
 * Detector that identifies regressive oscillation and anti-pattern re-emergence in trajectories.
 */
export class RegressionTrajectoryDetector {
    private static issueSeq = 1;

    /**
     * Builds a deterministic FileRevision record from raw file content.
     */
    public static createContentRevision(params: {
        revisionId: string;
        content: string;
        timestamp: number;
        agentUid?: string;
        compositeScore?: number;
        ruleHitIds?: string[];
    }): FileRevision {
        const digest = sha256Hex(params.content);
        const normalizedAst = sha256Hex(
            params.content
                .split('\n')
                .map((line) => line.trim())
                .filter((line) => line.length > 0 && !line.startsWith('//'))
                .join('\n'),
        );
        return {
            revisionId: params.revisionId,
            timestamp: params.timestamp,
            agentUid: params.agentUid ?? 'codemod-fix',
            fileHash: digest,
            astDigest: normalizedAst,
            qualityScore: {
                compositeScore: params.compositeScore ?? Number.NaN,
                indices: {} as FileRevision['qualityScore']['indices'],
            } as FileRevision['qualityScore'],
            ruleHitIds: params.ruleHitIds ?? [],
        };
    }
    /**
     * Inspect a sequence of revisions for cyclic regressions or flip-flop reversions.
     *
     * @param filePath - Target file path being tracked.
     * @param revisions - Chronological list of revisions for this file.
     * @returns Array of emitted Issue instances (e.g. GOV-TRJ-001).
     */
    public detectRegressions(filePath: string, revisions: FileRevision[]): Issue[] {
        if (!revisions || revisions.length < 2) {
            return [];
        }

        const issues: Issue[] = [];

        // Check for flip-flop mutations (A -> B -> A)
        const flipFlopIssue = this.checkFlipFlop(filePath, revisions);
        if (flipFlopIssue) {
            issues.push(flipFlopIssue);
        }

        // Check for severe quality collapse (score drop >= 10 points)
        const qualityCollapseIssue = this.checkQualityCollapse(filePath, revisions);
        if (qualityCollapseIssue) {
            issues.push(qualityCollapseIssue);
        }

        return issues;
    }

    /**
     * Inspect revision comparisons for re-introduced resolved issues or anti-patterns.
     *
     * @param comparison - Pairwise TrajectoryComparison data.
     * @returns Array of emitted Issue instances.
     */
    public detectReintroducedDebt(comparison: TrajectoryComparison): Issue[] {
        if (!comparison) {
            return [];
        }

        const issues: Issue[] = [];

        // If composite delta is heavily negative and new issues are present
        if (comparison.compositeDelta <= -10 || comparison.isLogicalRollback) {
            issues.push(
                this.createRegressionIssue(
                    comparison.filePath,
                    1,
                    `Logical rollback or heavy quality regression detected (Δ${comparison.compositeDelta.toFixed(2)}). ` +
                        `Trajectory broke evolutionary invariants.`,
                ),
            );
        }

        return issues;
    }

    /**
     * Default maximum lookback window depth for sliding-window cyclic oscillation detection.
     */
    public static readonly DEFAULT_LOOKBACK_WINDOW = 16;

    /**
     * Checks whether two revisions are identical in content or AST representation.
     */
    private isStateMatch(revA: FileRevision, revB: FileRevision): boolean {
        if (revA.fileHash && revB.fileHash && revA.fileHash === revB.fileHash) {
            return true;
        }
        return Boolean(revA.astDigest && revB.astDigest && revA.astDigest === revB.astDigest);
    }

    /**
     * Formats the cyclic regression description message.
     */
    private formatCycleDescription(
        candidate: FileRevision,
        current: FileRevision,
        step: number,
    ): string {
        const cyclePrefix =
            step === 2
                ? `Cyclic flip-flop detected between revision ${candidate.revisionId} and ${current.revisionId}.`
                : `Multi-step cyclic oscillation (cycle length: ${step}) detected between revision ${candidate.revisionId} and ${current.revisionId}.`;
        return `${cyclePrefix} Code modifications reverted to an earlier state after ${step} mutation steps without forward progress.`;
    }

    /**
     * Check for cyclic oscillation or flip-flop mutations where code reverts to an older state.
     *
     * @param filePath - Target file path being tracked.
     * @param revisions - Chronological list of revisions.
     * @param maxLookback - Maximum past steps to inspect in sliding window.
     * @returns Emitted Issue instance or undefined if no cycle exists.
     */
    public checkFlipFlop(
        filePath: string,
        revisions: FileRevision[],
        maxLookback: number = RegressionTrajectoryDetector.DEFAULT_LOOKBACK_WINDOW,
    ): Issue | undefined {
        const len = revisions.length;
        if (len < 3) {
            return undefined;
        }

        const current = revisions[len - 1];
        if (!current.fileHash && !current.astDigest) {
            return undefined;
        }

        const lookbackDepth = Math.min(len - 1, Math.max(2, maxLookback));

        // Scan backward from the latest revision to detect returns to prior states
        for (let step = 2; step <= lookbackDepth; step++) {
            const candidate = revisions[len - 1 - step];
            if (!candidate) continue;

            if (!this.isStateMatch(candidate, current)) continue;
            if (!this.hasIntermediateMutation(revisions, len - 1 - step, len - 1)) continue;

            const message = this.formatCycleDescription(candidate, current, step);
            return this.createRegressionIssue(filePath, 1, message);
        }

        return undefined;
    }

    /**
     * Asserts whether intermediate revisions differed from the terminal state.
     */
    private hasIntermediateMutation(
        revisions: FileRevision[],
        startIdx: number,
        endIdx: number,
    ): boolean {
        const targetHash = revisions[endIdx].fileHash;
        const targetDigest = revisions[endIdx].astDigest;

        for (let i = startIdx + 1; i < endIdx; i++) {
            const rev = revisions[i];
            if (rev.fileHash && rev.fileHash !== targetHash) {
                return true;
            }
            if (rev.astDigest && rev.astDigest !== targetDigest) {
                return true;
            }
        }
        return false;
    }

    /**
     * Check for significant quality score drops across consecutive revisions.
     */
    private checkQualityCollapse(filePath: string, revisions: FileRevision[]): Issue | undefined {
        const len = revisions.length;
        const current = revisions[len - 1];
        const previous = revisions[len - 2];

        if (!current.qualityScore || !previous.qualityScore) {
            return undefined;
        }

        // An unmeasured side makes `delta` NaN, and `NaN <= -12` is false, so a real
        // regression would pass unnoticed. Bail out instead of reporting nothing.
        const delta = scoreDelta(
            previous.qualityScore.compositeScore,
            current.qualityScore.compositeScore,
        );
        if (delta === null) {
            return undefined;
        }
        if (delta <= QUALITY_COLLAPSE_THRESHOLD) {
            return this.createRegressionIssue(
                filePath,
                1,
                `Severe quality regression detected (Score dropped from ${previous.qualityScore.compositeScore.toFixed(2)} ` +
                    `to ${current.qualityScore.compositeScore.toFixed(2)}, Δ${delta.toFixed(2)}).`,
            );
        }

        return undefined;
    }

    /**
     * Create a standard GOV-TRJ-001 Issue object.
     */
    private createRegressionIssue(filePath: string, line: number, message: string): Issue {
        const seqSuffix = String(RegressionTrajectoryDetector.issueSeq++).padStart(4, '0');
        return {
            id: `gov-trj-${Date.now()}-${seqSuffix}`,
            rule: 'GOV-TRJ-001',
            severity: 'error',
            analyzer: 'governance',
            message,
            location: {
                file: filePath,
                start: { line, column: 1 },
                end: { line, column: 1 },
            },
            detail: {
                category: 'governance',
                risk: 'Cyclic flip-flop or regressive mutation disrupts code stability and breaks evolutionary invariants.',
                rationale:
                    'Historical trajectories must progress monotonically towards improved quality.',
                fixable: false,
                targetLanguage: 'any',
            },
        };
    }
}

/** Global default singleton instance */
export const defaultRegressionTrajectoryDetector = new RegressionTrajectoryDetector();
