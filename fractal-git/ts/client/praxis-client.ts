/**
 * Module: Fractal Git — Praxis Agent Client SDK
 * File Path: ts/client/praxis-client.ts
 * Architecture Role: High-level ergonomic client API for autonomous agents to interact
 *   with the Fractal Git engine: spawning worktrees, staging, requesting review, and merging.
 * Dependencies & Triggers: Consumes `../contracts`, `../constants`, `../native-binding`,
 *   and `../gate-bridge`.
 * Responsibilities: Manage per-subagent staged buffers, enforce Pre-Review Zone gate approval
 *   prior to commit materialization (`FGT-GAT-001`), and attach `Praxis-Agent-Meta` trailers.
 * Exit Semantics & Design Rationale: Rejects commits with an explicit Error whenever
 *   `verifyPreReviewZone` fails, preventing unverified agent mutations from entering the DAG.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import type { FractalRefDescriptor, MaterializeCommitResult, StagedFileEntry } from '../contracts';
import { FRACTAL_REF, GIT_FILE_MODE } from '../constants';
import {
    forwardPersistentDaemonIpc,
    invokeTaxisDaemonRequest,
    materializeCommitPure,
    materializeCommitViaTaxisBridge,
    probeTaxisDaemonBridge,
    readTaxisDaemonMeta,
    resolveRepositoryLocation,
    resolveTaxcRefOid,
    type TaxisDaemonBridgeOptions,
    type TaxisDaemonBridgeStatus,
} from '../native-binding';
import { verifyPreReviewZone } from '../gate-bridge';

import { hasForbiddenBranchPrefix, isValidKebabSegment, normalizeCellId } from '../cli/commands';

const RE_HEX_OID = /^[0-9a-fA-F]{40}$/;

function unwrapDaemonReceipt(response: Record<string, unknown>): Record<string, unknown> {
    if (response.type !== 'DaemonReceipt') {
        return response;
    }
    const payload = response.payload;
    if (payload !== null && typeof payload === 'object' && !Array.isArray(payload)) {
        const receipt = (payload as Record<string, unknown>).receipt;
        if (receipt !== null && typeof receipt === 'object' && !Array.isArray(receipt)) {
            return receipt as Record<string, unknown>;
        }
    }
    return response;
}

function assertCanonicalCoordinate(role: string, raw: string): string {
    const trimmed = typeof raw === 'string' ? raw.trim() : '';
    if (!isValidKebabSegment(trimmed)) {
        throw new Error(`Invalid ${role} coordinate '${trimmed}': expected lowercase kebab-case`);
    }
    if (hasForbiddenBranchPrefix(trimmed)) {
        throw new Error(`Forbidden ${role} scratch prefix in '${trimmed}'`);
    }
    return trimmed;
}

function readPackedGitRefOid(gitDir: string, cleanRef: string): string | undefined {
    const packedPath = path.join(gitDir, 'packed-refs');
    if (!fs.existsSync(packedPath) || !fs.statSync(packedPath).isFile()) return undefined;
    for (const rawLine of fs.readFileSync(packedPath, 'utf8').split(/\r?\n/)) {
        const line = rawLine.trim();
        if (line.length === 0 || line.startsWith('#') || line.startsWith('^')) continue;
        const spaceIdx = line.indexOf(' ');
        if (spaceIdx > 0 && line.slice(spaceIdx + 1).trim() === cleanRef) {
            const candidate = line.slice(0, spaceIdx).trim();
            if (RE_HEX_OID.test(candidate)) return candidate.toLowerCase();
        }
    }
    return undefined;
}

function resolveGitRefOid(gitDir: string, refName: string, depth = 0): string | undefined {
    if (depth >= 8) return undefined;
    let resolvedDir = gitDir;
    if (depth === 0) {
        const loc = resolveRepositoryLocation(gitDir);
        if (loc.layout === 'taxis-native') return resolveTaxcRefOid(loc.repoDir, refName);
        resolvedDir = loc.repoDir;
    }
    const cleanRef = refName.replace(/^\/+/, '');
    const loosePath = path.join(resolvedDir, cleanRef);
    if (fs.existsSync(loosePath) && fs.statSync(loosePath).isFile()) {
        const body = fs.readFileSync(loosePath, 'utf8').trim();
        if (body.startsWith('ref:')) return resolveGitRefOid(resolvedDir, body.slice(4).trim(), depth + 1);
        if (RE_HEX_OID.test(body)) return body.toLowerCase();
    }
    return readPackedGitRefOid(resolvedDir, cleanRef);
}

function resolveParentCommitOids(gitDir: string, targetGitRef: string): string[] {
    const existingRefOid = resolveGitRefOid(gitDir, targetGitRef);
    if (existingRefOid) {
        return [existingRefOid];
    }
    const headOid = resolveGitRefOid(gitDir, 'HEAD');
    return headOid ? [headOid] : [];
}

function buildCompliantCommitMessage(
    cardId: string,
    cellId: string,
    worktreeId: string,
    files: readonly StagedFileEntry[],
    score: number,
): string {
    const fileSummary = files.length > 0
        ? files.slice(0, 5).map((entry) => entry.path).join(', ')
        : worktreeId;
    return [
        `feat(core): record verified worktree commit for ${cardId}`,
        '',
        '[Project / 项目归属]',
        '- fractal-git',
        '',
        '[Why / 动机背景]',
        `- Materialize pre-review changes from ${worktreeId} inside cell ${cellId} onto fractal history.`,
        '',
        '[Added / 新增内容]',
        `- Recorded staged payload (${files.length} file(s)): ${fileSummary}`,
        '',
        '[Verification / 验证结论]',
        `- Pre-review gate check confirmed ${fileSummary} scored ${score} without conflict markers or allocation violations.`,
    ].join('\n');
}

/**
 * Immutable facade metadata descriptor for the Fractal Git Client SDK.
 */
