/**
 * Module: Unit Test — Trajectory Governance Snapshot Diff & Timestamp Rollback
 * File Path: tests/unit/cli/trajectory-ledger-redact.test.ts
 * Architecture Role: Verifies exact behavior, single-inspection git reuse, and conservative
 *   unknown-field contracts for `src/cli/trajectory-ledger-redact.ts` against isolated
 *   temporary git repositories and legacy JS baseline parity.
 * Dependencies & Triggers: Vitest; imports `src/cli/trajectory-ledger-redact` and runs isolated
 *   `git init`/`commit` fixtures in `os.tmpdir()`.
 * Responsibilities:
 *   1. Verify `absent`, `timestamp-only`, `semantic`, and untracked/missing-HEAD fail-closed cases;
 *   2. Verify single-read/single-git-show execution and concurrent-writer abort guard on rollback;
 *   3. Verify conservative unknown-key handling, nested JSON key order, and malformed JSON exit 1.
 * Exit Semantics & Design Rationale: Cleans all temporary git repositories in `finally` blocks
 *   and isolates git environment from host global/system config and gpg signing.
 */

import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
    classifySnapshotDiff,
    collectSemanticDelta,
    describeClassification,
    KIND_ABSENT,
    KIND_SEMANTIC,
    KIND_TIMESTAMP_ONLY,
    revertTimestampOnly,
    runSelfTest,
    runTrajectoryRedactCli,
    SEMANTIC_KEYS,
    SNAPSHOT_RELATIVE_PATH,
    type SnapshotRecord,
} from '../../../src/cli/trajectory-ledger-redact';

const BASELINE_SNAPSHOT: SnapshotRecord = {
    version: '1.0',
    lastUpdated: '2026-11-20T06:20:35.925Z',
    projectProfile: 'standard',
    learnedWeights: { Ws: 0.468, Wd: 0.481, Wf: 0.051 },
    activeIncidents: 0,
    demotedRules: [],
    boostedPatterns: [],
    evolutionStepsCount: 1,
};

function runGitIsolated(cwd: string, emptyConfigPath: string, args: readonly string[]): string {
    const env: NodeJS.ProcessEnv = { ...process.env };
    for (const key of [
        'GIT_DIR',
        'GIT_WORK_TREE',
        'GIT_INDEX_FILE',
        'GIT_COMMON_DIR',
        'GIT_OBJECT_DIRECTORY',
        'GIT_ALTERNATE_OBJECT_DIRECTORIES',
        'GIT_PREFIX',
        'GIT_QUARANTINE_PATH',
    ]) {
        delete env[key];
    }
    env.GIT_TERMINAL_PROMPT = '0';
    env.GIT_CONFIG_NOSYSTEM = '1';
    env.GIT_CONFIG_GLOBAL = emptyConfigPath;
    return execFileSync('git', args, {
        cwd,
        encoding: 'utf8',
        env,
        stdio: ['ignore', 'pipe', 'pipe'],
    });
}

function createIsolatedGitRepo(committedSnapshot?: SnapshotRecord | null): string {
    const repoDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-redact-repo-'));
    const emptyConfigPath = path.join(repoDir, '.git-empty-config');
    fs.writeFileSync(emptyConfigPath, '', 'utf8');
    runGitIsolated(repoDir, emptyConfigPath, ['init']);
    runGitIsolated(repoDir, emptyConfigPath, ['config', 'user.name', 'Test User']);
    runGitIsolated(repoDir, emptyConfigPath, ['config', 'user.email', 'test@example.com']);
    runGitIsolated(repoDir, emptyConfigPath, ['config', 'commit.gpgsign', 'false']);

    if (committedSnapshot !== undefined && committedSnapshot !== null) {
        const snapshotPath = path.join(repoDir, SNAPSHOT_RELATIVE_PATH);
        fs.mkdirSync(path.dirname(snapshotPath), { recursive: true });
        fs.writeFileSync(snapshotPath, `${JSON.stringify(committedSnapshot, null, 2)}\n`, 'utf8');
        runGitIsolated(repoDir, emptyConfigPath, ['add', SNAPSHOT_RELATIVE_PATH]);
        runGitIsolated(repoDir, emptyConfigPath, [
            'commit',
            '-m',
            'chore: seed supervisor snapshot',
        ]);
    } else {
        const markerPath = path.join(repoDir, 'README.md');
        fs.writeFileSync(markerPath, 'seed\n', 'utf8');
        runGitIsolated(repoDir, emptyConfigPath, ['add', 'README.md']);
        runGitIsolated(repoDir, emptyConfigPath, ['commit', '-m', 'chore: initial commit']);
    }

    return repoDir;
}

