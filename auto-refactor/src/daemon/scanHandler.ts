/**
 * Module: Daemon — Warm/Diff Scan Handler
 * File Path: src/daemon/scanHandler.ts
 * Architecture Role: Daemon-side orchestration layer that wires long-lived assets into the
 *   shared Scanner pipeline, mirroring the cold-scan entry path.
 * Dependencies & Triggers: ../core/types, ../core/analyzer (Scanner, WorkerPoolManager,
 *   WarmSession, createWarmSession), ../core/cache and ../core/logger; triggered per `scan` /
 *   `scan_diff` frame by ./server, which also uses the exported default context factory.
 * Responsibilities: Clone the resolved config and apply worker/parser overrides, select a
 *   cached or disabled CacheStore, create a per-scan Logger, run scanWithCache or scanWithDiff
 *   with the daemon's shared pools/session, deduplicate diff hints by file path, and stamp
 *   daemonUsed/daemonMs timings onto the returned stats.
 * Exit Semantics & Design Rationale: Async handlers await the shared pipeline and let errors
 *   propagate to the server, which turns them into SCAN_FAILED frames; loggers are closed when
 *   a run resolves. Reusing Scanner.scanWithCache/scanWithDiff (the same aggregation path as cold)
 *   makes warm results byte-equivalent by construction rather than a forked implementation.
 *
 * Assets: pools = persistent worker pools sharded by config fingerprint (T03);
 *   session = per-fingerprint per-file results (L1 hit means zero reads on a repeat scan);
 *   cache = one CacheStore per project, loaded once and kept in memory.
 */

import * as path from 'path';
import type {
    ScanConfig,
    ScanReport,
    DiffDeltaReport,
    WarmStats,
    DiffInput,
    DiffStats,
} from '../core/types';
import type { WarmSession } from '../core/analyzer';
import { Scanner, WorkerPoolManager, createWarmSession } from '../core/analyzer';
import { CacheStore } from '../core/cache';
import { resolveConfig } from '../core/config/config';
import { Logger } from '../core/logger';
import type { FastTrackVerdict } from '../core/pipeline/dualTrackPipeline';
import { executeDualTrack } from '../core/pipeline/dualTrackPipeline';
import { defaultASTSliceExtractor } from '../core/router/slice-extractor';

/**
 * Long-lived daemon assets shared by every scan request: persistent worker pools, the
 * per-fingerprint warm session, and a memoized per-project cache factory.
 */
export interface DaemonScanContext {
    pools: WorkerPoolManager;
    session: WarmSession;
    getCache(root: string, cacheDir?: string): CacheStore;
    settleCaches(): Promise<void>;
}

/**
 * Per-request transport options taken from a scan/scan_diff frame; the handler applies them
 * only where it explicitly allows an override of the resolved config.
 */
export interface DaemonScanOptions {
    signal?: AbortSignal;
    cache: boolean;
    cacheDir?: string;
    cacheCustom?: boolean;
    workers?: number;
    parser?: string;
}

/**
 * Execute one warm scan against the daemon's shared pools and session.
 *
 * This routine is async: it awaits Scanner.scanWithCache, which reuses the persistent worker
 * pool and warm session, and it closes its per-call Logger before resolving. Each invocation
 * builds its own Logger and Scanner around a shallow config clone, so concurrent requests do
 * not race on handler state; the shared pool itself owns worker-level serialization.
 *
 * @param ctx - Daemon assets (worker pools, warm session, cache factory) shared across runs.
 * @param config - Fully resolved scan config; cloned by the handler, never mutated in place.
 * @param options - Transport overrides: cache toggle/dir/custom flag, a positive worker count
 *   and an optional `oxc`/`typescript` parser; unsupported values are ignored.
 * @returns A promise resolving to the aggregated report and stats stamped with daemonUsed and
 *   daemonMs; await it and handle rejection from the underlying scan.
 */
export async function handleScan(
    ctx: DaemonScanContext,
    config: ScanConfig,
    options: DaemonScanOptions,
): Promise<{ report: ScanReport; stats: WarmStats }> {
    const startTimeMs = Date.now();
    const cfg = { ...config, signal: options.signal } as ScanConfig;
    if (typeof options.workers === 'number' && options.workers > 0) cfg.workers = options.workers;
    if (options.parser === 'oxc' || options.parser === 'typescript') cfg.parser = options.parser;

    const cache = options.cache
        ? ctx.getCache(cfg.root, options.cacheDir)
        : new CacheStore(undefined, cfg.root, { disabled: true });

    const logger = new Logger(cfg.logLevel || 'silent', cfg.logFile);
    try {
        const scanner = new Scanner(cfg, logger);
        const result = await scanner.scanWithCache({
            cache,
            session: ctx.session,
            pool: ctx.pools,
            cacheCustom: options.cacheCustom === true,
        });

        result.stats.daemonUsed = true;
        result.stats.daemonMs = Date.now() - startTimeMs;
        return result;
    } finally {
        logger.close();
    }
}

