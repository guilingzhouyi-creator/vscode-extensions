/**
 * Module: Verification Helper — Baseline History Persistence & Report Formatting
 * File Path: scripts/lib/bench-baselines-report.ts
 * Architecture Role: Manages atomic reads/writes of `scripts/bench-history.json` and renders
 *     human-readable or `--json` Stage 1-4 benchmark summaries.
 * Dependencies & Triggers: Uses Node `child_process`, `fs`, `os`, and `path`; consumed by
 *     `scripts/bench-baselines.ts`.
 * Responsibilities: Load and validate history entries (backing up corrupt files), append or
 *     update entries atomically, route progress messages away from stdout in `--json` mode,
 *     and format Stage 4 / summary tables.
 * Exit Semantics & Design Rationale: Atomic staging-file renames protect `bench-history.json`
 *     against partial writes; JSON formatting preserves exact schema fields and rounding.
 */

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ROOT, type BenchmarkOptions } from './bench-baselines-corpus';
import type { ProfileMetrics } from './bench-baselines-profile';

/** Combined benchmark metrics persisted to `scripts/bench-history.json`. */
export interface BenchmarkMetrics extends ProfileMetrics {
    new300: number;
    mixed300: number | null;
    newBig: number;
    mixedBig: number | null;
}

/** Stage 1 equivalence gate outcome summary. */
export interface Stage1ValidationResult {
    passed: number;
    total: number;
    skipped: boolean;
}

/** Canonical path to the tracked baseline history file. */
export const HISTORY_FILE = path.join(ROOT, 'scripts', 'bench-history.json');

/**
 * Emit progress lines to stdout, or to stderr when `--json` reserves stdout for JSON output.
 *
 * @param jsonMode - True when `--json` mode is active.
 * @param args - Message arguments to print.
 * @returns Nothing.
 */
export function printProgressMessage(jsonMode: boolean, ...args: unknown[]): void {
    if (jsonMode) process.stderr.write(`${args.join(' ')}\n`);
    else console.log(...args);
}

function writeFileAtomic(targetFile: string, filePayload: string): void {
    const stagingFilePath = `${targetFile}.staging-${Date.now()}`;
    fs.writeFileSync(stagingFilePath, filePayload, 'utf8');
    fs.renameSync(stagingFilePath, targetFile);
}

/**
 * Load recorded benchmark history entries, backing up malformed JSON files safely.
 *
 * @param file - Path to `bench-history.json`.
 * @returns Parsed array of historical benchmark metric entries (empty when missing or invalid).
 */
export function loadHistory(file: string): BenchmarkMetrics[] {
    if (!fs.existsSync(file)) return [];
    try {
        const raw = fs.readFileSync(file, 'utf8');
        const historyPayload = JSON.parse(raw) as { entries?: unknown };
        if (historyPayload && Array.isArray(historyPayload.entries)) {
            return historyPayload.entries as BenchmarkMetrics[];
        }
        throw new Error('invalid shape (missing entries array)');
    } catch (err) {
        const bak = `${file}.bak-${Date.now()}`;
        try {
            fs.copyFileSync(file, bak);
        } catch {
            /* backup best-effort */
        }
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(
            `[bench-baselines] bench-history.json 损坏（${msg}），备份为 ${path.basename(bak)}，以空历史继续`,
        );
        return [];
    }
}

/**
 * Atomically persist the full history array to disk.
 *
 * @param file - Target `bench-history.json` path.
 * @param entries - Ordered benchmark history entries to serialize.
 * @returns Nothing.
 */
export function saveHistory(file: string, entries: readonly BenchmarkMetrics[]): void {
    writeFileAtomic(file, `${JSON.stringify({ schemaVersion: 1, entries }, null, 2)}\n`);
}

function getCommit(): string | null {
    try {
        const gitResult = spawnSync('git', ['rev-parse', '--short', 'HEAD'], {
            cwd: ROOT,
            encoding: 'utf8',
        });
        return gitResult.status === 0 && gitResult.stdout ? gitResult.stdout.trim() : null;
    } catch {
        return null;
    }
}