describe('trajectory-ledger-redact TS implementation', () => {
    it('passes internal self-test and CLI --self-test contract', () => {
        expect(runSelfTest()).toBe(true);

        const out: string[] = [];
        const err: string[] = [];
        const code = runTrajectoryRedactCli(['--self-test'], {
            stdout: (line) => out.push(line),
            stderr: (line) => err.push(line),
        });
        expect(code).toBe(0);
        expect(err).toEqual([]);
        expect(out).toEqual(['✔ snapshot diff classifier self-test passed']);
    });

    it('classifies absent, unchanged, timestamp-only, and semantic diffs with single git read', () => {
        const repoDir = createIsolatedGitRepo(BASELINE_SNAPSHOT);
        try {
            const snapshotPath = path.join(repoDir, SNAPSHOT_RELATIVE_PATH);

            // 1. Unchanged vs HEAD -> absent
            expect(classifySnapshotDiff(repoDir)).toEqual({
                kind: KIND_ABSENT,
                changedKeys: [],
                exists: true,
            });

            // 2. Timestamp-only change without --revert-timestamp -> reports without claiming rollback
            const tsOnly = { ...BASELINE_SNAPSHOT, lastUpdated: '2026-11-21T00:00:00.000Z' };
            fs.writeFileSync(snapshotPath, `${JSON.stringify(tsOnly, null, 2)}\n`, 'utf8');
            const tsDiff = classifySnapshotDiff(repoDir);
            expect(tsDiff).toEqual({
                kind: KIND_TIMESTAMP_ONLY,
                changedKeys: [],
                exists: true,
            });
            expect(describeClassification(tsDiff)).toBe('治理快照仅时间戳变化');

            const classifyOnlyOut: string[] = [];
            expect(
                runTrajectoryRedactCli(['--root', repoDir], {
                    stdout: (line) => classifyOnlyOut.push(line),
                    stderr: () => {},
                }),
            ).toBe(0);
            expect(classifyOnlyOut).toEqual(['治理快照仅时间戳变化']);
            expect(
                (JSON.parse(fs.readFileSync(snapshotPath, 'utf8')) as SnapshotRecord).lastUpdated,
            ).toBe('2026-11-21T00:00:00.000Z');

            // 2b. With --revert-timestamp -> single HEAD read + atomic rollback restoring lastUpdated
            let headReads = 0;
            const out: string[] = [];
            const code = runTrajectoryRedactCli(['--revert-timestamp', '--root', repoDir], {
                stdout: (line) => out.push(line),
                stderr: () => {},
                readHeadRaw: () => {
                    headReads += 1;
                    return JSON.stringify(BASELINE_SNAPSHOT);
                },
            });
            expect(code).toBe(0);
            expect(headReads).toBe(1);
            expect(out).toEqual([
                '治理快照仅时间戳变化，已回滚',
                '✔ lastUpdated restored to the committed value',
            ]);
            const rawAfter = fs.readFileSync(snapshotPath, 'utf8');
            const restored = JSON.parse(rawAfter) as SnapshotRecord;
            expect(restored.lastUpdated).toBe(BASELINE_SNAPSHOT.lastUpdated);
            expect(Object.keys(restored)).toEqual(Object.keys(BASELINE_SNAPSHOT));

            // Concurrent modification between inspection and rollback aborts write and reports skip
            fs.writeFileSync(snapshotPath, `${JSON.stringify(tsOnly, null, 2)}\n`, 'utf8');
            const concurrentOut: string[] = [];
            const concurrentCode = runTrajectoryRedactCli(
                ['--revert-timestamp', '--root', repoDir],
                {
                    stdout: (line) => concurrentOut.push(line),
                    stderr: () => {},
                    readHeadRaw: () => {
                        fs.writeFileSync(
                            snapshotPath,
                            `${JSON.stringify({ ...tsOnly, activeIncidents: 9 }, null, 2)}\n`,
                            'utf8',
                        );
                        return JSON.stringify(BASELINE_SNAPSHOT);
                    },
                },
            );
            expect(concurrentCode).toBe(0);
            expect(concurrentOut).toEqual(['治理快照已变化，跳过时间戳回滚']);
            const afterConcurrent = JSON.parse(
                fs.readFileSync(snapshotPath, 'utf8'),
            ) as SnapshotRecord;
            expect(afterConcurrent.activeIncidents).toBe(9);

            // 3. Semantic change + timestamp change -> semantic, never rolled back
            const semanticDirty = {
                ...BASELINE_SNAPSHOT,
                lastUpdated: '2026-11-21T01:00:00.000Z',
                activeIncidents: 2,
            };
            fs.writeFileSync(snapshotPath, `${JSON.stringify(semanticDirty, null, 2)}\n`, 'utf8');
            const semanticDiff = classifySnapshotDiff(repoDir);
            expect(semanticDiff).toEqual({
                kind: KIND_SEMANTIC,
                changedKeys: ['activeIncidents'],
                exists: true,
            });
            expect(revertTimestampOnly(repoDir)).toBe(false);
            const afterBlocked = JSON.parse(
                fs.readFileSync(snapshotPath, 'utf8'),
            ) as SnapshotRecord;
            expect(afterBlocked.lastUpdated).toBe('2026-11-21T01:00:00.000Z');

            // 4. Missing file on disk -> absent
            fs.rmSync(snapshotPath);
            expect(classifySnapshotDiff(repoDir)).toEqual({
                kind: KIND_ABSENT,
                changedKeys: [],
                exists: false,
            });
            expect(describeClassification(classifySnapshotDiff(repoDir))).toBe('治理快照无变更');
        } finally {
            fs.rmSync(repoDir, { recursive: true, force: true });
        }
    });

    it('fails closed as semantic when HEAD snapshot is untracked or git history is unavailable', () => {
        const untrackedRepo = createIsolatedGitRepo(null);
        const nonGitDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-redact-nogit-'));
        try {
            for (const dir of [untrackedRepo, nonGitDir]) {
                const snapshotPath = path.join(dir, SNAPSHOT_RELATIVE_PATH);
                fs.mkdirSync(path.dirname(snapshotPath), { recursive: true });
                fs.writeFileSync(
                    snapshotPath,
                    `${JSON.stringify(BASELINE_SNAPSHOT, null, 2)}\n`,
                    'utf8',
                );

                const result = classifySnapshotDiff(dir);
                expect(result).toEqual({
                    kind: KIND_SEMANTIC,
                    changedKeys: [...SEMANTIC_KEYS],
                    exists: true,
                });
                expect(revertTimestampOnly(dir)).toBe(false);
                expect(fs.existsSync(snapshotPath)).toBe(true);
            }
        } finally {
            fs.rmSync(untrackedRepo, { recursive: true, force: true });
            fs.rmSync(nonGitDir, { recursive: true, force: true });
        }
    });

    it('locks unknown-field conservatism, nested JSON key order, and malformed/non-object errors', () => {
        const repoDir = createIsolatedGitRepo(BASELINE_SNAPSHOT);
        try {
            const snapshotPath = path.join(repoDir, SNAPSHOT_RELATIVE_PATH);

            // Edge 1: Top-level key reordering is ignored while known keys keep SEMANTIC_KEYS order
            const reorderedTop: SnapshotRecord = {
                evolutionStepsCount: BASELINE_SNAPSHOT.evolutionStepsCount,
                boostedPatterns: [],
                demotedRules: [],
                activeIncidents: 0,
                learnedWeights: BASELINE_SNAPSHOT.learnedWeights,
                projectProfile: 'standard',
                lastUpdated: BASELINE_SNAPSHOT.lastUpdated,
                version: '1.0',
            };
            expect(collectSemanticDelta(BASELINE_SNAPSHOT, reorderedTop)).toEqual([]);

            // Edge 2: Nested object key reordering triggers semantic diff under raw JSON.stringify
            const reorderedNested: SnapshotRecord = {
                ...BASELINE_SNAPSHOT,
                learnedWeights: { Wf: 0.051, Wd: 0.481, Ws: 0.468 },
            };
            expect(collectSemanticDelta(BASELINE_SNAPSHOT, reorderedNested)).toEqual([
                'learnedWeights',
            ]);

            // Edge 3: Unknown top-level fields conservatively mark semantic and block rollback
            const withUnknownAndTs = {
                ...BASELINE_SNAPSHOT,
                lastUpdated: '2026-11-21T09:00:00.000Z',
                customUnknownField: 'keep-me',
            };
            fs.writeFileSync(
                snapshotPath,
                `${JSON.stringify(withUnknownAndTs, null, 2)}\n`,
                'utf8',
            );
            expect(classifySnapshotDiff(repoDir)).toEqual({
                kind: KIND_SEMANTIC,
                changedKeys: ['customUnknownField'],
                exists: true,
            });
            expect(revertTimestampOnly(repoDir)).toBe(false);
            const afterUnknown = JSON.parse(
                fs.readFileSync(snapshotPath, 'utf8'),
            ) as SnapshotRecord;
            expect(afterUnknown.lastUpdated).toBe('2026-11-21T09:00:00.000Z');
            expect(afterUnknown.customUnknownField).toBe('keep-me');

            // Edge 4: Malformed JSON or non-object JSON exits 1 with stderr diagnostic
            for (const badContent of ['{ invalid json', '["not-an-object"]']) {
                fs.writeFileSync(snapshotPath, badContent, 'utf8');
                const err: string[] = [];
                const code = runTrajectoryRedactCli(['--revert-timestamp', '--root', repoDir], {
                    stdout: () => {},
                    stderr: (line) => err.push(line),
                });
                expect(code).toBe(1);
                expect(err[0]).toContain('✖ snapshot classification failed:');
            }
        } finally {
            fs.rmSync(repoDir, { recursive: true, force: true });
        }
    });
});