/**
 * Build a deduplicated file-path-to-DiffInput map from raw diff inputs.
 *
 * @param diffs - Raw diff hint records.
 * @returns Map of relative file paths to validated DiffInput items.
 */
function buildDiffHintsMap(diffs: Array<Record<string, unknown>>): Map<string, DiffInput> {
    const diffHints = new Map<string, DiffInput>();
    for (const diffItem of diffs) {
        if (
            diffItem &&
            typeof diffItem.filePath === 'string' &&
            !diffHints.has(diffItem.filePath)
        ) {
            diffHints.set(diffItem.filePath, diffItem as unknown as DiffInput);
        }
    }
    return diffHints;
}

/**
 * Execute one daemon-side diff scan (scanDiff or scanDiffDelta) over the same shared assets.
 *
 * This routine is async: it awaits Scanner.scanWithDiff and closes its per-call Logger before
 * resolving. Concurrent callers may overlap; each keeps its own Logger, Scanner and config
 * clone, while the shared pool/session assets are the intended synchronization boundary. The
 * supplied diff hints are only read: duplicate filePaths collapse to the first-seen entry and
 * disk verification is on unless explicitly disabled.
 *
 * @param ctx - Daemon assets (worker pools, warm session, cache factory) shared across runs.
 * @param config - Fully resolved scan config; cloned before worker/parser overrides apply.
 * @param diffs - Raw diff hints (JSON-serialized DiffInput); entries without a string filePath
 *   are ignored and only the first entry per filePath contributes.
 * @param options - Per-request diff options; see the nested tags for each flag.
 * @param options.signal - Cooperative cancellation signal owned by the daemon request.
 * @param options.cache - When true, reuse the project CacheStore; false disables caching.
 * @param options.cacheDir - Optional cache directory override; defaults to the project cache.
 * @param options.cacheCustom - Forwards custom-cache permission to the cache layer.
 * @param options.workers - Positive worker count override; non-positive values are ignored.
 * @param options.parser - Parser override; only `oxc` and `typescript` are accepted.
 * @param options.verifyDiskContent - Keep disk-content verification on (default true).
 * @param options.delta - When true, report only the changed-file subset (scanDiffDelta).
 * @returns A promise resolving to the diff report and stats with daemonUsed/daemonMs set;
 *   await it and handle rejection from the underlying scan.
 */
export async function handleScanDiff(
    ctx: DaemonScanContext,
    config: ScanConfig,
    diffs: Array<Record<string, unknown>>,
    options: {
        signal?: AbortSignal;
        cache: boolean;
        cacheDir?: string;
        cacheCustom?: boolean;
        workers?: number;
        parser?: string;
        verifyDiskContent?: boolean;
        delta?: boolean;
    },
): Promise<{ report: ScanReport | DiffDeltaReport; stats: DiffStats }> {
    const startTimeMs = Date.now();
    const cfg = { ...config, signal: options.signal } as ScanConfig;
    if (typeof options.workers === 'number' && options.workers > 0) cfg.workers = options.workers;
    if (options.parser === 'oxc' || options.parser === 'typescript') cfg.parser = options.parser;

    const cache = options.cache
        ? ctx.getCache(cfg.root, options.cacheDir)
        : new CacheStore(undefined, cfg.root, { disabled: true });

    const logger = new Logger(cfg.logLevel || 'silent', cfg.logFile);
    try {
        const scanner = new Scanner(cfg, logger);
        const diffHints = buildDiffHintsMap(diffs);

        const baseOpts = {
            cache,
            session: ctx.session,
            pool: ctx.pools,
            cacheCustom: options.cacheCustom === true,
            diffHints,
            verifyDiskContent: options.verifyDiskContent !== false,
        };
        const result =
            options.delta === true
                ? await scanner.scanWithDiff({ ...baseOpts, deltaOnly: true })
                : await scanner.scanWithDiff({ ...baseOpts, deltaOnly: false });

        result.stats.daemonUsed = true;
        result.stats.daemonMs = Date.now() - startTimeMs;
        return { report: result.report, stats: result.stats as DiffStats };
    } finally {
        logger.close();
    }
}

/**
 * Execute an asymmetric Prefill-Decode disaggregated scan request.
 *
 * The fast verdict is awaited before the deep pass, so a caller receives the shallow decision
 * while the deep pass is still running unless `prefillOnly` suppresses it entirely.
 *
 * @param ctx - Daemon scan context supplying the warm session and cache store.
 * @param config - Scan configuration forwarded to the scanner and logger.
 * @param inputs - File pairs to analyse, each carrying the previous and current content.
 * @param options - Per-request overrides, all optional.
 * @param options.author - Attribution recorded on the produced report; omitted leaves it unset.
 * @param options.forceFull - Bypass the delta path even when a previous revision is known.
 * @param options.prefillOnly - Return after the fast verdict without awaiting the deep pass.
 * @returns Fast verdict, deep status with its issue count, and elapsed milliseconds.
 */
