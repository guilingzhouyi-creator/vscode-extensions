/**
 * Module: Core Engine — Cross-Version Change Trajectory & Anomaly Detection Messages
 * File Path: src/core/messages/trajectory.ts
 * Architecture Role: Formatter catalog applied at report-assembly time; converts computed diff
 *   facts into the English anomaly, label and summary lines of a revision comparison
 * Dependencies & Triggers: Imports nothing, is re-exported by src/core/messages/index.ts, and is
 *   consumed by src/core/trajectory/anomaly-detector.ts whenever a current revision is compared
 *   with historical revisions from version diffs or agent runs
 * Responsibilities: Format logical rollback, composite and per-dimension quality regression, style
 *   drift, reintroduced issue and recurring conflicting-modification anomalies; expose the new and
 *   resolved issue labels plus rollback/improved/regressed summary lines
 * Exit Semantics & Design Rationale: Pure synchronous formatters frozen with `as const`; each
 *   string derives only from its arguments, so trajectory output is deterministic and
 *   snapshot-friendly while callers remain responsible for semantically valid identifiers
 */

/** Formatter catalog producing deterministic trajectory anomaly and summary messages. */
export const TrajectoryMessages = {
    LOGICAL_ROLLBACK: (revisionId: string, agentUid: string) =>
        `Code content is semantically identical to past revision ${revisionId} (Agent: ${agentUid}); confirmed logical rollback and code restoration`,

    COMPOSITE_QUALITY_REGRESSION: (dropPoints: number, agentUid: string) =>
        `Overall quality index suffered severe regression: dropped by ${dropPoints} points (introduced by Agent: ${agentUid})`,

    DIMENSION_QUALITY_REGRESSION: (dimension: string, dropPoints: number) =>
        `Quality regression in dimension [${dimension}]: dropped by ${dropPoints} points`,

    STYLE_DRIFT: (fromAgent: string, toAgent: string) =>
        `Detected standardization or comment style drift between different Agents (${fromAgent} -> ${toAgent})`,

    REINTRODUCED_ISSUE: (issueId: string, originRevision: string) =>
        `Historically resolved violation was reintroduced: ${issueId} (previously observed in revision ${originRevision})`,

    RECURRING_CONFLICTING_MODS: (domains: string[]) =>
        `Multiple Agents repeatedly modified the same code domains (${domains.join(', ')}), indicating potential conflicting design approaches`,

    NEW_ISSUE_LABEL: 'New violation introduced',
    RESOLVED_ISSUE_LABEL: 'Violation resolved',

    SUMMARY_ROLLBACK: (revisionId: string) =>
        `Logical rollback to historical revision ${revisionId}`,
    SUMMARY_IMPROVED: (delta: number) => `Code quality stable or improved (+${delta} pts)`,
    SUMMARY_REGRESSED: (delta: number) => `Code quality degraded (${delta} pts)`,
} as const;
