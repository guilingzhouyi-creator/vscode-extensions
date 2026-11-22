/**
 * Module: Unit Tests — Git History Batch Mining & Inverted Index Equivalence
 * File Path: tests/unit/evolution/validate-batch-git-history.test.ts
 * Architecture Role: Verifies single-command batch git log parsing, batch cache lifecycle,
 *   100% profile parity between single-file and batch-preloaded mining, CodeEvolutionAnalyzer
 *   batch equivalence, non-existent file fallback, and cwd-relative vs repository-top precedence.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); imports
 *   `GitHistoryMiner` and `CodeEvolutionAnalyzer` from `src/core/evolution`.
 * Responsibilities:
 *   1. Assert in-memory commit parsing and repository preload / cache clear lifecycle;
 *   2. Assert exact profile equality between sequential and batch-preloaded git mining;
 *   3. Assert `CodeEvolutionAnalyzer.analyzeFilesBatch` produces identical scores to sequential;
 *   4. Assert zero-commit fallback for non-existent paths and cwd-relative alias precedence.
 * Exit Semantics & Design Rationale: Read-only git queries against the live package directory
 *   with zero repository writes.
 */

import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { CodeEvolutionAnalyzer, GitHistoryMiner } from '../../../src/core/evolution';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const PACKAGE_ROOT = path.resolve(TEST_DIR, '../../..');
const EQUIVALENCE_MAX_COMMITS = 2000;
const PACKAGE_MANIFEST = 'package.json';
const API_ENTRY = 'src/api.ts';