/**
 * Append a new run entry, or overwrite the most recent entry when `--update` is passed.
 *
 * @param entries - Mutable history array loaded from disk.
 * @param metrics - Newly measured Stage 2-4 metrics.
 * @param opts - Parsed CLI options recorded under `flags`.
 * @returns The mutated `entries` array.
 */
export function recordRun(
    entries: BenchmarkMetrics[],
    metrics: BenchmarkMetrics,
    opts: BenchmarkOptions,
): BenchmarkMetrics[] {
    const entry = {
        date: new Date().toISOString(),
        commit: getCommit(),
        new300: metrics.new300,
        mixed300: metrics.mixed300,
        newBig: metrics.newBig,
        mixedBig: metrics.mixedBig,
        createSourceFile: metrics.createSourceFile,
        parseTs: metrics.parseTs,
        mapTs: metrics.mapTs,
        parseOxc: metrics.parseOxc,
        mapOxc: metrics.mapOxc,
        runStreaming: metrics.runStreaming,
        materializationRatio: metrics.materializationRatio,
        env: { node: process.version, os: process.platform, cpu: `${os.cpus().length} logical` },
        flags: {
            files: opts.files,
            iterations: opts.iterations,
            workers: opts.workers,
            bigFiles: opts.bigFiles,
            bigLines: opts.bigLines,
            parser: opts.parser,
        },
    };
    if (opts.update && entries.length > 0) entries[entries.length - 1] = entry;
    else entries.push(entry);
    return entries;
}

function formatDeltaPercentage(currentVal: number | null, referenceVal: number | null): string {
    if (currentVal == null || referenceVal == null || referenceVal === 0) return '-';
    const deltaFraction = (currentVal - referenceVal) / referenceVal;
    return `${deltaFraction >= 0 ? '+' : ''}${(deltaFraction * 100).toFixed(1)}%`;
}

/**
 * Format the single-line Stage 4 profiling summary.
 *
 * @param profileRecord - Stage 4 parser and traversal timing measurements.
 * @returns Pipe-delimited summary string.
 */
export function formatProfileLine(profileRecord: ProfileMetrics): string {
    const formatDuration = (val: number | null) => (val == null ? 'n/a' : `${val.toFixed(1)}ms`);
    const parts = [
        `createSourceFile ${formatDuration(profileRecord.createSourceFile)}`,
        `parse+map ${formatDuration(profileRecord.parseTs)}`,
        `mapNode ${formatDuration(profileRecord.mapTs)}`,
    ];
    if (profileRecord.parseOxc != null) {
        parts.push(`parseSync(oxc) ${formatDuration(profileRecord.parseOxc)}`);
    }
    if (profileRecord.mapOxc != null) parts.push(`mapOxc ${formatDuration(profileRecord.mapOxc)}`);
    parts.push(`runStreaming ${formatDuration(profileRecord.runStreaming)}`);
    if (profileRecord.materializationRatio != null) {
        parts.push(`物化占比 ${Math.round(profileRecord.materializationRatio * 100)}%`);
    }
    return parts.join(' | ');
}

/**
 * Print the aligned human-readable metric comparison table.
 *
 * @param metrics - Newly measured metrics for the current run.
 * @param history - Full history array (including the newly appended current entry).
 * @returns Nothing.
 */
