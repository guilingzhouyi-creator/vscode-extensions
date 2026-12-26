/**
 * Module: CLI — Async Git Discovery & Safe File Reader for Slice Self-Gate
 * File Path: src/cli/self-gate-slice-git.ts
 * Architecture Role: Provides non-blocking `execFileAsync`-based git inspection (prefix, changed
 *   files, hunk line ranges, HEAD file contents) and safe async file reading for slice audits.
 * Dependencies & Triggers: Uses `node:child_process`, `node:fs`, `node:util`, and shared constants
 *   from `./self-gate-args`; consumed by `self-gate-slice-admission` and `self-gate-slice-helper`.
 * Responsibilities:
 *   1. Resolve repository relative prefix via `git rev-parse --show-prefix`.
 *   2. Discover modified/untracked trackable source paths without spawning blocking shells.
 *   3. Parse unified-0 diff hunk headers into changed 1-based line numbers and read HEAD blobs.
 * Exit Semantics & Design Rationale: Strictly async I/O (zero `*Sync` or `spawnSync`); degrades
 *   gracefully to empty lists/strings when git is unavailable or target is untracked.
 */

import * as cp from 'node:child_process';
import * as fs from 'node:fs';
import { promisify } from 'node:util';
import { checkPathExists, ENCODING_UTF8, LINE_SPLIT_RE } from './self-gate-args';

const execFileAsync = promisify(cp.execFile);

const CMD_REV_PARSE = 'rev-parse';
const CMD_DIFF = 'diff';
const CMD_STATUS = 'status';
const CMD_SHOW = 'show';

const HUNK_HEADER_RE = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;
const SOURCE_PATH_EXT_RE = /\.(ts|js|rs|py|gd)$/;
const RADIX_DECIMAL = 10;
const GIT_STATUS_PREFIX_LENGTH = 3;

function buildGitEnv(): NodeJS.ProcessEnv {
    return {
        ...process.env,
        GIT_TERMINAL_PROMPT: '0',
    };
}

function stripGitPrefix(gitFilePath: string, gitPrefix: string): string {
    const normalizedPath = gitFilePath.replace(/\\/g, '/');
    if (gitPrefix.length > 0 && normalizedPath.startsWith(gitPrefix)) {
        return normalizedPath.slice(gitPrefix.length);
    }
    return normalizedPath;
}

function isTrackableSourcePath(filePath: string): boolean {
    const inSourceDir =
        filePath.startsWith('src/') ||
        filePath.startsWith('scripts/') ||
        filePath.startsWith('crates/');
    return inSourceDir && SOURCE_PATH_EXT_RE.test(filePath);
}

function collectChangedPathsFromOutput(
    stdout: string | undefined,
    sliceOffset: number,
    gitPrefix: string,
    changed: Set<string>,
): void {
    if (!stdout) return;
    for (const line of stdout.split(LINE_SPLIT_RE)) {
        if (!line) continue;
        const raw = sliceOffset > 0 ? line.slice(sliceOffset) : line;
        const stripped = stripGitPrefix(raw.trim(), gitPrefix);
        if (stripped) changed.add(stripped);
    }
}

function appendHunkLines(row: string, lines: number[]): void {
    const match = HUNK_HEADER_RE.exec(row);
    if (!match) return;
    const start = parseInt(match[3], RADIX_DECIMAL);
    const count = match[4] !== undefined ? parseInt(match[4], RADIX_DECIMAL) : 1;
    for (let index = 0; index < count; index++) {
        lines.push(start + index);
    }
}

/**
 * Queries git for the current working directory prefix relative to the repository root.
 *
 * Concurrency: Reentrant async read-only git subprocess invocation.
 *
 * @param root - Working directory root to inspect.
 * @returns Normalized slash-terminated prefix, or empty string outside a subdirectory/repo.
 */
export async function getGitPrefix(root: string): Promise<string> {
    try {
        const { stdout } = await execFileAsync('git', [CMD_REV_PARSE, '--show-prefix'], {
            cwd: root,
            encoding: ENCODING_UTF8,
            env: buildGitEnv(),
        });
        return (stdout || '').trim().replace(/\\/g, '/');
    } catch {
        return '';
    }
}

