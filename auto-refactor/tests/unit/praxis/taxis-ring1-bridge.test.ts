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
const VALID_PARENT_OID_2 = 'abcdef0123456789abcdef0123456789abcdef01';

function buildValidReceipt(overrides: Record<string, unknown> = {}): string {
    return JSON.stringify({
        ok: true,
        audit_ref: 'refs/fractal/audit/trunk',
        audit_commit_oid: VALID_PARENT_OID,
        tree_oid: VALID_TREE_OID,
        evidence_digest: 'ab'.repeat(32),
        decision: 'approved',
        composite_score: 92,
        ...overrides,
    });
}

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
        expect(
            (evidence.measurements as { qualityDelta: { value: number } }).qualityDelta.value,
        ).toBe(88.46);
    });

    it('clamps scores to [0, 100], rejects non-finite scores, deduplicates parentOids, and clamps coordinates >= 1', () => {
        const issueWithBadCoords: Issue = {
            id: 'coord-1',
            analyzer: 'hygiene',
            rule: 'HYG-001',
            severity: 'warning',
            message: 'bad span',
            location: {
                file: 'src/demo.ts',
                start: { line: 0, column: -4 },
                end: { line: -2, column: 0 },
            },
            detail: {},
        };
        const reversedSpanIssue: Issue = {
            id: 'coord-2',
            analyzer: 'hygiene',
            rule: 'HYG-002',
            severity: 'warning',
            message: 'reversed span',
            location: {
                file: 'src/demo.ts',
                start: { line: 10, column: 3 },
                end: { line: 4, column: 0 },
            },
            detail: {},
        };
        const evidence = buildAnalysisEvidenceFromPraxis({
            repositoryId: 'demo-repo',
            reviewId: 'rev-clamp',
            operationId: 'op-clamp',
            treeOid: VALID_TREE_OID,
            parentOids: [VALID_PARENT_OID, VALID_PARENT_OID, VALID_PARENT_OID_2, VALID_PARENT_OID],
            issues: [issueWithBadCoords, reversedSpanIssue],
            compositeScore: 135.75,
            generalizationScore: -18.25,
            elapsedMs: -5,
            tenDimensions: {
                codeSecurity: 140,
                maintainability: -20,
            },
        });

        const measurements = evidence.measurements as {
            qualityDelta: { value: number };
            generalization: { value: number };
            tenDimensions: {
                codeSecurity: number;
                maintainability: number;
                compositeScore: number;
            };
        };
        expect(measurements.qualityDelta.value).toBe(100);
        expect(measurements.generalization.value).toBe(0);
        expect(measurements.tenDimensions.codeSecurity).toBe(100);
        expect(measurements.tenDimensions.maintainability).toBe(0);
        expect(measurements.tenDimensions.compositeScore).toBe(100);
        expect(evidence.timing.elapsedMs).toBe(0);

        const baseline = (
            evidence.binding as {
                baseline: { strategy: string; parents: Array<{ value: string }> };
            }
        ).baseline;
        expect(baseline.strategy).toBe('merge');
        expect(baseline.parents.map((p) => p.value)).toEqual([
            VALID_PARENT_OID,
            VALID_PARENT_OID_2,
        ]);

        const singleDupEvidence = buildAnalysisEvidenceFromPraxis({
            repositoryId: 'demo-repo',
            reviewId: 'rev-single',
            operationId: 'op-single',
            treeOid: VALID_TREE_OID,
            parentOids: [VALID_PARENT_OID, VALID_PARENT_OID],
            issues: [],
            compositeScore: 85,
            elapsedMs: 1,
        });
        const singleBaseline = (
            singleDupEvidence.binding as {
                baseline: { strategy: string; parents: Array<{ value: string }> };
            }
        ).baseline;
        expect(singleBaseline.strategy).toBe('parent');
        expect(singleBaseline.parents).toHaveLength(1);

        expect(evidence.diagnostics[0]).toMatchObject({
            startLine: 1,
            startColumn: 1,
            endLine: 1,
            endColumn: 1,
        });
        expect(evidence.diagnostics[1]).toMatchObject({
            startLine: 10,
            startColumn: 3,
            endLine: 10,
            endColumn: 1,
        });

        expect(() =>
            buildAnalysisEvidenceFromPraxis({
                repositoryId: 'demo-repo',
                reviewId: 'rev-nan',
                operationId: 'op-nan',
                treeOid: VALID_TREE_OID,
                issues: [],
                compositeScore: Number.NaN,
                elapsedMs: 1,
            }),
        ).toThrow(/Invalid non-finite compositeScore/);

        expect(() =>
            buildAnalysisEvidenceFromPraxis({
                repositoryId: 'demo-repo',
                reviewId: 'rev-inf',
                operationId: 'op-inf',
                treeOid: VALID_TREE_OID,
                issues: [],
                compositeScore: 80,
                elapsedMs: 1,
                tenDimensions: { semanticPurity: Number.POSITIVE_INFINITY },
            }),
        ).toThrow(/Invalid non-finite tenDimensions\.semanticPurity/);

        expect(() =>
            buildAnalysisEvidenceFromPraxis({
                repositoryId: 'demo-repo',
                reviewId: 'rev-bad-ms',
                operationId: 'op-bad-ms',
                treeOid: VALID_TREE_OID,
                issues: [],
                compositeScore: 80,
                elapsedMs: Number.NaN,
            }),
        ).toThrow(/Invalid non-finite elapsedMs/);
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

    it('invokes taxis audit ingest with --token, validates receipt shape, and deletes temp file', async () => {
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
        let seenArgs: readonly string[] = [];
        const okRunner = vi.fn(async (_bin: string, args: readonly string[]) => {
            seenArgs = args;
            seenEvidenceFile = args[3];
            expect(fs.existsSync(seenEvidenceFile)).toBe(true);
            return { stdout: buildValidReceipt(), stderr: '', exitCode: 0 };
        });

        const receipt = await ingestEvidenceToTaxis({
            repoRoot: os.tmpdir(),
            evidence,
            targetRef: 'refs/heads/main',
            sourceCommit: VALID_PARENT_OID,
            authorityToken: 'auth-token-123',
            execRunner: okRunner,
        });
        expect(receipt.decision).toBe('approved');
        expect(seenArgs).toEqual([
            'audit',
            'ingest',
            '--evidence',
            seenEvidenceFile,
            '--ref',
            'refs/heads/main',
            '--source-commit',
            VALID_PARENT_OID,
            '--token',
            'auth-token-123',
            '--json',
        ]);
        expect(okRunner).toHaveBeenCalledOnce();
        expect(fs.existsSync(seenEvidenceFile)).toBe(false);

        await expect(
            ingestEvidenceToTaxis({
                repoRoot: os.tmpdir(),
                evidence,
                authorityToken: '--bad-flag',
                execRunner: okRunner,
            }),
        ).rejects.toThrow(/Unsafe authorityToken/);

        for (const badPayload of [
            '[]',
            buildValidReceipt({ tree_oid: 'bad-oid' }),
            buildValidReceipt({ decision: 'bogus' }),
            JSON.stringify({
                ok: true,
                audit_ref: 'refs/fractal/audit/trunk',
                audit_commit_oid: VALID_PARENT_OID,
                tree_oid: VALID_TREE_OID,
                evidence_digest: 'ab'.repeat(32),
                decision: 'approved',
                composite_score: '92',
            }),
        ]) {
            await expect(
                ingestEvidenceToTaxis({
                    repoRoot: os.tmpdir(),
                    evidence,
                    execRunner: async () => ({ stdout: badPayload, stderr: '', exitCode: 0 }),
                }),
            ).rejects.toThrow(/Invalid taxis audit ingest receipt/);
        }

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

    it('enforces repo-relative targetDir containment, live CLI flags, cwd bindings, and teardown', async () => {
        const repoRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-taxis-repo-'));
        const outsideDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-taxis-outside-'));
        try {
            const manager = new WorkspaceManager();
            const ws = await manager.createWorkspace({
                cardId: 'card-taxis-1',
                cellId: 'cell-default',
                agentUid: 'agent-1',
            });
            await ws.putFile('src/safe.ts', 'export const ok = 1;\n');

            const calls: Array<{ args: readonly string[]; cwd: string; timeoutMs: number }> = [];
            const runner = vi.fn(
                async (_bin: string, args: readonly string[], cwd: string, timeoutMs: number) => {
                    calls.push({ args, cwd, timeoutMs });
                    return { stdout: '{"ok":true}', stderr: '', exitCode: 0 };
                },
            );
            const backend = createTaxisWorktreeBackend({ repoRoot, execRunner: runner });

            await expect(
                backend.projectWorkspace({
                    workspace: ws,
                    branch: 'card-taxis-1',
                    targetDir: '../escape-wt',
                }),
            ).rejects.toThrow(/Unsafe targetDir/);

            await expect(
                backend.projectWorkspace({
                    workspace: ws,
                    branch: 'card-taxis-1',
                    targetDir: outsideDir,
                }),
            ).rejects.toThrow(/Path jail/);

            // Default targetDir uses repo-relative .ar-sandboxes/ar-wt-* and --mode cow without --full for non-trunk tiers
            const defaultSandbox = await backend.projectWorkspace({
                workspace: ws,
                branch: 'card-default',
                tier: 'card',
            });
            expect(defaultSandbox.relativeWorktreePath).toMatch(/^\.ar-sandboxes\/ar-wt-/);
            expect(defaultSandbox.projectedPath).toBe(
                path.resolve(repoRoot, defaultSandbox.relativeWorktreePath),
            );
            expect(calls[0].cwd).toBe(repoRoot);
            expect(calls[0].args).toEqual([
                'worktree',
                'add',
                defaultSandbox.relativeWorktreePath,
                '--branch',
                'card-default',
                '--mode',
                'cow',
                '--cell',
                'cell-default',
                '--card',
                'card-taxis-1',
                '--json',
            ]);
            await defaultSandbox.close();
            expect(calls[1].cwd).toBe(repoRoot);
            expect(calls[1].args).toEqual([
                'worktree',
                'remove',
                defaultSandbox.relativeWorktreePath,
                '--force',
            ]);

            // Trunk tier (or explicit full: true) forwards --full
            calls.length = 0;
            const trunkSandbox = await backend.projectWorkspace({
                workspace: ws,
                branch: 'main',
                tier: 'trunk',
            });
            expect(calls[0].args).toContain('--full');
            await trunkSandbox.close();

            // Rejects metadata-directory targets (.taxis / .git, case-insensitive)
            await expect(
                backend.projectWorkspace({
                    workspace: ws,
                    branch: 'card-taxis-1',
                    targetDir: '.TAXIS/sandboxes/forbidden',
                }),
            ).rejects.toThrow(/repository metadata/);

            // Absolute path inside repoRoot is normalized to repo-relative; scoped flags forwarded
            calls.length = 0;
            const absTargetInside = path.join(repoRoot, '.ar-sandboxes', 'wt-custom');
            const sandbox = await backend.projectWorkspace({
                workspace: ws,
                branch: 'card-taxis-1',
                mode: 'sparse',
                cellId: 'cell-custom',
                cardId: 'card-custom',
                subagentId: 'sub-custom',
                scope: 'src/',
                targetCommit: VALID_PARENT_OID,
                authorityToken: 'wt-tok-1',
                targetDir: absTargetInside,
            });
            expect(sandbox.relativeWorktreePath).toBe('.ar-sandboxes/wt-custom');
            expect(calls[0].args).toEqual([
                'worktree',
                'add',
                '.ar-sandboxes/wt-custom',
                '--branch',
                'card-taxis-1',
                '--mode',
                'sparse',
                '--cell',
                'cell-custom',
                '--card',
                'card-custom',
                '--sub',
                'sub-custom',
                '--scope',
                'src/',
                '--commit',
                VALID_PARENT_OID,
                '--json',
            ]);

            const count = await sandbox.syncToPhysical();
            expect(count).toBe(1);
            expect(fs.existsSync(path.join(absTargetInside, 'src', 'safe.ts'))).toBe(true);

            await sandbox.verifyWithTaxis('npm test', 12_340);
            expect(calls[1].cwd).toBe(sandbox.projectedPath);
            expect(calls[1].timeoutMs).toBe(15_000);
            expect(calls[1].args).toEqual([
                'verify',
                '--exec',
                'npm test',
                '--timeout',
                '13',
                '--token',
                'wt-tok-1',
                '--json',
            ]);

            await sandbox.verifyWithTaxis('npm test', 12_340, 'verify-tok-2');
            expect(calls[2].args).toEqual([
                'verify',
                '--exec',
                'npm test',
                '--timeout',
                '13',
                '--token',
                'verify-tok-2',
                '--json',
            ]);

            await expect(sandbox.verifyWithTaxis('npm test', Number.NaN)).rejects.toThrow(
                /Invalid verify timeoutMs/,
            );

            await ws.putFile('../escape.ts', 'oops');
            await expect(sandbox.syncToPhysical()).rejects.toThrow(/Path jail/);

            await sandbox.close();
            expect(calls[3].cwd).toBe(repoRoot);
            expect(calls[3].args).toEqual([
                'worktree',
                'remove',
                '.ar-sandboxes/wt-custom',
                '--force',
            ]);
            expect(fs.existsSync(absTargetInside)).toBe(false);
        } finally {
            fs.rmSync(repoRoot, { recursive: true, force: true });
            fs.rmSync(outsideDir, { recursive: true, force: true });
        }
    });
});