export function printHuman(metrics: BenchmarkMetrics, history: readonly BenchmarkMetrics[]): void {
    const last = history.length >= 2 ? history[history.length - 2] : null;
    const first = history.length >= 1 ? history[0] : null;
    const formatVal = (val: number | null) => (val == null ? '-' : val.toFixed(1));
    console.log('------------------------------------------------------------');
    console.log(
        'metric'.padEnd(18) +
            '本次'.padStart(10) +
            '上次'.padStart(10) +
            'Δ(上次)'.padStart(10) +
            '首次'.padStart(10) +
            'Δ(首次)'.padStart(10),
    );
    const metricKeys = [
        'new300',
        'mixed300',
        'newBig',
        'mixedBig',
        'createSourceFile',
        'mapTs',
        'parseOxc',
        'runStreaming',
    ] as const;
    for (const key of metricKeys) {
        const currentMetric = metrics[key];
        const lastMetric = last ? last[key] : null;
        const firstMetric = first ? first[key] : null;
        console.log(
            key.padEnd(18) +
                formatVal(currentMetric).padStart(10) +
                formatVal(lastMetric).padStart(10) +
                formatDeltaPercentage(currentMetric, lastMetric).padStart(10) +
                formatVal(firstMetric).padStart(10) +
                formatDeltaPercentage(currentMetric, firstMetric).padStart(10),
        );
    }
    console.log('------------------------------------------------------------');
}

function calculateSpeedupRatio(
    mixedTiming: number | null,
    newerTiming: number | null,
): number | null {
    if (mixedTiming == null || !newerTiming) return null;
    return Math.round((mixedTiming / newerTiming) * 100) / 100;
}

/**
 * Emit the structured JSON report consumed by baseline automation callers.
 *
 * @param metrics - Newly measured metrics for the current run.
 * @param history - Full history array (including the newly appended current entry).
 * @param validate - Stage 1 validation pass/skip summary.
 * @returns Nothing.
 */
export function printJson(
    metrics: BenchmarkMetrics,
    history: readonly BenchmarkMetrics[],
    validate: Stage1ValidationResult,
): void {
    const last = history.length >= 2 ? history[history.length - 2] : null;
    const first = history.length >= 1 ? history[0] : null;
    const calculateDelta = (currentVal: number | null, referenceVal: number | null) => {
        if (currentVal == null || referenceVal == null || referenceVal === 0) return null;
        return Math.round(((currentVal - referenceVal) / referenceVal) * 1000) / 1000;
    };
    const roundToHundredths = (val: number | null) =>
        val == null ? null : Math.round(val * 100) / 100;
    const out = {
        ok: true,
        date: new Date().toISOString(),
        stages: {
            validate: {
                passed: validate.passed,
                total: validate.total,
                ...(validate.skipped ? { skipped: true } : {}),
            },
            standard: {
                new300: roundToHundredths(metrics.new300),
                mixed300: roundToHundredths(metrics.mixed300),
                speedup: calculateSpeedupRatio(metrics.mixed300, metrics.new300),
            },
            big: {
                newBig: roundToHundredths(metrics.newBig),
                mixedBig: roundToHundredths(metrics.mixedBig),
                speedup: calculateSpeedupRatio(metrics.mixedBig, metrics.newBig),
            },
            profile: {
                createSourceFile: roundToHundredths(metrics.createSourceFile),
                parseTs: roundToHundredths(metrics.parseTs),
                mapTs: roundToHundredths(metrics.mapTs),
                parseOxc: roundToHundredths(metrics.parseOxc),
                mapOxc: roundToHundredths(metrics.mapOxc),
                runStreaming: roundToHundredths(metrics.runStreaming),
                materializationRatio:
                    metrics.materializationRatio == null
                        ? null
                        : roundToHundredths(metrics.materializationRatio),
            },
        },
        deltas: {
            new300: {
                vsLast: calculateDelta(metrics.new300, last ? last.new300 : null),
                vsFirst: calculateDelta(metrics.new300, first ? first.new300 : null),
            },
            newBig: {
                vsLast: calculateDelta(metrics.newBig, last ? last.newBig : null),
                vsFirst: calculateDelta(metrics.newBig, first ? first.newBig : null),
            },
        },
        historyPath: 'scripts/bench-history.json',
        historyEntries: history.length,
    };
    process.stdout.write(`${JSON.stringify(out, null, 2)}\n`);
}
