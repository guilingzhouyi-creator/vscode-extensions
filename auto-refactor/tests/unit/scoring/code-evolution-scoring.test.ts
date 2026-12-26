/**
 * Module: Unit Tests — Git History & Code Evolution Quality Model
 * File Path: tests/unit/scoring/code-evolution-scoring.test.ts
 * Architecture Role: Verifies git history mining, commit log parsing, author entropy,
 *   code decay, debt velocity, composite vulnerability multiplier V_evo(f), graceful
 *   non-git fallback, and QualityScorer deduction amplification.
 * Dependencies & Triggers: Vitest unit suite; consumes `GitHistoryMiner`,
 *   `CodeEvolutionAnalyzer`, and `QualityScorer`.
 * Responsibilities:
 *   1. Verify `GitHistoryMiner` log format parsing and bug-fix commit detection;
 *   2. Verify `CodeEvolutionAnalyzer` metrics: bug-prone quotient, Shannon entropy, decay, velocity;
 *   3. Verify graceful 1.0 fallback on non-git environment or empty histories;
 *   4. Verify `QualityScorer` deduction amplification under high vulnerability hotspots.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    CodeEvolutionAnalyzer,
    GitHistoryMiner,
    type GitCommitRecord,
    type GitFileHistoryProfile,
} from '../../../src/core/evolution';
import { QualityScorer } from '../../../src/core/scoring/qualityScorer';
import type { Issue } from '../../../src/core/types';

function makeCommit(
    hash: string,
    author: string,
    timestamp: number,
    subject: string,
    isBugFix: boolean,
): GitCommitRecord {
    return { hash, author, timestamp, subject, isBugFix };
}

describe('Git History & Code Evolution Quality Model', () => {
    it('parses git log separators and aggregates file commit profiles', () => {
        const miner = new GitHistoryMiner();
        const mockGitLogOutput = [
            'commit1\x1fAlice\x1f1700000000\x1ffix: resolve critical memory leak in worker pool\x1e',
            'commit2\x1fBob\x1f1700010000\x1ffeat: add new vector tokenizer\x1e',
            'commit3\x1fCharlie\x1f1700020000\x1fpatch: hotfix off-by-one boundary defect\x1e',
            'commit4\x1fAlice\x1f1700030000\x1frefactor: clean up internal types\x1e',
        ].join('');

        const records = miner.parseGitLogOutput(mockGitLogOutput);
        expect(records).toHaveLength(4);
        expect(records[0].author).toBe('Alice');
        expect(records[0].isBugFix).toBe(true);
        expect(records[1].isBugFix).toBe(false);
        expect(records[2].isBugFix).toBe(true);

        const profile = miner.aggregateCommitRecords('src/core/worker.ts', records);
        expect(profile.totalCommits).toBe(4);
        expect(profile.bugFixCommits).toBe(2);
        expect(profile.uniqueAuthorsCount).toBe(3);
        expect(profile.authorCommitCounts['Alice']).toBe(2);
        expect(profile.authorCommitCounts['Bob']).toBe(1);
        expect(profile.authorCommitCounts['Charlie']).toBe(1);
        expect(profile.firstSeenTimestamp).toBe(1700000000 * 1000);
        expect(profile.lastModifiedTimestamp).toBe(1700030000 * 1000);
    });

    it('identifies high-vulnerability defect hotspots and emits actionable proposals', () => {
        const now = 1710000000 * 1000;
        const recent = now - 2 * 24 * 3600 * 1000;
        const hotspotCommits: GitCommitRecord[] = [
            makeCommit('h1', 'Dev1', recent, 'fix: patch null pointer', true),
            makeCommit('h2', 'Dev2', recent - 1000, 'fix: resolve race condition', true),
            makeCommit('h3', 'Dev3', recent - 2000, 'fix: handle panic', true),
            makeCommit('h4', 'Dev4', recent - 3000, 'fix: patch memory corruption', true),
            makeCommit('h5', 'Dev1', recent - 4000, 'chore: bump deps', false),
            makeCommit('h6', 'Dev2', recent - 5000, 'fix: patch timeout error', true),
            makeCommit('h7', 'Dev3', recent - 6000, 'fix: hotfix crash on exit', true),
            makeCommit('h8', 'Dev4', recent - 7000, 'refactor: split helper', false),
            makeCommit('h9', 'Dev1', recent - 8000, 'fix: repair token parsing', true),
            makeCommit('h10', 'Dev2', recent - 9000, 'fix: patch edge case', true),
        ];

        const profile: GitFileHistoryProfile = {
            filePath: 'src/legacy/fragile-engine.ts',
            isGitAvailable: true,
            totalCommits: 10,
            bugFixCommits: 8,
            authorCommitCounts: { Dev1: 3, Dev2: 3, Dev3: 2, Dev4: 2 },
            uniqueAuthorsCount: 4,
            firstSeenTimestamp: recent - 10000,
            lastModifiedTimestamp: recent,
            recentCommits: hotspotCommits,
        };

        const analyzer = new CodeEvolutionAnalyzer(undefined, { nowTimestamp: now });
        const metrics = analyzer.evaluateProfile(profile);

        expect(metrics.vulnerabilityMultiplier).toBeGreaterThanOrEqual(1.6);
        expect(metrics.bugProneScore).toBe(0.8);
        expect(metrics.authorEntropyScore).toBeGreaterThan(0.8);
        expect(metrics.actionableProposal?.action).toBe('hotspot_refactor_recommended');
    });

    it('evaluates healthy modules, stale decay, and non-git 1.0 fallback', () => {
        const now = 1710000000 * 1000;
        const analyzer = new CodeEvolutionAnalyzer(undefined, { nowTimestamp: now });

        const healthyProfile: GitFileHistoryProfile = {
            filePath: 'src/core/stable-math.ts',
            isGitAvailable: true,
            totalCommits: 4,
            bugFixCommits: 2,
            authorCommitCounts: { Lead: 4 },
            uniqueAuthorsCount: 1,
            firstSeenTimestamp: now - 5000,
            lastModifiedTimestamp: now - 1000,
            recentCommits: [
                makeCommit('c1', 'Lead', now - 1000, 'feat: add performance benchmark', false),
                makeCommit('c2', 'Lead', now - 2000, 'docs: document public types', false),
                makeCommit('c3', 'Lead', now - 3000, 'fix: resolve initial startup bug', true),
                makeCommit('c4', 'Lead', now - 4000, 'fix: patch config loading', true),
            ],
        };

        const healthyMetrics = analyzer.evaluateProfile(healthyProfile);
        expect(healthyMetrics.authorEntropyScore).toBe(0.0);
        expect(healthyMetrics.debtVelocityScore).toBeGreaterThan(0);
        expect(healthyMetrics.vulnerabilityMultiplier).toBeLessThanOrEqual(1.25);

        const staleTimestamp = now - 250 * 24 * 3600 * 1000;
        const staleProfile: GitFileHistoryProfile = {
            filePath: 'src/legacy/old-util.ts',
            isGitAvailable: true,
            totalCommits: 2,
            bugFixCommits: 0,
            authorCommitCounts: { Dev: 2 },
            uniqueAuthorsCount: 1,
            firstSeenTimestamp: staleTimestamp - 1000,
            lastModifiedTimestamp: staleTimestamp,
            recentCommits: [
                makeCommit('s1', 'Dev', staleTimestamp, 'chore: initial import', false),
                makeCommit('s2', 'Dev', staleTimestamp - 1000, 'feat: stub methods', false),
            ],
        };
        expect(analyzer.evaluateProfile(staleProfile).decayScore).toBeGreaterThan(0.5);

        const nonGitProfile: GitFileHistoryProfile = {
            filePath: 'src/scratch.ts',
            isGitAvailable: false,
            totalCommits: 0,
            bugFixCommits: 0,
            authorCommitCounts: {},
            uniqueAuthorsCount: 0,
            firstSeenTimestamp: null,
            lastModifiedTimestamp: null,
            recentCommits: [],
        };
        const fallbackMetrics = analyzer.evaluateProfile(nonGitProfile);
        expect(fallbackMetrics.vulnerabilityMultiplier).toBe(1.0);
        expect(fallbackMetrics.isGitAvailable).toBe(false);
    });

    it('amplifies QualityScorer deductions when evolutionMultiplier is supplied', () => {
        const scorer = new QualityScorer();
        const mockIssues: Issue[] = [
            {
                id: 'security:SEC-SQL-001:src/model.ts:10',
                rule: 'SEC-SQL-001',
                analyzer: 'security',
                message: 'Unsanitized query detected',
                severity: 'error',
                location: {
                    file: 'src/model.ts',
                    start: { line: 10, column: 1 },
                    end: { line: 10, column: 20 },
                },
                detail: {},
            },
            {
                id: 'complexity:CPX-REC-001:src/model.ts:35',
                rule: 'CPX-REC-001',
                analyzer: 'complexity',
                message: 'Deep recursive cycle detected',
                severity: 'warning',
                location: {
                    file: 'src/model.ts',
                    start: { line: 35, column: 1 },
                    end: { line: 35, column: 15 },
                },
                detail: {},
            },
        ];

        const baselineScore = scorer.evaluateFile('src/model.ts', mockIssues);
        const amplifiedScore = scorer.evaluateFile('src/model.ts', mockIssues, null, undefined, {
            evolutionMultiplier: 1.8,
        });

        expect(amplifiedScore.compositeScore).toBeLessThan(baselineScore.compositeScore);
        expect(
            amplifiedScore.rationales.some((rationale) =>
                rationale.reason.includes('[Vulnerability x1.80]'),
            ),
        ).toBe(true);
    });
});
