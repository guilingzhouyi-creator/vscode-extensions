/**
 * Module: CLI — Self-Audit Git, Disk Snapshot & Signature Helpers
 * File Path: src/cli/self-audit-git.ts
 * Architecture Role: Provides filesystem baseline readers, atomic signature persistence, and
 *   git numstat / revision discovery for the self-audit baseline runner.
 * Dependencies & Triggers: Consumes `node:child_process`, `node:fs`, `node:path`, and
 *   `estimateChangedElocFromNumstat` from `../api`; imported by `self-audit-report` and
 *   `run-self-audit`.
 * Responsibilities:
 *   1. Define canonical self-audit output paths (`BASELINE_OUTPUT`, `BASELINE_AAS_OUTPUT`);
 *   2. Collect scanned source contents and read/write baseline and signature JSON files;
 *   3. Resolve current git revision and changed ELOC counters from `git diff --numstat`.
 * Exit Semantics & Design Rationale: Best-effort git/cache helpers degrade gracefully to `null`
 *   or empty values so isolated sandbox audits remain functional outside git worktrees.
 */

import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { estimateChangedElocFromNumstat, type ElocCounters } from '../api';
import type { FileMetric } from '../core/types';

const ENCODING_UTF8 = 'utf8';
const DIR_REPORTS = 'reports';
const FILE_BASELINE = 'self-audit-baseline.json';
const FILE_BASELINE_AAS = 'self-audit-baseline.aas.json';
const FILE_BASELINE_SIGNATURES = 'baseline-signatures.json';
const DIR_TRAJECTORY = '.refactor-trajectory';
const GIT_EXEC = 'git';
const GIT_DIFF_SUBCOMMAND = 'diff';
const GIT_REV_PARSE_SUBCOMMAND = 'rev-parse';
const GIT_NUMSTAT_FLAG = '--numstat';
const GIT_HEAD_REF = 'HEAD';
const GIT_HEAD_PARENT = 'HEAD~1';
const GIT_REF_PREFIX = 'ref: ';
const DIGEST_REVISION_LENGTH = 8;
const MIN_GIT_SHA_LENGTH = 7;
const UNKNOWN_REVISION = 'unknown';

/** Canonical workspace root (`auto-refactor/`) owning this self-audit CLI. */
export const SELF_AUDIT_ROOT = path.resolve(__dirname, '..', '..');

/** Canonical disk path for `reports/self-audit-baseline.json`. */
export const BASELINE_OUTPUT = path.join(SELF_AUDIT_ROOT, DIR_REPORTS, FILE_BASELINE);

/** Canonical disk path for `reports/self-audit-baseline.aas.json`. */
export const BASELINE_AAS_OUTPUT = path.join(SELF_AUDIT_ROOT, DIR_REPORTS, FILE_BASELINE_AAS);

/** Canonical directory path for `.refactor-trajectory`. */
export const TRAJECTORY_DIR = path.join(SELF_AUDIT_ROOT, DIR_TRAJECTORY);

/** Canonical path for `.refactor-trajectory/baseline-signatures.json`. */
export const BASELINE_SIGNATURES_FILE = path.join(TRAJECTORY_DIR, FILE_BASELINE_SIGNATURES);

/** Minimal baseline shape needed for prior score comparison and debt delta computation. */
export interface PreviousSelfAuditBaseline {
    readonly metrics?: {
        readonly compositeScore?: number;
        readonly byDebtTier?: {
            readonly critical: number;
            readonly high: number;
            readonly medium: number;
            readonly low: number;
        };
    };
    readonly tenDimensions?: Record<string, number>;
    readonly trajectory?: {
        readonly lifetime?: unknown;
        readonly isFirstBaseline?: boolean;
    };
}

/**
 * Reads and parses a JSON file when present, returning `null` when missing or malformed.
 *
 * @param filePath - Path to JSON file on disk.
 * @returns Parsed JSON value or `null`.
 */
export function readJsonFileIfExists<T>(filePath: string): T | null {
    try {
        if (!fs.existsSync(filePath)) return null;
        return JSON.parse(fs.readFileSync(filePath, ENCODING_UTF8)) as T;
    } catch {
        // intentional: missing or corrupt prior baseline/signature files fall back to clean run
        return null;
    }
}

/**
 * Collects source file text for each file recorded in `ScanReport.fileMetrics`.
 *
 * @param fileMetrics - Scanned file metric entries.
 * @param rootDir - Root directory for resolving relative paths.
 * @returns Array of `{ filePath, content }` records for ELOC fingerprinting.
 */
export function collectScannedFiles(
    fileMetrics: readonly FileMetric[] | undefined,
    rootDir: string = SELF_AUDIT_ROOT,
): Array<{ filePath: string; content: string }> {
    const scannedFilesList: Array<{ filePath: string; content: string }> = [];
    if (!Array.isArray(fileMetrics)) return scannedFilesList;
    for (const fileMetric of fileMetrics) {
        const rawEntry = fileMetric as FileMetric & {
            readonly file?: string;
            readonly filePath?: string;
        };
        const filePath = rawEntry.file ?? rawEntry.filePath;
        if (!filePath) continue;
        const absPath = path.isAbsolute(filePath) ? filePath : path.join(rootDir, filePath);
        try {
            if (fs.existsSync(absPath)) {
                scannedFilesList.push({
                    filePath,
                    content: fs.readFileSync(absPath, ENCODING_UTF8),
                });
            }
        } catch {
            // intentional: skip unreadable or transient files during source capture
        }
    }
    return scannedFilesList;
}

