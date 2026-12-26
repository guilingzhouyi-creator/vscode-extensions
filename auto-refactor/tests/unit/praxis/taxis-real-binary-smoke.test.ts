/**
 * Module: Smoke Test — Real Taxis Binary Integration
 * File Path: tests/unit/praxis/taxis-real-binary-smoke.test.ts
 * Architecture Role: Optional end-to-end smoke check exercising `TaxisWorktreeBackend` and
 *   `ingestEvidenceToTaxis` against a compiled `taxis` CLI binary when present on disk.
 * Dependencies & Triggers: Uses Vitest, node:child_process, node:fs, and Praxis Taxis bridges.
 *   Skips cleanly when no `taxis` binary is available (`TAXIS_BIN` or workspace build output).
 * Responsibilities: Initialize an isolated temp `.taxis` repo, materialize a worktree sandbox,
 *   run `taxis verify`, tear down the worktree, and ingest schema-v1 `AnalysisEvidence`.
 * Exit Semantics & Design Rationale: Cleans up temp workspace via `rmSyncWithRetry` in `finally`;
 *   never mutates the host repository.
 */

import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { rmSyncWithRetry } from '../../../scripts/lib/resilient-fs-cleanup';
import {
    buildAnalysisEvidenceFromPraxis,
    ingestEvidenceToTaxis,
} from '../../../src/core/praxis/taxis-audit-bridge';
import { WorkspaceManager } from '../../../src/core/praxis/vfs';
import { createTaxisWorktreeBackend } from '../../../src/core/praxis/vfs/taxis-worktree-backend';

function resolveTaxisBinary(): string | null {
    const explicit = process.env.TAXIS_BIN;
    if (explicit !== undefined) {
        const trimmed = explicit.trim();
        return trimmed && fs.existsSync(trimmed) ? trimmed : null;
    }
    const candidates = [
        path.resolve(__dirname, '../../../../fractal-git/target/release/taxis.exe'),
        path.resolve(__dirname, '../../../../fractal-git/target/release/taxis'),
        path.resolve(__dirname, '../../../../dist/taxis-ast.exe'),
        path.resolve(__dirname, '../../../dist/taxis-ast.exe'),
    ];
    return candidates.find((candidate) => fs.existsSync(candidate)) ?? null;
}

const taxisBin = resolveTaxisBinary();

describe.skipIf(!taxisBin)('Taxis real-binary smoke test', () => {
    const tempDirs: string[] = [];

    afterEach(() => {
        while (tempDirs.length > 0) {
            const dir = tempDirs.pop();
            if (dir) rmSyncWithRetry(dir);
        }
    });

    it('projects worktree, verifies command, and ingests AnalysisEvidence via real taxis CLI', async () => {
        const binary = taxisBin as string;
        const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-taxis-real-smoke-'));
        tempDirs.push(repoRoot);

        const prevSecret = process.env.TAXIS_AUTHORITY_SECRET;
        const authoritySecret = randomBytes(32).toString('hex');
        process.env.TAXIS_AUTHORITY_SECRET = authoritySecret;

        try {
            execFileSync(
                binary,
                ['init', '--dev', '--authority-secret', authoritySecret, '--workspace', repoRoot],
                { cwd: repoRoot, encoding: 'utf8' },
            );

            fs.mkdirSync(path.join(repoRoot, 'src'), { recursive: true });
            fs.writeFileSync(
                path.join(repoRoot, 'src', 'seed.ts'),
                'export function smokeSeedValue(): number {\n    return 1;\n}\n',
                'utf8',
            );
            const taxisDir = path.join(repoRoot, '.taxis');
            execFileSync(binary, ['--git-dir', taxisDir, 'add', 'src/seed.ts'], {
                cwd: repoRoot,
                encoding: 'utf8',
            });

            const msgFile = path.join(repoRoot, 'smoke-commit-msg.txt');
            fs.writeFileSync(
                msgFile,
                [
                    'feat(seed): seed native repository commit',
                    '',
                    '[Project]',
                    'auto-refactor',
                    '',
                    '[Why]',
                    'Seed an initial native commit and tree object for real Taxis bridge verification.',
                    '',
                    '[Added]',
                    '- Add deterministic smokeSeedValue function under src/seed.ts.',
                    '',
                    '[Verification]',
                    'Verified smokeSeedValue symbol behavior in src/seed.ts against Taxis CLI.',
                    '',
                ].join('\n'),
                'utf8',
            );
            const commitOut = execFileSync(
                binary,
                ['--json', '--git-dir', taxisDir, 'commit', '-F', msgFile],
                { cwd: repoRoot, encoding: 'utf8' },
            );
            const commitJson = JSON.parse(commitOut) as { commit_oid: string; tree_oid: string };
            const headOid = commitJson.commit_oid;
            const treeOid = commitJson.tree_oid;

            const manager = new WorkspaceManager();
            const ws = await manager.createWorkspace({
                cardId: 'card-smoke-1',
                cellId: 'cell-smoke',
                agentUid: 'agent-smoke',
            });
            await ws.putFile('src/smoke.ts', 'export const smokeValue = 42;\n');

            const backend = createTaxisWorktreeBackend({
                repoRoot,
                taxisBinary: binary,
            });
            const sandbox = await backend.projectWorkspace({
                workspace: ws,
                branch: 'smoke-card-1',
                tier: 'card',
                mode: 'cow',
                scope: 'src',
                targetCommit: headOid,
            });

            try {
                const synced = await sandbox.syncToPhysical();
                expect(synced).toBe(1);
                expect(fs.existsSync(path.join(sandbox.projectedPath, 'src', 'smoke.ts'))).toBe(
                    true,
                );

                const verifyResult = await sandbox.verifyWithTaxis(
                    'node -e "process.exit(0)"',
                    15_000,
                );
                expect(verifyResult.exitCode).toBe(0);
            } finally {
                await sandbox.close();
            }
            expect(fs.existsSync(sandbox.projectedPath)).toBe(false);

            const evidence = buildAnalysisEvidenceFromPraxis({
                repositoryId: 'smoke-repo',
                reviewId: 'rev-smoke-1',
                operationId: 'op-smoke-1',
                treeOid,
                parentOids: [headOid],
                issues: [],
                compositeScore: 95,
                elapsedMs: 12,
            });
            const receipt = await ingestEvidenceToTaxis({
                repoRoot,
                evidence,
                targetRef: 'refs/heads/main',
                sourceCommit: headOid,
                taxisBinary: binary,
            });
            expect(receipt.ok).toBe(true);
            expect(receipt.tree_oid).toBe(treeOid);
        } finally {
            if (prevSecret === undefined) {
                delete process.env.TAXIS_AUTHORITY_SECRET;
            } else {
                process.env.TAXIS_AUTHORITY_SECRET = prevSecret;
            }
        }
    });
});