export const FRACTAL_CLIENT_FACADE_INFO = Object.freeze({
    subsystem: 'fractal-git',
    tier: 'client',
    protocolVersion: '1.0.0',
});

/**
 * Ergonomic worktree handle for an autonomous agent performing isolated mutations.
 */
export interface AgentWorktreeHandle {
    worktreeId: string;
    fractalRef: FractalRefDescriptor;
    stageFile(path: string, content: Uint8Array | string, executable?: boolean): void;
    submitForPreReview(): MaterializeCommitResult;
}

/**
 * High-level Praxis Git client facilitating transactional operations for agent sandboxes.
 */
export class PraxisGitClient {
    private readonly gitDir: string;
    private readonly isNativeTaxis: boolean;
    private readonly bridgeOptions: TaxisDaemonBridgeOptions;
    private readonly cellAliases?: Readonly<Record<string, string>>;

    constructor(
        gitDir: string,
        options: TaxisDaemonBridgeOptions & { readonly cellAliases?: Readonly<Record<string, string>> } = {},
    ) {
        const loc = resolveRepositoryLocation(gitDir);
        this.gitDir = loc.repoDir;
        this.isNativeTaxis = loc.layout === 'taxis-native';
        this.bridgeOptions = options;
        this.cellAliases = options.cellAliases;
    }

    /** Returns the resolved metadata directory (`.taxis` or `.git`). */
    public getGitDir(): string {
        return this.gitDir;
    }

    /** Reports whether this client targets a native `.taxis/repo.txc` repository. */
    public isNativeTaxisRepo(): boolean {
        return this.isNativeTaxis;
    }

    /** Probes CLI codec and persistent daemon bridge readiness for this repository. */
    public probeDaemonReadiness(): TaxisDaemonBridgeStatus {
        return probeTaxisDaemonBridge(this.gitDir, this.bridgeOptions);
    }

    /** Forwards an IPC payload via live persistent daemon TCP/UDS or `--once` fallback. */
    public async forwardDaemonRequest(
        payload: Record<string, unknown>,
        timeoutMs?: number,
    ): Promise<Record<string, unknown> | null> {
        const persistent = await forwardPersistentDaemonIpc(
            this.gitDir,
            payload,
            timeoutMs ?? this.bridgeOptions.timeoutMs,
        );
        if (persistent !== null) {
            return unwrapDaemonReceipt(persistent);
        }
        return invokeTaxisDaemonRequest(this.gitDir, payload, {
            ...this.bridgeOptions,
            timeoutMs: timeoutMs ?? this.bridgeOptions.timeoutMs,
        }) as unknown as Record<string, unknown> | null;
    }