/**
 * Reads previous defect signatures from `.refactor-trajectory/baseline-signatures.json`
 * or falls back to `self-audit-baseline.aas.json`.
 *
 * @param signaturesPath - Path to `baseline-signatures.json`.
 * @param aasPath - Fallback path to `self-audit-baseline.aas.json`.
 * @returns Map of file paths to serialized signatures, or `null` when unavailable.
 */
export function readExistingBaselineSignatures(
    signaturesPath: string = BASELINE_SIGNATURES_FILE,
    aasPath: string = BASELINE_AAS_OUTPUT,
): Record<string, unknown> | null {
    const parsedSignatures = readJsonFileIfExists<{ files?: unknown }>(signaturesPath);
    if (
        parsedSignatures &&
        typeof parsedSignatures.files === 'object' &&
        parsedSignatures.files !== null
    ) {
        return parsedSignatures.files as Record<string, unknown>;
    }
    const prevAas = readJsonFileIfExists<{ files?: unknown }>(aasPath);
    if (prevAas && typeof prevAas.files === 'object' && prevAas.files !== null) {
        return prevAas.files as Record<string, unknown>;
    }
    return null;
}

/**
 * Persists serialized defect signatures into `<trajectoryDir>/baseline-signatures.json`.
 *
 * @param filesMap - Serialized per-file defect signature map.
 * @param revision - Short rules or git revision digest.
 * @param trajectoryDir - Target trajectory directory.
 */
export function writeBaselineSignatures(
    filesMap: Record<string, unknown>,
    revision: string,
    trajectoryDir: string = TRAJECTORY_DIR,
): void {
    try {
        if (!fs.existsSync(trajectoryDir)) {
            fs.mkdirSync(trajectoryDir, { recursive: true });
        }
        const payload = {
            timestamp: Date.now(),
            revision: revision || UNKNOWN_REVISION,
            files: filesMap,
        };
        const signaturesPath = path.join(trajectoryDir, FILE_BASELINE_SIGNATURES);
        fs.writeFileSync(signaturesPath, `${JSON.stringify(payload)}\n`, ENCODING_UTF8);
    } catch {
        // intentional: signature snapshot persistence is best-effort
    }
}

function runGitNumstat(rootDir: string, ref: string): string {
    try {
        return execFileSync(GIT_EXEC, [GIT_DIFF_SUBCOMMAND, GIT_NUMSTAT_FLAG, ref], {
            cwd: rootDir,
            encoding: ENCODING_UTF8,
            stdio: 'pipe',
        });
    } catch {
        // intentional: git diff may fail in shallow clones or without HEAD~1
        return '';
    }
}

/**
 * Estimates physical and semantic changed ELOC from `git diff --numstat`.
 *
 * @param rootDir - Working directory inside the git repository.
 * @returns Estimated diff ELOC counters or `undefined` when unavailable.
 */
export function estimateChangedEloc(
    rootDir: string = SELF_AUDIT_ROOT,
): Partial<ElocCounters> | undefined {
    try {
        const headDiff = runGitNumstat(rootDir, GIT_HEAD_REF);
        const rawNumstat =
            headDiff.trim().length > 0 ? headDiff : runGitNumstat(rootDir, GIT_HEAD_PARENT);
        return estimateChangedElocFromNumstat(rawNumstat);
    } catch {
        // intentional: fallback gracefully when numstat parsing fails
        return undefined;
    }
}

function readGitHeadFromDisk(rootDir: string): string | null {
    try {
        const gitDir = path.join(rootDir, '..', '.git');
        const headPath = path.join(gitDir, GIT_HEAD_REF);
        if (!fs.existsSync(headPath)) return null;
        const head = fs.readFileSync(headPath, ENCODING_UTF8).trim();
        if (!head.startsWith(GIT_REF_PREFIX)) {
            return head.length >= MIN_GIT_SHA_LENGTH ? head.slice(0, DIGEST_REVISION_LENGTH) : null;
        }
        const refPath = path.join(gitDir, head.slice(GIT_REF_PREFIX.length));
        if (!fs.existsSync(refPath)) return null;
        return fs.readFileSync(refPath, ENCODING_UTF8).trim().slice(0, DIGEST_REVISION_LENGTH);
    } catch {
        // intentional: fallback disk HEAD inspection is best-effort
        return null;
    }
}

/**
 * Resolves the short git HEAD SHA for `rootDir`, falling back to `.git/HEAD` inspection.
 *
 * @param rootDir - Directory to inspect.
 * @returns Truncated revision string or `null` when not in a git repository.
 */
export function getGitRevision(rootDir: string = SELF_AUDIT_ROOT): string | null {
    try {
        const output = execFileSync(GIT_EXEC, [GIT_REV_PARSE_SUBCOMMAND, '--short', GIT_HEAD_REF], {
            cwd: rootDir,
            encoding: ENCODING_UTF8,
            stdio: ['ignore', 'pipe', 'ignore'],
        }).trim();
        if (output.length > 0) return output.slice(0, DIGEST_REVISION_LENGTH);
    } catch {
        // intentional: fall back to direct .git/HEAD file lookup
    }
    return readGitHeadFromDisk(rootDir);
}