export async function handleAsymmetricScan(
    ctx: DaemonScanContext,
    config: ScanConfig,
    inputs: Array<{
        filePath: string;
        oldContent: string;
        newContent: string;
        lineBounds?: readonly [number, number];
    }>,
    options: {
        author?: string;
        forceFull?: boolean;
        prefillOnly?: boolean;
    } = {},
): Promise<{
    fastVerdict: FastTrackVerdict;
    deepStatus: string;
    deepIssuesCount: number;
    durationMs: number;
}> {
    const startTimeMs = Date.now();
    const hasExplicitCfg = Boolean(
        config && typeof config.concurrency === 'number' && config.analyzers,
    );
    const cfg = hasExplicitCfg
        ? { ...config }
        : resolveConfig({
              root: config?.root || process.cwd(),
              archetype: config?.archetype,
              cache: false,
              logLevel: config?.logLevel || 'silent',
          });
    const logger = new Logger(cfg.logLevel || 'silent', cfg.logFile);
    try {
        const scanner = new Scanner(cfg, logger);
        const exec = await executeDualTrack(scanner, inputs, {
            author: options.author,
            forceFull: options.forceFull,
            deferDeep: options.prefillOnly,
        });

        let deepStatus = 'SKIPPED';
        let deepIssuesCount = 0;
        if (!options.prefillOnly) {
            const deepVerdict = await exec.deepPromise;
            deepStatus = deepVerdict.status;
            deepIssuesCount = deepVerdict.deepIssues.length;
        }

        return {
            fastVerdict: exec.fastVerdict,
            deepStatus,
            deepIssuesCount,
            durationMs: Date.now() - startTimeMs,
        };
    } finally {
        logger.close();
    }
}

/**
 * Execute a localized AST slice audit request.
 *
 * @param filePath - Path of the file being audited; also selects the language adapter.
 * @param oldContent - Content before the edit, used as the slice baseline.
 * @param newContent - Content after the edit, compared slice by slice against the baseline.
 * @param changedLines - One-based line numbers known to have changed; when omitted the extractor
 *   derives the diff itself.
 * @returns Extracted slices plus the elapsed milliseconds spent on extraction.
 * ASYNC-CONCURRENCY: one daemon request owns the handler; the daemon serializes handlers per
 * cache root.
 */
export async function handleSliceAudit(
    filePath: string,
    oldContent: string,
    newContent: string,
    changedLines?: number[],
): Promise<{
    slices: ReturnType<typeof defaultASTSliceExtractor.extractSlices>;
    durationMs: number;
}> {
    const startTimeMs = Date.now();
    const slices = defaultASTSliceExtractor.extractSlices(
        filePath,
        oldContent,
        newContent,
        changedLines,
    );
    return {
        slices,
        durationMs: Date.now() - startTimeMs,
    };
}

/**
 * Build the default per-daemon scan context: one shared worker-pool manager, one warm
 * session, and a lazily created CacheStore per resolved cache directory.
 *
 * @returns A context whose `getCache(root, cacheDir)` memoizes by absolute cache directory
 *   (or `<root>/.auto-refactor-cache`) so repeat scans share the same in-memory instance.
 */
export function createDaemonContext(): DaemonScanContext {
    const pools = new WorkerPoolManager();
    const session: WarmSession = createWarmSession();
    const cacheByKey = new Map<string, CacheStore>();
    return {
        pools,
        session,
        async settleCaches(): Promise<void> {
            const results = await Promise.allSettled(
                [...cacheByKey.values()].map(async (cache) => {
                    await cache.settleAsync();
                    if (cache.lastFlushError !== undefined) throw cache.lastFlushError;
                }),
            );
            const failures = results.filter((result) => result.status === 'rejected');
            if (failures.length > 0) {
                const errors = failures.map((result) => result.reason);
                throw new AggregateError(
                    errors,
                    `Cache drain failed: ${errors.map(String).join('; ')}`,
                );
            }
        },
        getCache(root: string, cacheDir?: string): CacheStore {
            const key = cacheDir
                ? path.resolve(cacheDir)
                : path.join(path.resolve(root), '.auto-refactor-cache');
            let cacheStore = cacheByKey.get(key);
            if (!cacheStore) {
                cacheStore = new CacheStore(cacheDir, root);
                cacheByKey.set(key, cacheStore);
            }
            return cacheStore;
        },
    };
}
