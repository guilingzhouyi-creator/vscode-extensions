/**
 * Module: Core Engine — Agent Change Attribution Tracker
 * File Path: src/core/trajectory/agent-attribution.ts
 * Architecture Role: Aggregates atomic revision history and patch slices into per-agent
 *   attribution summaries, quantifying net quality impact and issue velocity.
 * Dependencies & Triggers: Consumes FileRevision and AgentPatchSlice from ./types.
 * Responsibilities: Track lines added/deleted, unique files touched, introduced vs resolved
 *   issues, net issue delta, and composite score deltas across multiple AI agents.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic calculations; returns empty
 *   attributions record when inputs are empty without throwing exceptions.
 */

import type { AgentAttribution, AgentPatchSlice, FileRevision } from './types';

/** Scale factor that rounds a score to the engine's two-decimal precision. */
const SCORE_ROUNDING_FACTOR = 100;

/** Internal mutable state tracker used during accumulation to avoid in-loop array lookups. */
interface MutableAttribution {
    attr: AgentAttribution;
    filesModifiedSet: Set<string>;
    introducedIssuesSet: Set<string>;
    resolvedIssuesSet: Set<string>;
    scores: number[];
}

/**
 * Rounds a score to the engine's two-decimal precision.
 *
 * @param value - Raw score.
 * @returns Score rounded to 0.01 precision.
 */
function roundToHundredths(value: number): number {
    return Math.round(value * SCORE_ROUNDING_FACTOR) / SCORE_ROUNDING_FACTOR;
}

/**
 * Creates an empty mutable attribution bucket for an agent.
 *
 * @param agentUid - Unique identifier of the agent.
 * @returns Initialized MutableAttribution instance.
 */
function createMutableAttribution(agentUid: string): MutableAttribution {
    return {
        attr: {
            agentUid,
            totalPatches: 0,
            filesModified: [],
            linesAdded: 0,
            linesDeleted: 0,
            introducedIssues: [],
            resolvedIssues: [],
            netIssueDelta: 0,
            averageQualityScore: null,
            scoreImpact: null,
        },
        filesModifiedSet: new Set<string>(),
        introducedIssuesSet: new Set<string>(),
        resolvedIssuesSet: new Set<string>(),
        scores: [],
    };
}

/**
 * Accumulates patch slice metrics into the agent's attribution bucket using O(1) set operations.
 *
 * @param mutable - Mutable attribution accumulator.
 * @param patch - Incoming atomic patch slice.
 */
function accumulatePatchMetrics(mutable: MutableAttribution, patch: AgentPatchSlice): void {
    const { attr, filesModifiedSet, introducedIssuesSet, scores } = mutable;
    attr.totalPatches += 1;
    filesModifiedSet.add(patch.filePath);
    attr.linesAdded += patch.addedLines;
    attr.linesDeleted += patch.deletedLines;

    if (patch.ruleHitIds) {
        for (const rule of patch.ruleHitIds) {
            introducedIssuesSet.add(rule);
        }
    }
    if (patch.compositeScore !== undefined) {
        scores.push(patch.compositeScore);
    }
}

/**
 * Finalizes composite scores and converts tracking sets into frozen result arrays.
 *
 * @param mutable - Mutable attribution accumulator.
 * @param baselineScore - Starting baseline quality score.
 * @returns Fully populated, immutable AgentAttribution record.
 */
function finalizeAttribution(
    mutable: MutableAttribution,
    baselineScore: number | null,
): AgentAttribution {
    const { attr, filesModifiedSet, introducedIssuesSet, resolvedIssuesSet, scores } = mutable;
    attr.filesModified = Array.from(filesModifiedSet);
    attr.introducedIssues = Array.from(introducedIssuesSet);
    attr.resolvedIssues = Array.from(resolvedIssuesSet);
    attr.netIssueDelta = attr.resolvedIssues.length - attr.introducedIssues.length;

    // One unmeasured revision would poison the whole sum, so only real measurements are
    // averaged. When none survive, the average stays null instead of claiming a clean score the
    // scans never produced.
    const measured = scores.filter((value) => Number.isFinite(value));
    if (measured.length > 0) {
        const sum = measured.reduce((acc, val) => acc + val, 0);
        attr.averageQualityScore = roundToHundredths(sum / measured.length);
        const lastScore = measured[measured.length - 1];
        if (baselineScore !== null && Number.isFinite(baselineScore)) {
            attr.scoreImpact = roundToHundredths(lastScore - baselineScore);
        }
    }
    return attr;
}

