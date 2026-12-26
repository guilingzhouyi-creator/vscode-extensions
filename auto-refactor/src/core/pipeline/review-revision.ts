/**
 * Module: Core Pipeline — Review Revision Recording
 * File Path: src/core/pipeline/review-revision.ts
 * Architecture Role: Records the audit result in review memory and trajectory.
 * Dependencies & Triggers: Content hashing, domain fingerprints and fix outcome tracking.
 * Responsibilities: Audited content and findings produce paired records sharing one revision ID.
 * Exit Semantics & Design Rationale: Appends trajectory anomaly kinds to the active audit.
 */

import { computeSha256Hex } from '../cache-key';
import { computeAstDigest, extractCodeDomains } from '../memory/domainFingerprint';
import { deriveResolvedRules, reconcileFixResults } from '../memory/fix-outcome-tracker';
import type { ReviewMemoryManager } from '../memory/reviewMemory';
import type { QualityScoreBreakdown } from '../scoring/scoringTypes';
import type { ChangeTrajectoryManager } from '../trajectory/changeTrajectory';
import type { FileRevision } from '../trajectory/types';
import { SEVERITY_ERROR, type Issue } from '../types';

/** Width of the content-derived revision ID. */
const REVISION_ID_LENGTH = 16;

/** Parameter context for persisting audit findings to review memory and trajectory. */
interface MemoryTrajectoryContext {
    readonly memory: ReviewMemoryManager;
    readonly trajectory: ChangeTrajectoryManager;
    readonly filePath: string;
    readonly newContent: string;
    readonly fileIssues: Issue[];
    readonly scoreBreakdown: QualityScoreBreakdown;
    readonly author: string;
    readonly activeAnalyzers: string[];
    readonly allAnomalies: string[];
}

/**
 * Persist audit findings to ReviewMemory and record trajectory revision.
 *
 * @param context - Parameter context for memory and trajectory recording.
 */
export function recordReviewRevision(context: MemoryTrajectoryContext): void {
    const {
        memory,
        trajectory,
        filePath,
        newContent,
        fileIssues,
        scoreBreakdown,
        author,
        activeAnalyzers,
        allAnomalies,
    } = context;

    const contentDigest = computeSha256Hex(newContent);
    const astDigest = computeAstDigest(undefined, newContent);
    const hasErrorIssue = fileIssues.some((issue) => issue.severity === SEVERITY_ERROR);
    const revisionId = contentDigest.slice(0, REVISION_ID_LENGTH);
    const existingRecord = memory.get(filePath);
    const auditedAt = Date.now();

    memory.put({
        filePath,
        fileHash: contentDigest,
        astDigest,
        codeDomains: extractCodeDomains(undefined, newContent),
        ruleHits: fileIssues.map((issue) => ({
            id: issue.id,
            analyzer: issue.analyzer,
            rule: issue.rule,
            severity: issue.severity,
            line: issue.location.start.line,
            message: issue.message,
        })),
        qualityScores: scoreBreakdown,
        lastAudited: auditedAt,
        revisionId,
        contextWindows: { imports: [], exports: [] },
        fixResults: reconcileFixResults(
            existingRecord?.fixResults,
            deriveResolvedRules(existingRecord, fileIssues, activeAnalyzers),
            revisionId,
            auditedAt,
            author,
        ),
        status: hasErrorIssue ? 'REJECTED' : 'APPROVED',
        activeAnalyzers,
        overallScore: scoreBreakdown.compositeScore,
    });

    const revision: FileRevision = {
        revisionId,
        timestamp: auditedAt,
        agentUid: author,
        fileHash: contentDigest,
        astDigest,
        qualityScore: scoreBreakdown,
        ruleHitIds: fileIssues.map((issue) => issue.id),
    };

    const comparison = trajectory.recordRevision(filePath, revision);
    if (comparison && comparison.anomalies.length > 0) {
        for (const anomaly of comparison.anomalies) {
            allAnomalies.push(anomaly.kind);
        }
    }
}
