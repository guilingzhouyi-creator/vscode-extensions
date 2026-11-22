/**
 * Module: Unit Tests — Topological Churn & Fan-in Multiplier Scoring
 * File Path: tests/unit/scoring/topological-churn-scoring.test.ts
 * Architecture Role: Verifies logarithmic fan-in centrality scaling, temporal churn amplification,
 *     dormant legacy `0.6x` relaxation, actionable refactor-guard proposals, and `QualityScorer`
 *     impact multiplier routing.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `TopologicalChurnEvaluator` and `QualityScorer`.
 * Responsibilities:
 *     1. Verify fan-in scaling (`1.0` leaf, `~3.77` at fanIn=15, `6.0` cap at hub);
 *     2. Verify active 30-day churn amplification and 200-day frozen legacy `0.6x` relaxation;
 *     3. Verify `high_centrality_refactor_guard` proposal and `QualityScorer` score amplification.
 * Exit Semantics & Design Rationale: Uses fixed timestamp literals (`1710000000 * 1000`); zero I/O.
 */

import { describe, expect, it } from 'vitest';
import { QualityScorer } from '../../../src/core/scoring/qualityScorer';
import { TopologicalChurnEvaluator } from '../../../src/core/scoring/topological-churn-evaluator';
import type { Issue } from '../../../src/core/types';

const FIXED_NOW_MS = 1710000000 * 1000;
const DAY_MS = 24 * 3600 * 1000;

describe('TopologicalChurnEvaluator fan-in scaling and temporal churn', () => {
    it('applies logarithmic fan-in scaling with 6.0 hub ceiling', () => {
        const evaluator = new TopologicalChurnEvaluator();

        const leaf = evaluator.evaluate('src/tools/helper.ts', 0);
        expect(leaf.fanInMultiplier).toBe(1.0);
        expect(leaf.impactMultiplier).toBe(1.0);

        const core = evaluator.evaluate('src/core/types.ts', 15);
        expect(core.fanInMultiplier).toBeGreaterThanOrEqual(3.7);
        expect(core.fanInMultiplier).toBeLessThanOrEqual(3.85);

        const hub = evaluator.evaluate('src/index.ts', 500);
        expect(hub.fanInMultiplier).toBe(6.0);
    });

    it('amplifies active-churn hotspots and relaxes dormant frozen legacy modules', () => {
        const evaluator = new TopologicalChurnEvaluator({ nowTimestamp: FIXED_NOW_MS });
        const activeCommits = Array.from({ length: 8 }, (_, idx) => ({
            hash: `c${idx}`,
            author: 'Dev',
            timestamp: FIXED_NOW_MS - (idx + 1) * DAY_MS,
            subject: `commit ${idx}`,
            isBugFix: false,
        }));

        const active = evaluator.evaluate('src/active-service.ts', 2, {
            filePath: 'src/active-service.ts',
            isGitAvailable: true,
            totalCommits: 8,
            bugFixCommits: 0,
            authorCommitCounts: { Dev: 8 },
            uniqueAuthorsCount: 1,
            firstSeenTimestamp: FIXED_NOW_MS - 30 * DAY_MS,
            lastModifiedTimestamp: FIXED_NOW_MS - DAY_MS,
            recentCommits: activeCommits,
        });
        expect(active.churnMultiplier).toBeGreaterThan(1.4);
        expect(active.impactMultiplier).toBeGreaterThan(active.fanInMultiplier);

        const oldTimestamp = FIXED_NOW_MS - 200 * DAY_MS;
        const frozen = evaluator.evaluate('src/legacy/compat.ts', 1, {
            filePath: 'src/legacy/compat.ts',
            isGitAvailable: true,
            totalCommits: 1,
            bugFixCommits: 0,
            authorCommitCounts: { OldDev: 1 },
            uniqueAuthorsCount: 1,
            firstSeenTimestamp: oldTimestamp,
            lastModifiedTimestamp: oldTimestamp,
            recentCommits: [
                {
                    hash: 'old',
                    author: 'OldDev',
                    timestamp: oldTimestamp,
                    subject: 'init',
                    isBugFix: false,
                },
            ],
        });
        expect(frozen.isFrozenLegacy).toBe(true);
        expect(frozen.churnMultiplier).toBe(0.6);
    });
});

describe('TopologicalChurnEvaluator actionable proposals and QualityScorer integration', () => {
    it('emits high_centrality_refactor_guard proposal and lowers hub score under multiplier', () => {
        const evaluator = new TopologicalChurnEvaluator({ nowTimestamp: FIXED_NOW_MS });
        const centralOutcome = evaluator.evaluate('src/core/central-bus.ts', 20, {
            filePath: 'src/core/central-bus.ts',
            isGitAvailable: true,
            totalCommits: 4,
            bugFixCommits: 0,
            authorCommitCounts: { Dev: 4 },
            uniqueAuthorsCount: 1,
            firstSeenTimestamp: FIXED_NOW_MS - 20 * DAY_MS,
            lastModifiedTimestamp: FIXED_NOW_MS - 2 * DAY_MS,
            recentCommits: [1, 2, 3, 4].map((step) => ({
                hash: `${step}`,
                author: 'Dev',
                timestamp: FIXED_NOW_MS - step * 1000,
                subject: 'update',
                isBugFix: false,
            })),
        });
        expect(centralOutcome.actionableProposal?.action).toBe('high_centrality_refactor_guard');

        const scorer = new QualityScorer();
        const issues: Issue[] = [
            {
                id: 'cycle:hub:1',
                rule: 'ARCH-CYCLE-001',
                analyzer: 'architecture',
                message: 'Cyclic dependency path detected',
                severity: 'error',
                detail: {},
                location: {
                    file: 'src/hub.ts',
                    start: { line: 1, column: 1 },
                    end: { line: 1, column: 1 },
                },
            },
        ];
        const baseline = scorer.evaluateFile('src/hub.ts', issues);
        const amplified = scorer.evaluateFile('src/hub.ts', issues, null, undefined, {
            impactMultiplier: 3.5,
        });
        expect(amplified.compositeScore).toBeLessThan(baseline.compositeScore);
    });
});