/**
 * Tracks and computes code change attributions for multiple agents.
 */
export class AgentAttributionTracker {
    /**
     * Aggregates attribution statistics from a chronological sequence of FileRevisions.
     *
     * @param filePath - Path of the file being tracked.
     * @param revisions - Chronological list of file revisions.
     * @returns Map of agent UID to calculated attribution metrics.
     */
    public computeFromRevisions(
        filePath: string,
        revisions: FileRevision[],
    ): Record<string, AgentAttribution> {
        const mutables: Record<string, MutableAttribution> = {};

        for (let i = 0; i < revisions.length; i++) {
            const rev = revisions[i];
            const uid = rev.agentUid;
            if (!mutables[uid]) {
                mutables[uid] = createMutableAttribution(uid);
            }
            const mutable = mutables[uid];
            mutable.attr.totalPatches += 1;
            mutable.filesModifiedSet.add(filePath);
            if (rev.diffSummary) {
                mutable.attr.linesAdded += rev.diffSummary.addedLines;
                mutable.attr.linesDeleted += rev.diffSummary.deletedLines;
            }
            // An unmeasured revision contributes no score rather than a substitute: pushing a
            // constant here would fabricate a measurement the scan never produced.
            const measuredScore = rev.qualityScore?.compositeScore;
            if (typeof measuredScore === 'number') {
                mutable.scores.push(measuredScore);
            }

            this.trackRevisionIssues(rev, i > 0 ? revisions[i - 1] : undefined, mutable);
        }

        const firstScore = revisions[0]?.qualityScore?.compositeScore;
        const baseline = typeof firstScore === 'number' ? firstScore : null;
        const attributions: Record<string, AgentAttribution> = {};
        for (const uid of Object.keys(mutables)) {
            attributions[uid] = finalizeAttribution(mutables[uid], baseline);
        }

        return attributions;
    }

    /**
     * Resolves newly introduced and resolved issues between consecutive revisions.
     *
     * @param current - Current file revision.
     * @param previous - Preceding file revision.
     * @param mutable - Mutable attribution accumulator.
     */
    private trackRevisionIssues(
        current: FileRevision,
        previous: FileRevision | undefined,
        mutable: MutableAttribution,
    ): void {
        const prevIssues = new Set(previous?.ruleHitIds || []);
        const currIssues = new Set(current.ruleHitIds || []);

        for (const rule of currIssues) {
            if (!prevIssues.has(rule)) {
                mutable.introducedIssuesSet.add(rule);
            }
        }
        for (const rule of prevIssues) {
            if (!currIssues.has(rule)) {
                mutable.resolvedIssuesSet.add(rule);
            }
        }
    }

    /**
     * Aggregates attribution statistics from an array of independent patch slices.
     *
     * @param patches - List of submitted agent patch slices.
     * @returns Map of agent UID to calculated attribution metrics.
     */
    public computeFromPatches(patches: AgentPatchSlice[]): Record<string, AgentAttribution> {
        const mutables: Record<string, MutableAttribution> = {};

        for (const patch of patches) {
            const uid = patch.agentUid;
            if (!mutables[uid]) {
                mutables[uid] = createMutableAttribution(uid);
            }
            accumulatePatchMetrics(mutables[uid], patch);
        }

        const attributions: Record<string, AgentAttribution> = {};
        for (const uid of Object.keys(mutables)) {
            // Patch slices carry no baseline, so score impact stays unmeasured rather than being
            // computed against an assumed clean starting score.
            attributions[uid] = finalizeAttribution(mutables[uid], null);
        }

        return attributions;
    }
}

/** Default singleton instance of AgentAttributionTracker */
export const defaultAgentAttributionTracker = new AgentAttributionTracker();