    /**
     * Builds the canonical Tier 3 card reference (`.../card/<cardId>/main`) preventing D/F collisions.
     */
    public buildCardRef(cellId: string, cardId: string): FractalRefDescriptor {
        const canonicalCell = normalizeCellId(
            assertCanonicalCoordinate('cell', cellId),
            this.cellAliases,
        );
        const cleanCard = assertCanonicalCoordinate('card', cardId);
        return {
            tier: 'card_worktree',
            gitRef: `${FRACTAL_REF.CELL_PREFIX}${canonicalCell}/card/${cleanCard}/${FRACTAL_REF.CARD_CANONICAL_LEAF}`,
            cellId: canonicalCell,
            cardId: cleanCard,
        };
    }

    /**
     * Spawns an isolated SubAgent worktree handle under the designated parent card.
     */
    public spawnSubAgentWorktree(
        cellId: string,
        cardId: string,
        subagentId: string,
    ): AgentWorktreeHandle {
        const canonicalCell = normalizeCellId(
            assertCanonicalCoordinate('cell', cellId),
            this.cellAliases,
        );
        const cleanCard = assertCanonicalCoordinate('card', cardId);
        const cleanAgent = assertCanonicalCoordinate('subagent', subagentId);
        const ref: FractalRefDescriptor = {
            tier: 'subagent_worktree',
            gitRef: `${FRACTAL_REF.CELL_PREFIX}${canonicalCell}/card/${cleanCard}/sub/${cleanAgent}`,
            cellId: canonicalCell,
            cardId: cleanCard,
            subagentId: cleanAgent,
        };

        const worktreeId = `wt-${canonicalCell}-${cleanCard}-${cleanAgent}`;
        const stagedFiles: StagedFileEntry[] = [];

        return {
            worktreeId,
            fractalRef: ref,
            stageFile: (
                filePath: string,
                content: Uint8Array | string,
                executable = false,
            ) => {
                stagedFiles.push({
                    path: filePath,
                    mode: executable ? GIT_FILE_MODE.EXECUTABLE : GIT_FILE_MODE.REGULAR,
                    content,
                });
            },
            submitForPreReview: (): MaterializeCommitResult => {
                const verdict = verifyPreReviewZone(stagedFiles);
                if (!verdict.passed) {
                    const reasons = verdict.violations.join('; ');
                    throw new Error(
                        `Pre-Review Zone gate rejected subagent worktree '${worktreeId}' ` +
                        `(score: ${verdict.score}): ${reasons}`,
                    );
                }
                const parentCommitOids = resolveParentCommitOids(this.gitDir, ref.gitRef);
                const message = buildCompliantCommitMessage(
                    cleanCard,
                    canonicalCell,
                    worktreeId,
                    stagedFiles,
                    verdict.score,
                );
                const request = {
                    targetRef: ref,
                    parentCommitOids,
                    files: stagedFiles,
                    message,
                    authorName: `${canonicalCell}:${cleanAgent}`,
                    authorEmail: `${cleanAgent}@${canonicalCell}.praxis.local`,
                    agentMeta: {
                        cardContext: {
                            cardId: cleanCard,
                            cellId: canonicalCell,
                            agentUid: cleanAgent,
                        },
                        qualityScore: verdict.score,
                        gateStatus: 'approved' as const,
                        timestampMs: Date.now(),
                    },
                };
                const useDaemonBridge =
                    this.isNativeTaxis ||
                    this.bridgeOptions.taxisBinPath !== undefined ||
                    process.env.TAXIS_BIN !== undefined ||
                    readTaxisDaemonMeta(this.gitDir) !== null;
                return useDaemonBridge
                    ? materializeCommitViaTaxisBridge(this.gitDir, request, this.bridgeOptions)
                    : materializeCommitPure(this.gitDir, request);
            },
        };
    }
}