describe('Git History Batch Mining & Inverted Index Validation', () => {
    it('parses structured git log chunks and toggles batch cache cleanly', () => {
        const miner = new GitHistoryMiner();
        const mockOutput = [
            'c1\x1fAlice\x1f1700000000\x1ffix: resolve memory leak\x1e',
            'c2\x1fBob\x1f1700010000\x1ffeat: add feature\x1e',
            'c3\x1fAlice\x1f1700020000\x1frefactor: simplify logic\x1e',
        ].join('');

        const records = miner.parseGitLogOutput(mockOutput);
        expect(records).toHaveLength(3);

        miner.preloadRepository(PACKAGE_ROOT);
        expect(miner.hasBatchCache()).toBe(true);
        miner.clearCache();
        expect(miner.hasBatchCache()).toBe(false);
    });

    it('matches single-file mining profiles exactly when repository history is batch-preloaded', () => {
        const targetFiles = [
            PACKAGE_MANIFEST,
            API_ENTRY,
            'src/core/evolution/git-history-miner.ts',
        ];
        const minerSingle = new GitHistoryMiner({
            repoRoot: PACKAGE_ROOT,
            maxCommits: EQUIVALENCE_MAX_COMMITS,
        });
        const minerBatch = new GitHistoryMiner({
            repoRoot: PACKAGE_ROOT,
            maxCommits: EQUIVALENCE_MAX_COMMITS,
        });

        const singleProfiles = targetFiles.map((filePath) =>
            minerSingle.mineFileHistory(filePath, PACKAGE_ROOT),
        );
        minerBatch.preloadRepository(PACKAGE_ROOT, EQUIVALENCE_MAX_COMMITS);
        const batchProfiles = targetFiles.map((filePath) =>
            minerBatch.mineFileHistory(filePath, PACKAGE_ROOT),
        );

        for (let idx = 0; idx < targetFiles.length; idx += 1) {
            const singleProfile = singleProfiles[idx];
            const batchProfile = batchProfiles[idx];
            expect(batchProfile.isGitAvailable).toBe(singleProfile.isGitAvailable);
            expect(batchProfile.totalCommits).toBe(singleProfile.totalCommits);
            expect(batchProfile.bugFixCommits).toBe(singleProfile.bugFixCommits);
            expect(batchProfile.uniqueAuthorsCount).toBe(singleProfile.uniqueAuthorsCount);
            expect(batchProfile.lastModifiedTimestamp).toBe(singleProfile.lastModifiedTimestamp);
            expect(batchProfile.firstSeenTimestamp).toBe(singleProfile.firstSeenTimestamp);
        }
    });

    it('matches sequential CodeEvolutionAnalyzer metrics via analyzeFilesBatch', () => {
        const targetFiles = [PACKAGE_MANIFEST, API_ENTRY];
        const minerSeq = new GitHistoryMiner({
            repoRoot: PACKAGE_ROOT,
            maxCommits: EQUIVALENCE_MAX_COMMITS,
        });
        const minerBatch = new GitHistoryMiner({
            repoRoot: PACKAGE_ROOT,
            maxCommits: EQUIVALENCE_MAX_COMMITS,
        });
        const analyzerSequential = new CodeEvolutionAnalyzer(minerSeq);
        const analyzerBatch = new CodeEvolutionAnalyzer(minerBatch);
        minerBatch.preloadRepository(PACKAGE_ROOT, EQUIVALENCE_MAX_COMMITS);

        const seqMetrics = targetFiles.map((filePath) =>
            analyzerSequential.analyzeFile(filePath, PACKAGE_ROOT),
        );
        const batchMap = analyzerBatch.analyzeFilesBatch(targetFiles, PACKAGE_ROOT);
        expect(batchMap.size).toBe(targetFiles.length);

        for (let idx = 0; idx < targetFiles.length; idx += 1) {
            const seqMetric = seqMetrics[idx];
            const batchMetric = batchMap.get(targetFiles[idx]);
            expect(batchMetric).toBeDefined();
            expect(batchMetric?.vulnerabilityMultiplier).toBe(seqMetric.vulnerabilityMultiplier);
            expect(batchMetric?.bugProneScore).toBe(seqMetric.bugProneScore);
            expect(batchMetric?.authorEntropyScore).toBe(seqMetric.authorEntropyScore);
            expect(batchMetric?.decayScore).toBe(seqMetric.decayScore);
            expect(batchMetric?.debtVelocityScore).toBe(seqMetric.debtVelocityScore);
        }
    });

    it('returns a zero-commit fallback profile for non-existent paths in batch mode', () => {
        const miner = new GitHistoryMiner({ repoRoot: PACKAGE_ROOT, maxCommits: 20 });
        miner.preloadRepository(PACKAGE_ROOT);

        const profile = miner.mineFileHistory(
            'src/non-existent-sample-file-12345.ts',
            PACKAGE_ROOT,
        );
        expect(profile.totalCommits).toBe(0);
        expect(profile.bugFixCommits).toBe(0);
        expect(profile.uniqueAuthorsCount).toBe(0);
        expect(profile.isGitAvailable).toBe(miner.isGitRepository(PACKAGE_ROOT));
    });

    it('prioritizes cwd-relative spelling over repository-top basename aliases', () => {
        const miner = new GitHistoryMiner({
            repoRoot: PACKAGE_ROOT,
            maxCommits: EQUIVALENCE_MAX_COMMITS,
        });
        miner.preloadRepository(PACKAGE_ROOT, EQUIVALENCE_MAX_COMMITS);

        const localProfile = miner.mineFileHistory(PACKAGE_MANIFEST, PACKAGE_ROOT);
        const singleProfile = new GitHistoryMiner({
            repoRoot: PACKAGE_ROOT,
            maxCommits: EQUIVALENCE_MAX_COMMITS,
        }).mineFileHistory(PACKAGE_MANIFEST, PACKAGE_ROOT);

        expect(localProfile.totalCommits).toBe(singleProfile.totalCommits);
        expect(
            localProfile.filePath.replace(/\\/g, '/').endsWith('/auto-refactor/package.json'),
        ).toBe(true);

        const parentProfile = miner.mineFileHistory('../package.json', PACKAGE_ROOT);
        expect(
            parentProfile.filePath.replace(/\\/g, '/').endsWith('/vscode-extensions/package.json'),
        ).toBe(true);
        expect(parentProfile.totalCommits).not.toBe(localProfile.totalCommits);
    });
});
