/**
 * Module: Core Engine — Praxis LayerVFS Taxis Worktree Projection Backend
 * File Path: src/core/praxis/vfs/taxis-worktree-backend.ts
 * Architecture Role: Projects virtual LayerVFS agent workspaces onto Ring 0 Taxis OS worktrees
 *   (`taxis worktree add/remove`) and bridges `taxis verify --exec` sandbox verification.
 * Dependencies & Triggers: Uses node:child_process, node:crypto, node:fs, node:path, and
 *   ./projection/sandbox-runner; consumed by LayerVFS facade and Ring 1 orchestration.
 * Responsibilities: Enforce safe argv/path confinement, project workspace overlays onto real
 *   Taxis worktrees, execute bounded verification commands, and guarantee teardown cleanup.
 * Exit Semantics & Design Rationale: Uses direct execFile invocation with zero shell syntax;
 *   rejects traversal or leading-dash arguments fail-closed.
 */

import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { BranchDelta } from './cas-store';
import type {
    ProjectedSandbox,
    SandboxCommandOptions,
    SandboxExecutionResult,
} from './projection/projection-contracts';
import { runInSandbox } from './projection/sandbox-runner';
import type { LayerVFSWorkspace } from './workspace-manager';

const IGNORED_DIRS = new Set(['.git', '.taxis', 'node_modules', 'dist', 'build', 'target']);
const ALLOWED_WORKTREE_MODES = new Set(['cow', 'sparse', 'virtual']);

/** Subcommand runner signature enabling deterministic tests without OS shells. */
export type TaxisExecRunner = (
    bin: string,
    args: readonly string[],
    cwd: string,
    timeoutMs: number,
) => Promise<{ stdout: string; stderr: string; exitCode: number }>;

/** Options constructing a `TaxisWorktreeBackend` bound to a Taxis repository root. */
export interface TaxisWorktreeBackendOptions {
    repoRoot: string;
    taxisBinary?: string;
    defaultTimeoutMs?: number;
    execRunner?: TaxisExecRunner;
}

/** Projection request binding a LayerVFS workspace to a Ring 0 Taxis worktree. */
export interface TaxisProjectionRequest {
    workspace: LayerVFSWorkspace;
    branch: string;
    tier?: 'trunk' | 'cell' | 'card' | 'sub';
    cellId?: string;
    cardId?: string;
    subagentId?: string;
    mode?: 'cow' | 'sparse' | 'virtual';
    scope?: string;
    full?: boolean;
    targetCommit?: string;
    authorityToken?: string;
    targetDir?: string;
    cleanOnClose?: boolean;
}

/** Projected sandbox backed by a Ring 0 Taxis worktree with `taxis verify` helper. */
export interface TaxisProjectedSandbox extends ProjectedSandbox {
    readonly relativeWorktreePath: string;
    verifyWithTaxis(
        command: string,
        timeoutMs?: number,
        authorityToken?: string,
    ): Promise<{ stdout: string; stderr: string; exitCode: number }>;
}

const defaultExecRunner: TaxisExecRunner = (bin, args, cwd, timeoutMs) =>
    new Promise((resolve, reject) => {
        execFile(
            bin,
            [...args],
            { cwd, timeout: timeoutMs, windowsHide: true },
            (err, stdout, stderr) => {
                if (!err) return resolve({ stdout, stderr, exitCode: 0 });
                const code = (err as { code?: unknown }).code;
                if (typeof code === 'number') return resolve({ stdout, stderr, exitCode: code });
                reject(err);
            },
        );
    });

function assertSafeArg(label: string, value: string): string {
    if (!value || value.startsWith('-') || value.includes('..') || /[\0\r\n]/.test(value)) {
        throw new Error(`Unsafe ${label} argument rejected by Taxis worktree bridge: ${value}`);
    }
    return value;
}

function assertContainedPath(rootDir: string, relPath: string): string {
    const cleanRel = relPath.replace(/\\/g, '/');
    if (
        !cleanRel ||
        cleanRel.startsWith('/') ||
        path.isAbsolute(cleanRel) ||
        cleanRel.split('/').includes('..')
    ) {
        throw new Error(`Path jail rejected relative path outside worktree: ${relPath}`);
    }
    const base = path.resolve(rootDir);
    const resolved = path.resolve(base, cleanRel);
    const relCheck = path.relative(base, resolved);
    if (!relCheck || relCheck.startsWith('..') || path.isAbsolute(relCheck)) {
        throw new Error(`Path jail resolved outside worktree root: ${relPath}`);
    }
    return resolved;
}

