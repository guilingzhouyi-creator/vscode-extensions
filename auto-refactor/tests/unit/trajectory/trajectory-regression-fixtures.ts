/**
 * Module: Test Fixtures — Trajectory Matching & Oscillation Sequences
 * File Path: tests/unit/trajectory/trajectory-regression-fixtures.ts
 * Architecture Role: Provides precondition matching snippets (CASE-14) and cyclic revision
 *     histories (CASE-15) while keeping `trajectory-learning-fixtures.ts` under the file
 *     size budget.
 * Dependencies & Triggers: Imported by `trajectory-recipe-extraction.test.ts` and
 *     `trajectory-scoring-regression.test.ts`.
 * Responsibilities: Supply deterministic GDScript candidate snippets and FileRevision fixtures.
 * Exit Semantics & Design Rationale: Pure immutable data builders with zero I/O.
 */

import type { QualityScoreBreakdown } from '../../../src/core/scoring/scoringTypes';
import type { FileRevision } from '../../../src/core/trajectory/types';

/** Build a partial QualityScoreBreakdown carrying the specified compositeScore. */
export function makeScore(compositeScore: number): QualityScoreBreakdown {
    return { compositeScore } as QualityScoreBreakdown;
}

interface RevisionSeed {
    revisionId: string;
    hashSuffix: string;
    timestamp: number;
    agentUid: string;
    compositeScore: number;
}

/** Build a deterministic FileRevision record for cyclic oscillation tests. */
function makeRevision(seed: RevisionSeed): FileRevision {
    return {
        revisionId: seed.revisionId,
        fileHash: `hash-${seed.hashSuffix}`,
        astDigest: `ast-${seed.hashSuffix}`,
        timestamp: seed.timestamp,
        agentUid: seed.agentUid,
        qualityScore: makeScore(seed.compositeScore),
        ruleHitIds: [],
    };
}

/** Candidate GDScript snippet used for object-pool precondition matching (CASE-14). */
export const CANDIDATE_POOL_CODE = [
    'func emit_sparks():',
    '    for i in range(10):',
    '        var s = Particle.new()',
    '        s.duplicate(true)',
    ...Array.from({ length: 11 }, (_, idx) => `// line ${idx + 5}`),
].join('\n');

/** Candidate GDScript snippet used for shim-elimination precondition matching (CASE-14). */
export const CANDIDATE_SHIM_CODE = [
    'func call_legacy():',
    '    var x = from_stat_mutation("a", "b", 1, 2.0, 3, {})',
    ...Array.from({ length: 4 }, (_, idx) => `// line ${idx + 3}`),
].join('\n');

/** Two-step flip-flop revision history for GOV-TRJ-001 detection (CASE-15). */
export const FLIP_FLOP_REVISIONS: FileRevision[] = [
    makeRevision({
        revisionId: 'rev-001',
        hashSuffix: 'aaa',
        timestamp: 1000,
        agentUid: 'agent-alice',
        compositeScore: 70,
    }),
    makeRevision({
        revisionId: 'rev-002',
        hashSuffix: 'bbb',
        timestamp: 2000,
        agentUid: 'agent-bob',
        compositeScore: 85,
    }),
    makeRevision({
        revisionId: 'rev-003',
        hashSuffix: 'aaa',
        timestamp: 3000,
        agentUid: 'agent-charlie',
        compositeScore: 68,
    }),
];

/** Three-step cyclic oscillation revision history (`A -> B -> C -> A`, CASE-15). */
export const MULTI_CYCLE_REVISIONS: FileRevision[] = [
    makeRevision({
        revisionId: 'rev-01',
        hashSuffix: 'alpha',
        timestamp: 1000,
        agentUid: 'agent-1',
        compositeScore: 75,
    }),
    makeRevision({
        revisionId: 'rev-02',
        hashSuffix: 'beta',
        timestamp: 2000,
        agentUid: 'agent-2',
        compositeScore: 78,
    }),
    makeRevision({
        revisionId: 'rev-03',
        hashSuffix: 'gamma',
        timestamp: 3000,
        agentUid: 'agent-3',
        compositeScore: 76,
    }),
    makeRevision({
        revisionId: 'rev-04',
        hashSuffix: 'alpha',
        timestamp: 4000,
        agentUid: 'agent-4',
        compositeScore: 74,
    }),
];
