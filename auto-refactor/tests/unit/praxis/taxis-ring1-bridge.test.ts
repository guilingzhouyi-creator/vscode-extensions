import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import type { Issue } from '../../../src/core/types';
import {
    buildAnalysisEvidenceFromPraxis,
    ingestEvidenceToTaxis,
} from '../../../src/core/praxis/taxis-audit-bridge';
import { createTaxisWorktreeBackend } from '../../../src/core/praxis/vfs/taxis-worktree-backend';
import { WorkspaceManager } from '../../../src/core/praxis/vfs';

const VALID_TREE_OID = '0123456789abcdef0123456789abcdef01234567';
const VALID_PARENT_OID = 'fedcba9876543210fedcba9876543210fedcba98';

describe('Ring 1 Praxis <-> Ring 0 Taxis bridge', () => {
    it('builds strict camelCase AnalysisEvidence JSON matching Taxis schema v1', () => {
        const errorIssue: Issue = {
            id: 'sec-1',
            analyzer: 'security',
            rule: 'SEC-VUL-001',
            severity: 'error',
            message: 'eval invocation detected',
            location: {
                file: 'src\\core\\demo.ts',
                start: { line: 4, column: 2 },
                end: { line: 4, column: 12 },
            },
            detail: {},
        };
        const evidence = buildAnalysisEvidenceFromPraxis({
            repositoryId: 'demo-repo',
            reviewId: 'rev-101',
            operationId: 'op-101',
            treeOid: VALID_TREE_OID,
            parentOids: [VALID_PARENT_OID],
            issues: [errorIssue],
            compositeScore: 88.456,
            elapsedMs: 12.345,
        });

        expect(evidence.schemaVersion).toBe(1);
        expect(evidence.kind).toBe('analysis-evidence');
        expect(evidence.diagnostics).toHaveLength(1);
        expect(evidence.diagnostics[0]).toMatchObject({
            file: 'src/core/demo.ts',
            severity: 'error',
            startLine: 4,
            endLine: 4,
        });
        expect((evidence.measurements as { qualityDelta: { value: number } }).qualityDelta.value).toBe(
            88.46,
        );
    });

    it('rejects non-40-hex treeOid fail-closed', () => {
        expect(() =>
            buildAnalysisEvidenceFromPraxis({
                repositoryId: 'demo-repo',
                reviewId: 'rev-bad',
                operationId: 'op-bad',
                treeOid: 'not-a-sha1',
                issues: [],
                compositeScore: 90,
                elapsedMs: 1,
            }),
        ).toThrow(/Invalid treeOid/);
    });

    it('invokes taxis audit ingest with exact argv and deletes temp file on success and error', async () => {
        const evidence = buildAnalysisEvidenceFromPraxis({
            repositoryId: 'demo-repo',
            reviewId: 'rev-102',
            operationId: 'op-102',
            treeOid: VALID_TREE_OID,
            issues: [],
            compositeScore: 92,
            elapsedMs: 5,
        });
        let seenEvidenceFile = '';
        const okRunner = vi.fn(async (_bin: string, args: readonly string[]) => {
            seenEvidenceFile = args[3];
            expect(fs.existsSync(seenEvidenceFile)).toBe(true);
            return {
                stdout: JSON.stringify({
                    ok: true,
                    audit_ref: 'refs/fractal/audit/trunk',
                    audit_commit_oid: VALID_PARENT_OID,
                    tree_oid: VALID_TREE_OID,
                    evidence_digest: 'ab'.repeat(32),
                    decision: 'approved',
                    composite_score: 92,
                }),
                stderr: '',
                exitCode: 0,
            };
        });

        const receipt = await ingestEvidenceToTaxis({
            repoRoot: os.tmpdir(),
            evidence,
            targetRef: 'refs/heads/main',
            sourceCommit: VALID_PARENT_OID,
            execRunner: okRunner,
        });
        expect(receipt.decision).toBe('approved');
        expect(okRunner).toHaveBeenCalledOnce();
        expect(fs.existsSync(seenEvidenceFile)).toBe(false);

        let failedTempFile = '';
        await expect(
            ingestEvidenceToTaxis({
                repoRoot: os.tmpdir(),
                evidence,
                execRunner: async (_bin, args) => {
                    failedTempFile = args[3];
                    return { stdout: '', stderr: 'ingest failed', exitCode: 1 };
                },
            }),
        ).rejects.toThrow(/taxis audit ingest failed/);
        expect(fs.existsSync(failedTempFile)).toBe(false);
    });

    it('enforces path jail containment and projects files through TaxisWorktreeBackend', async () => {
        const manager = new WorkspaceManager();
        const ws = await manager.createWorkspace({
            cardId: 'card-taxis-1',
            cellId: 'cell-default',
            agentUid: 'agent-1',
        });
        await ws.putFile('src/safe.ts', 'export const ok = 1;\n');

        const wtDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-wt-test-'));
        const runner = vi.fn(async () => ({ stdout: '{"ok":true}', stderr: '', exitCode: 0 }));
        const backend = createTaxisWorktreeBackend({ repoRoot: os.tmpdir(), execRunner: runner });
        const sandbox = await backend.projectWorkspace({
            workspace: ws,
            branch: 'card-taxis-1',
            tier: 'card',
            targetDir: wtDir,
        });

        const count = await sandbox.syncToPhysical();
        expect(count).toBe(1);
        expect(fs.existsSync(path.join(wtDir, 'src', 'safe.ts'))).toBe(true);

        await ws.putFile('../escape.ts', 'oops');
        await expect(sandbox.syncToPhysical()).rejects.toThrow(/Path jail/);

        await sandbox.close();
        expect(fs.existsSync(wtDir)).toBe(false);
        expect(runner).toHaveBeenCalledTimes(2);
    });
});