function resolveRepoTarget(
    repoRoot: string,
    rawTargetDir?: string,
): { relTarget: string; projectedPath: string } {
    if (rawTargetDir === undefined) {
        const relTarget = `.ar-sandboxes/ar-wt-${randomUUID()}`;
        return { relTarget, projectedPath: assertContainedPath(repoRoot, relTarget) };
    }
    const safeTarget = assertSafeArg('targetDir', rawTargetDir);
    const base = path.resolve(repoRoot);
    const candidate = path.isAbsolute(safeTarget)
        ? path.relative(base, path.resolve(safeTarget))
        : safeTarget;
    const projectedPath = assertContainedPath(base, candidate);
    const relTarget = path.relative(base, projectedPath).replace(/\\/g, '/');
    const firstSegment = relTarget.split('/')[0].toLowerCase();
    if (firstSegment === '.taxis' || firstSegment === '.git') {
        throw new Error(`Worktree path '${relTarget}' cannot target repository metadata`);
    }
    return { relTarget, projectedPath };
}

function resolveScopedIdentity(req: TaxisProjectionRequest): {
    cellId?: string;
    cardId?: string;
    subagentId?: string;
} {
    const ctx = req.workspace.cardContext;
    const tier = req.tier;
    const includeCell = tier === 'cell' || tier === 'card' || tier === 'sub';
    const includeCard = tier === 'card' || tier === 'sub';
    return {
        cellId: req.cellId ?? (includeCell ? ctx?.cellId : undefined),
        cardId: req.cardId ?? (includeCard ? ctx?.cardId : undefined),
        subagentId: req.subagentId ?? (tier === 'sub' ? ctx?.agentUid : undefined),
    };
}

function buildWorktreeAddArgs(req: TaxisProjectionRequest, relTarget: string): string[] {
    const branch = assertSafeArg('branch', req.branch);
    const mode = req.mode ?? 'cow';
    if (!ALLOWED_WORKTREE_MODES.has(mode)) {
        throw new Error(`Unsupported Taxis worktree mode: ${mode}`);
    }
    const argv: string[] = ['worktree', 'add', relTarget, '--branch', branch, '--mode', mode];
    const { cellId, cardId, subagentId } = resolveScopedIdentity(req);
    if (cellId !== undefined) argv.push('--cell', assertSafeArg('cellId', cellId));
    if (cardId !== undefined) argv.push('--card', assertSafeArg('cardId', cardId));
    if (subagentId !== undefined) argv.push('--sub', assertSafeArg('subagentId', subagentId));
    if (req.scope !== undefined) {
        argv.push('--scope', assertSafeArg('scope', req.scope));
    } else if (req.full === true || (req.full === undefined && req.tier === 'trunk')) {
        argv.push('--full');
    }
    if (req.targetCommit !== undefined) {
        argv.push('--commit', assertSafeArg('targetCommit', req.targetCommit));
    }
    if (req.authorityToken !== undefined) {
        assertSafeArg('authorityToken', req.authorityToken);
    }
    argv.push('--json');
    return argv;
}

/** Ephemeral physical sandbox projected onto an isolated Taxis OS worktree. */
class DefaultTaxisSandbox implements TaxisProjectedSandbox {
    public readonly sandboxId = randomUUID();
    public readonly createdAtMs = Date.now();
    private closed = false;

    constructor(
        public readonly projectedPath: string,
        public readonly relativeWorktreePath: string,
        public readonly workspace: LayerVFSWorkspace,
        private readonly cleanOnClose: boolean,
        private readonly runTaxisInRepo: (
            args: readonly string[],
            ms?: number,
        ) => Promise<{ stdout: string; stderr: string; exitCode: number }>,
        private readonly runTaxisInWorktree: (
            args: readonly string[],
            ms?: number,
        ) => Promise<{ stdout: string; stderr: string; exitCode: number }>,
        private readonly defaultAuthorityToken?: string,
    ) {}

    public async syncToPhysical(): Promise<number> {
        if (this.closed) throw new Error('TaxisProjectedSandbox is already closed');
        let count = 0;
        for (const entry of this.workspace.listFiles()) {
            const dest = assertContainedPath(this.projectedPath, entry.path);
            const fileData = await this.workspace.getFile(entry.path);
            if (!fileData) continue;
            await fs.promises.mkdir(path.dirname(dest), { recursive: true });
            await fs.promises.writeFile(dest, fileData.content, { mode: entry.mode });
            count++;
        }
        return count;
    }

    public async syncFromPhysical(): Promise<BranchDelta[]> {
        if (this.closed) throw new Error('TaxisProjectedSandbox is already closed');
        const seen = new Set<string>();
        await this.collectDir(this.projectedPath, seen);
        for (const entry of this.workspace.listFiles()) {
            if (!seen.has(entry.path)) this.workspace.deleteFile(entry.path);
        }
        return this.workspace.diff();
    }

