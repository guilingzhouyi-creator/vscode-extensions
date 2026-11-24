/**
 * Module: Core Engine — Praxis LayerVFS Taxis Worktree Projection Backend
 * File Path: src/core/praxis/vfs/taxis-worktree-backend.ts
 * Architecture Role: Projects virtual LayerVFS agent workspaces onto Ring 0 Taxis OS worktrees
 *   (`taxis worktree add/remove`) and bridges `taxis verify --exec` sandbox verification.
 * Dependencies & Triggers: Uses node:child_process, node:fs, node:os, node:path, and
 *   ./projection/sandbox-runner; consumed by LayerVFS facade and Ring 1 orchestration.
 * Responsibilities: Enforce safe argv/path confinement, project workspace overlays onto real
 *   Taxis worktrees, execute bounded verification commands, and guarantee teardown cleanup.
 * Exit Semantics & Design Rationale: Uses direct execFile invocation with zero shell syntax;
 *   rejects traversal or leading-dash arguments fail-closed.
 */

import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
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

/** Projection request binding a LayerVFS workspace to a Ring 0 Taxis worktree branch tier. */
export interface TaxisProjectionRequest {
    workspace: LayerVFSWorkspace;
    branch: string;
    tier?: 'trunk' | 'cell' | 'card' | 'sub';
    targetDir?: string;
    cleanOnClose?: boolean;
}

/** Projected sandbox backed by a Ring 0 Taxis worktree with `taxis verify` helper. */
export interface TaxisProjectedSandbox extends ProjectedSandbox {
    verifyWithTaxis(
        command: string,
        timeoutMs?: number,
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
    if (!cleanRel || cleanRel.startsWith('/') || cleanRel.split('/').includes('..')) {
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

/** Ephemeral physical sandbox projected onto an isolated Taxis OS worktree. */
class DefaultTaxisSandbox implements TaxisProjectedSandbox {
    public readonly sandboxId = randomUUID();
    public readonly createdAtMs = Date.now();
    private closed = false;

    constructor(
        public readonly projectedPath: string,
        public readonly workspace: LayerVFSWorkspace,
        private readonly cleanOnClose: boolean,
        private readonly runTaxis: (
            args: readonly string[],
            ms?: number,
        ) => Promise<{ stdout: string; stderr: string; exitCode: number }>,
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
    ): Promise<{ stdout: string; stderr: string; exitCode: number }> {
        if (this.closed) throw new Error('TaxisProjectedSandbox is already closed');
        return this.runTaxis(['verify', '--exec', command, '--json'], timeoutMs);
    }

    public async close(): Promise<void> {
        if (this.closed) return;
        this.closed = true;
        if (!this.cleanOnClose) return;
        try {
            await this.runTaxis(['worktree', 'remove', this.projectedPath, '--force']);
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
        const branch = assertSafeArg('branch', req.branch);
        const tier = req.tier ?? 'card';
        const targetDir = req.targetDir
            ? path.resolve(assertSafeArg('targetDir', req.targetDir))
            : path.join(os.tmpdir(), `ar-taxis-wt-${randomUUID()}`);
        const argv = ['worktree', 'add', targetDir, '--branch', branch, '--tier', tier, '--json'];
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
            targetDir,
            req.workspace,
            req.cleanOnClose ?? true,
            (args, ms) =>
                this.execRunner(this.taxisBinary, args, targetDir, ms ?? this.defaultTimeoutMs),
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