/**
 * Discovers modified and untracked trackable source files under `root` asynchronously.
 *
 * Concurrency: Reentrant async read-only git inspection.
 *
 * @param root - Working directory root to inspect.
 * @param gitPrefix - Prefix returned by `getGitPrefix`.
 * @returns Unique relative paths within `src/`, `scripts/`, or `crates/`.
 */
export async function getGitChangedFiles(root: string, gitPrefix: string): Promise<string[]> {
    try {
        const env = buildGitEnv();
        const [diffOut, statusOut] = await Promise.all([
            execFileAsync('git', [CMD_DIFF, '--name-only', 'HEAD'], {
                cwd: root,
                encoding: ENCODING_UTF8,
                env,
            }),
            execFileAsync('git', [CMD_STATUS, '--porcelain'], {
                cwd: root,
                encoding: ENCODING_UTF8,
                env,
            }),
        ]);

        const changed = new Set<string>();
        collectChangedPathsFromOutput(diffOut.stdout, 0, gitPrefix, changed);
        collectChangedPathsFromOutput(
            statusOut.stdout,
            GIT_STATUS_PREFIX_LENGTH,
            gitPrefix,
            changed,
        );
        return Array.from(changed).filter(isTrackableSourcePath);
    } catch {
        return [];
    }
}

/**
 * Computes changed 1-based line numbers for `relPath` against `HEAD` via zero-context diff.
 *
 * Concurrency: Reentrant async read-only git diff invocation.
 *
 * @param root - Working directory root.
 * @param gitPrefix - Git subdirectory prefix.
 * @param relPath - File path relative to `root`.
 * @param currentContent - Current UTF-8 file contents used for full-file fallback.
 * @returns Array of changed line numbers (defaults to all lines for untracked files).
 */
export async function getChangedLineNumbers(
    root: string,
    gitPrefix: string,
    relPath: string,
    currentContent: string,
): Promise<number[]> {
    const lineCount = currentContent.split(LINE_SPLIT_RE).length;
    try {
        const gitTarget = `${gitPrefix}${relPath}`;
        const { stdout } = await execFileAsync('git', [CMD_DIFF, '-U0', 'HEAD', '--', gitTarget], {
            cwd: root,
            encoding: ENCODING_UTF8,
            env: buildGitEnv(),
        });
        if (!stdout || stdout.trim().length === 0) {
            return Array.from({ length: lineCount }, (_, lineIndex) => lineIndex + 1);
        }
        const lines: number[] = [];
        for (const row of stdout.split(LINE_SPLIT_RE)) {
            appendHunkLines(row, lines);
        }
        return lines.length > 0 ? lines : [1];
    } catch {
        return Array.from({ length: lineCount }, (_, lineIndex) => lineIndex + 1);
    }
}

/**
 * Reads the committed `HEAD` contents of `relPath`, returning empty string if untracked.
 *
 * Concurrency: Reentrant async read-only git object lookup.
 *
 * @param root - Working directory root.
 * @param gitPrefix - Git subdirectory prefix.
 * @param relPath - File path relative to `root`.
 * @returns Committed file text at `HEAD`, or empty string on error/untracked path.
 */
export async function getHeadContent(
    root: string,
    gitPrefix: string,
    relPath: string,
): Promise<string> {
    try {
        const gitTarget = `${gitPrefix}${relPath}`;
        const { stdout } = await execFileAsync('git', [CMD_SHOW, `HEAD:${gitTarget}`], {
            cwd: root,
            encoding: ENCODING_UTF8,
            env: buildGitEnv(),
        });
        return stdout || '';
    } catch {
        return '';
    }
}

/**
 * Reads UTF-8 file text asynchronously if `absPath` exists on disk.
 *
 * Concurrency: Reentrant async filesystem read.
 *
 * @param absPath - Absolute filesystem path to read.
 * @returns File contents, or `null` if missing/unreadable.
 */
export async function readFileIfExists(absPath: string): Promise<string | null> {
    if (!(await checkPathExists(absPath))) return null;
    try {
        return await fs.promises.readFile(absPath, ENCODING_UTF8);
    } catch {
        return null;
    }
}