    private async collectDir(dir: string, seen: Set<string>): Promise<void> {
        const items = await fs.promises.readdir(dir, { withFileTypes: true });
        for (const item of items) {
            if (IGNORED_DIRS.has(item.name)) continue;
            const full = path.join(dir, item.name);
            if (item.isDirectory()) {
                await this.collectDir(full, seen);
                continue;
            }
            if (!item.isFile()) continue;
            const rel = path.relative(this.projectedPath, full).replace(/\\/g, '/');
            seen.add(rel);
            const bytes = await fs.promises.readFile(full);
            const existing = await this.workspace.getFile(rel);
            if (!existing || Buffer.compare(existing.content, bytes) !== 0) {
                await this.workspace.putFile(rel, bytes);
            }
        }
    }

    public async runCommand(
        command: string,
        args?: string[],
        options?: SandboxCommandOptions,
    ): Promise<SandboxExecutionResult> {
        if (this.closed) throw new Error('TaxisProjectedSandbox is already closed');
        return runInSandbox({ cwd: this.projectedPath, command, args, ...options });
    }

    public async verifyWithTaxis(
        command: string,
        timeoutMs = 30_000,
        authorityToken?: string,
    ): Promise<{ stdout: string; stderr: string; exitCode: number }> {
        if (this.closed) throw new Error('TaxisProjectedSandbox is already closed');
        if (!command || /[\0\r\n]/.test(command)) {
            throw new Error('Unsafe verify command rejected by Taxis worktree bridge');
        }
        if (!Number.isFinite(timeoutMs) || timeoutMs <= 0) {
            throw new Error(`Invalid verify timeoutMs rejected by Taxis bridge: ${timeoutMs}`);
        }
        const timeoutSecNum = Math.max(1, Math.ceil(timeoutMs / 1000));
        const args = ['verify', '--exec', command, '--timeout', String(timeoutSecNum)];
        const token = authorityToken ?? this.defaultAuthorityToken;
        if (token !== undefined) {
            args.push('--token', assertSafeArg('authorityToken', token));
        }
        args.push('--json');
        return this.runTaxisInWorktree(args, timeoutSecNum * 1000 + 2_000);
    }

    public async close(): Promise<void> {
        if (this.closed) return;
        this.closed = true;
        if (!this.cleanOnClose) return;
        try {
            await this.runTaxisInRepo(['worktree', 'remove', this.relativeWorktreePath, '--force']);
        } finally {
            await fs.promises.rm(this.projectedPath, { recursive: true, force: true });
        }
    }
}

/** Real Taxis OS worktree backend allocating Ring 0 isolated projections for Praxis cards. */
export class TaxisWorktreeBackend {
    private readonly repoRoot: string;
    private readonly taxisBinary: string;
    private readonly defaultTimeoutMs: number;
    private readonly execRunner: TaxisExecRunner;

    constructor(options: TaxisWorktreeBackendOptions) {
        this.repoRoot = path.resolve(options.repoRoot);
        this.taxisBinary = options.taxisBinary ?? 'taxis';
        this.defaultTimeoutMs = options.defaultTimeoutMs ?? 30_000;
        this.execRunner = options.execRunner ?? defaultExecRunner;
    }

    /** Materializes a Taxis worktree via CLI and returns a `ProjectedSandbox` bridge handle. */
    public async projectWorkspace(req: TaxisProjectionRequest): Promise<TaxisProjectedSandbox> {
        const { relTarget, projectedPath } = resolveRepoTarget(this.repoRoot, req.targetDir);
        const argv = buildWorktreeAddArgs(req, relTarget);
        const res = await this.execRunner(
            this.taxisBinary,
            argv,
            this.repoRoot,
            this.defaultTimeoutMs,
        );
        if (res.exitCode !== 0) {
            throw new Error(
                `taxis worktree add failed (${res.exitCode}): ${res.stderr || res.stdout}`,
            );
        }
        return new DefaultTaxisSandbox(
            projectedPath,
            relTarget,
            req.workspace,
            req.cleanOnClose ?? true,
            (args, ms) =>
                this.execRunner(this.taxisBinary, args, this.repoRoot, ms ?? this.defaultTimeoutMs),
            (args, ms) =>
                this.execRunner(this.taxisBinary, args, projectedPath, ms ?? this.defaultTimeoutMs),
            req.authorityToken,
        );
    }
}

/**
 * Factory creating a Ring 0 Taxis worktree projection backend instance.
 *
 * @param options - Backend repository root, binary path, timeout, and runner options.
 * @returns Configured `TaxisWorktreeBackend` instance.
 */
export function createTaxisWorktreeBackend(
    options: TaxisWorktreeBackendOptions,
): TaxisWorktreeBackend {
    return new TaxisWorktreeBackend(options);
}
