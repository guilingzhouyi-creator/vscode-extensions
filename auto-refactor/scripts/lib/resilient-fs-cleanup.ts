/**
 * Module: Verification Utility — Windows-Resilient Temporary Directory Cleanup
 * File Path: auto-refactor/scripts/lib/resilient-fs-cleanup.ts
 * Architecture Role: Shared synchronous removal helper for verification harnesses that create
 *   and tear down scratch workspaces under parallel audit-all load on Windows.
 * Dependencies & Triggers: Uses Node.js built-in `fs` and `Atomics.wait` on a 4-byte
 *   `SharedArrayBuffer`.
 * Responsibilities:
 *   1. Delegate recursive removal to `fs.rmSync` with `maxRetries: 6` and `retryDelay: 40`;
 *   2. Retry synchronously with bounded 50..250 ms `Atomics.wait` backoff on transient Windows
 *      file-lock error codes (`EPERM`, `EBUSY`, `ENOTEMPTY`);
 *   3. Treat `ENOENT` as already-cleaned and rethrow unexpected non-transient failures.
 * Exit Semantics & Design Rationale: Throws on non-transient errors or retry exhaustion so real
 *   permission defects are never masked.
 */
import { rmSync, type RmOptions } from 'node:fs';

const TRANSIENT_LOCK_CODES = new Set(['EPERM', 'EBUSY', 'ENOTEMPTY']);
const BACKOFF_MS = Object.freeze([50, 100, 150, 200, 250]);
const WAIT_SIGNAL = new Int32Array(new SharedArrayBuffer(4));
const DEFAULT_RM_OPTIONS = Object.freeze({
    recursive: true,
    force: true,
    maxRetries: 6,
    retryDelay: 40,
});

/**
 * Resolves normalized removal options with resilient retry defaults.
 * @param options - Optional caller overrides for `fs.rmSync`.
 * @returns Effective removal options.
 */
function resolveRmOptions(options?: RmOptions): RmOptions {
    if (!options || typeof options !== 'object') return DEFAULT_RM_OPTIONS;
    const { recursive, force, maxRetries, retryDelay } = DEFAULT_RM_OPTIONS;
    return {
        recursive: options.recursive === undefined ? recursive : options.recursive,
        force: options.force === undefined ? force : options.force,
        maxRetries: options.maxRetries === undefined ? maxRetries : options.maxRetries,
        retryDelay: options.retryDelay === undefined ? retryDelay : options.retryDelay,
    };
}

/**
 * Removes a file or directory synchronously with bounded Windows transient handle retries.
 *
 * Under multi-way parallel test execution on Windows, antivirus scanners, search indexers,
 * or recently exited child processes can briefly hold handles after `fs.rmSync` exhausts its
 * built-in retries. The outer backoff absorbs these transient handle conflicts while ignoring
 * `ENOENT`.
 *
 * @param targetPath - Path to file or temporary directory to remove.
 * @param options - Optional overrides for `fs.rmSync`.
 */
export function rmSyncWithRetry(targetPath: string, options?: RmOptions): void {
    if (!targetPath || typeof targetPath !== 'string') {
        throw new TypeError('rmSyncWithRetry requires a non-empty targetPath string');
    }

    const rmOptions = resolveRmOptions(options);
    for (let attempt = 0; attempt <= BACKOFF_MS.length; attempt += 1) {
        try {
            rmSync(targetPath, rmOptions);
            return;
        } catch (error) {
            const code = (error as NodeJS.ErrnoException | null)?.code;
            if (code === 'ENOENT') return;
            const delay = BACKOFF_MS[attempt];
            if (
                typeof code !== 'string' ||
                !TRANSIENT_LOCK_CODES.has(code) ||
                delay === undefined
            ) {
                throw error;
            }
            Atomics.wait(WAIT_SIGNAL, 0, 0, delay);
        }
    }
}
