/**
 * Module: Unit Test — Immutable Snapshot Validation & Client Fallback
 * File Path: tests/unit/daemon/snapshot-scan.test.ts
 * Architecture Role: Verify `handleSnapshotScan` telemetry generation, fail-closed validation,
 *   and disconnected fallback contracts for `trySnapshotScan` / `trySliceAudit`.
 * Dependencies & Triggers: Vitest, DaemonClient, handleSnapshotScan, trySnapshotScan, trySliceAudit.
 * Responsibilities: Prove snapshot scans compute full 10D/SQALE/ADR-Q/AAS payloads without
 *   reading disk trees and fail closed on missing/invalid archetype, bad paths, or SHA mismatches.
 * Exit Semantics & Design Rationale: Deterministic unit tests without child processes.
 */
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { createRequire } from 'node:module';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type * as DaemonIndexModule from '../../../src/daemon/index';

const REQUIRE_DAEMON = createRequire(import.meta.url);
const {
    DaemonClient,
    handleSnapshotScan,
    trySliceAudit,
    trySnapshotScan,
} = REQUIRE_DAEMON('../../../dist/daemon/index.js') as typeof DaemonIndexModule;

describe('Daemon immutable snapshot validation & client fallback', () => {
    let scratchRoot: string;

    beforeEach(() => {
        scratchRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-snap-valid-'));
    });

    afterEach(() => {
        vi.restoreAllMocks();
        fs.rmSync(scratchRoot, { recursive: true, force: true });
    });

    it('binds nested paths and modes to the Git tree object identity', async () => {
        const cleanEnv: NodeJS.ProcessEnv = { ...process.env };
        for (const key of [
            'GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE', 'GIT_COMMON_DIR',
            'GIT_OBJECT_DIRECTORY', 'GIT_ALTERNATE_OBJECT_DIRECTORIES',
            'GIT_PREFIX', 'GIT_QUARANTINE_PATH',
        ]) {
            delete cleanEnv[key];
        }
        const git = (args: string[], input?: string): string => execFileSync('git', args, {
            cwd: scratchRoot, input, encoding: 'utf8', env: cleanEnv,
        }).trim();
        git(['init', '--quiet', '--object-format=sha1']);
        const source = 'export const value = 1;\n';
        const blob = git(['hash-object', '-w', '--stdin'], source);
        const link = git(['hash-object', '-w', '--stdin'], 'lib/工具.ts');
        const gitlink = '1'.repeat(40);
        const branch = git(['mktree'], `100755 blob ${blob}\t工具.ts\n`);
        const tree = git(['mktree', '--missing'], [
            `160000 commit ${gitlink}\tdeps`,
            `040000 tree ${branch}\tlib`,
            `100644 blob ${blob}\tlib.ts`,
            `120000 blob ${link}\tshortcut`,
        ].join('\n') + '\n');
        const entries = [
            { path: 'shortcut', mode: '120000' as const, content: 'lib/工具.ts', gitSha1: link },
            { path: 'lib/工具.ts', mode: '100755' as const, content: source, gitSha1: blob },
            { path: 'deps', mode: '160000' as const, gitSha1: gitlink },
            { path: 'lib.ts', content: source, gitSha1: blob },
        ];
        const config = { root: scratchRoot, archetype: 'library' };
        const report = await handleSnapshotScan(config, entries, { treeSha1: tree });
        expect(report.stats.treeSha1).toBe(tree);
        await expect(handleSnapshotScan(config, entries.slice(1), { treeSha1: tree }))
            .rejects.toThrow(/SNAPSHOT_TREE_MISMATCH/);
        await expect(handleSnapshotScan(config, entries, { maxEntries: 3 }))
            .rejects.toThrow(/entry budget/i);
        await expect(handleSnapshotScan(config, [...entries, { path: 'lib', content: source }]))
            .rejects.toThrow(/path collision/i);
    });

    it('computes 10D, SQALE, ADR-Q, and AAS telemetry for an immutable snapshot', async () => {
        const sampleCode =
            'export function addNumbers(a: number, b: number): number {\n    return a + b;\n}\n';
        const snapOutcome = await handleSnapshotScan(
            { root: scratchRoot, archetype: 'library' },
            [{ path: 'src/math-helper.ts', content: sampleCode }],
            { repositoryId: 'unit-snap-repo' },
        );

        expect(snapOutcome.report.qualityScore?.indices).toBeDefined();
        expect(Object.keys(snapOutcome.report.qualityScore?.indices ?? {})).toHaveLength(10);
        expect(snapOutcome.report.qualityScore?.compositeScore).toBeGreaterThan(0);
        expect(snapOutcome.report.qualityScore?.technicalDebt).toBeDefined();
        expect(snapOutcome.stats.daemonUsed).toBe(true);
        expect(snapOutcome.stats.snapshotEntries).toBe(1);
        expect(String(snapOutcome.stats.manifestDigest)).toMatch(/^[0-9a-f]{64}$/);
        expect(snapOutcome.stats.aas).toBeDefined();
    });

    it('cancels a request after snapshot execution starts', async () => {
        const controller = new AbortController();
        const reason = new Error('snapshot caller cancelled');
        const review = handleSnapshotScan(
            { root: scratchRoot, archetype: 'library' },
            [
                { path: 'src/first.ts', content: 'export const first = 1;\n' },
                { path: 'src/second.ts', content: 'export const second = 2;\n' },
            ],
            { signal: controller.signal },
        );
        controller.abort(reason);
        await expect(review).rejects.toBe(reason);
    });

    it('fails closed on missing archetype, bad archetype, bad paths, and SHA mismatches', async () => {
        const entries = [{ path: 'src/index.ts', content: 'export const x = 1;\n' }];
        await expect(handleSnapshotScan({ root: scratchRoot }, entries)).rejects.toThrow(
            /MISSING_ARCHETYPE/,
        );
        await expect(
            handleSnapshotScan({ root: scratchRoot, archetype: 'nonexistent-type' }, entries),
        ).rejects.toThrow(/INVALID_ARCHETYPE/);
        await expect(
            handleSnapshotScan({ root: scratchRoot, archetype: 'library' }, [
                { path: '../escape.ts', content: 'export const a = 1;\n' },
            ]),
        ).rejects.toThrow(/Ambiguous snapshot path/);
        await expect(
            handleSnapshotScan({ root: scratchRoot, archetype: 'library' }, [
                { path: '.git/config', content: '[core]\n' },
            ]),
        ).rejects.toThrow(/Ambiguous snapshot path/);
        await expect(
            handleSnapshotScan({ root: scratchRoot, archetype: 'library' }, [
                { path: 'src/index.ts', content: 'export const x = 1;\n', gitSha1: '0'.repeat(40) },
            ]),
        ).rejects.toThrow(/SNAPSHOT_SHA_MISMATCH/);
    });

    it('exposes trySnapshotScan/trySliceAudit fallback on disconnected client', async () => {
        const client = new DaemonClient(scratchRoot);
        expect(client.hasSnapshotCap()).toBe(false);
        expect(client.hasSliceCap()).toBe(false);
        expect(
            await trySnapshotScan({
                root: scratchRoot,
                config: { root: scratchRoot, archetype: 'library' },
                entries: [{ path: 'src/a.ts', content: 'export const a = 1;\n' }],
            }),
        ).toBeNull();
        expect(
            await trySliceAudit({
                root: scratchRoot,
                filePath: 'src/a.ts',
                oldContent: 'a',
                newContent: 'b',
            }),
        ).toBeNull();
    });
});
