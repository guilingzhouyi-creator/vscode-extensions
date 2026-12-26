/**
 * Module: CLI — Governance Snapshot Diff Classifier & Timestamp Rollback
 * File Path: src/cli/trajectory-ledger-redact.ts
 * Architecture Role: Decides whether a post-audit change to
 *   `.refactor-trajectory/governance-supervisor.json` carries governance meaning or is only a
 *   write-time artefact (`lastUpdated`), rolling back timestamp-only dirty diffs while leaving
 *   semantic and unknown-field deltas intact.
 * Dependencies & Triggers: Consumes `node:child_process`, `node:fs`, `node:os`, `node:path`;
 *   invoked by `scripts/ps1/audit-all.ps1` and `scripts/sh/audit-all.sh` via `--revert-timestamp`.
 * Responsibilities:
 *   1. Read working-tree and committed `HEAD` snapshots once per classification/revert pass;
 *   2. Classify the delta as `absent`, `timestamp-only`, or `semantic` (including unknown keys);
 *   3. Roll back `lastUpdated` only when classification is `timestamp-only`;
 *   4. Provide `--self-test` and `--root` CLI execution with fail-closed parse errors.
 * Exit Semantics & Design Rationale: Exits 0 when classification/rollback completes (or when
 *   git HEAD is absent, classifying fail-closed as `semantic` without mutating disk); exits 1
 *   when working-tree JSON is malformed, non-object, fails write, or `--self-test` fails.
 */

import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

const DEFAULT_REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const KEY_LAST_UPDATED = 'lastUpdated';
const ENCODING_UTF8 = 'utf8';
const GIT_SHOW_SUBCOMMAND = 'show';
const FLAG_SELF_TEST = '--self-test';
const FLAG_REVERT_TIMESTAMP = '--revert-timestamp';
const FLAG_ROOT = '--root';
const SELF_TEST_PREFIX = 'snapshot-redact-';
const SELF_TEST_TS_OLD = '2026-01-01T00:00:00.000Z';
const SELF_TEST_TS_NEW = '2026-02-02T00:00:00.000Z';
const SUMMARY_NO_CHANGE = '治理快照无变更';
const SUMMARY_TIMESTAMP_ONLY = '治理快照仅时间戳变化';
const SELF_TEST_BASELINE: SnapshotRecord = { lastUpdated: SELF_TEST_TS_OLD, activeIncidents: 0 };

/** Snapshot relative path using POSIX forward slashes for `git show HEAD:<path>`. */
export const SNAPSHOT_POSIX_PATH = 'auto-refactor/.refactor-trajectory/governance-supervisor.json';

/** Snapshot relative path under the workspace root (platform separators). */
export const SNAPSHOT_RELATIVE_PATH = path.join(...SNAPSHOT_POSIX_PATH.split('/'));

/** Classification label when snapshot is missing or identical to HEAD. */
export const KIND_ABSENT = 'absent' as const;

/** Classification label when only `lastUpdated` differs from HEAD. */
export const KIND_TIMESTAMP_ONLY = 'timestamp-only' as const;

/** Classification label when any semantic/unknown field differs or HEAD is absent. */
export const KIND_SEMANTIC = 'semantic' as const;

/** Fields whose change is a governance fact rather than a write-time artefact. */
export const SEMANTIC_KEYS = Object.freeze([
    'version',
    'projectProfile',
    'learnedWeights',
    'activeIncidents',
    'demotedRules',
    'boostedPatterns',
    'evolutionStepsCount',
] as const);

const KNOWN_SEMANTIC_KEY_SET: ReadonlySet<string> = new Set<string>(SEMANTIC_KEYS);

/** Union of snapshot diff classifications. */
export type SnapshotDiffKind =
    typeof KIND_ABSENT | typeof KIND_TIMESTAMP_ONLY | typeof KIND_SEMANTIC;

/** Parsed governance supervisor JSON object shape. */
export type SnapshotRecord = Record<string, unknown>;

/** Result of classifying working-tree snapshot changes against `HEAD`. */
export interface SnapshotClassification {
    readonly kind: SnapshotDiffKind;
    readonly changedKeys: string[];
    readonly exists: boolean;
}

/** Output sink callbacks and optional git reader for CLI invocation and testing. */
export interface RedactCliWriters {
    readonly stdout?: (line: string) => void;
    readonly stderr?: (line: string) => void;
    readonly readHeadRaw?: (repoRoot: string) => string | null;
}

interface SnapshotInspectionState {
    readonly workingPath: string;
    readonly workingRaw: string | null;
    readonly working: SnapshotRecord | null;
    readonly committed: SnapshotRecord | null;
    readonly classification: SnapshotClassification;
}

function isPlainRecord(candidate: unknown): candidate is SnapshotRecord {
    return typeof candidate === 'object' && candidate !== null && !Array.isArray(candidate);
}

function readSnapshotSource(filePath: string): {
    readonly raw: string | null;
    readonly parsed: SnapshotRecord | null;
} {
    if (!fs.existsSync(filePath)) return { raw: null, parsed: null };
    const raw = fs.readFileSync(filePath, ENCODING_UTF8);
    const parsed: unknown = JSON.parse(raw);
    if (parsed === null) return { raw, parsed: null };
    if (!isPlainRecord(parsed)) throw new Error('governance-supervisor.json must be a JSON object');
    return { raw, parsed };
}

function readHeadRawFromGit(repoRoot: string): string | null {
    try {
        return execFileSync('git', [GIT_SHOW_SUBCOMMAND, `HEAD:${SNAPSHOT_POSIX_PATH}`], {
            cwd: repoRoot,
            encoding: ENCODING_UTF8,
            stdio: ['ignore', 'pipe', 'ignore'],
        });
    } catch {
        // intentional: untracked snapshot or missing git history fails closed as semantic
        return null;
    }
}

function readHeadSnapshot(
    repoRoot: string,
    readHeadRaw: (root: string) => string | null,
): SnapshotRecord | null {
    const raw = readHeadRaw(repoRoot);
    if (raw === null) return null;
    try {
        const parsed: unknown = JSON.parse(raw);
        return isPlainRecord(parsed) ? parsed : null;
    } catch {
        // intentional: corrupt HEAD JSON fails closed as semantic
        return null;
    }
}

function collectExtraSnapshotKeys(committed: SnapshotRecord, working: SnapshotRecord): string[] {
    const extraKeys = new Set<string>();
    for (const key of [...Object.keys(committed), ...Object.keys(working)]) {
        if (!KNOWN_SEMANTIC_KEY_SET.has(key) && key !== KEY_LAST_UPDATED) extraKeys.add(key);
    }
    return Array.from(extraKeys).sort();
}

/**
 * Collects semantic and unknown keys whose serialized values differ between two snapshots.
 *
 * Preserves canonical `SEMANTIC_KEYS` order first, then appends any changed unknown keys
 * (sorted lexicographically, excluding `lastUpdated`) so unknown mutations fail closed.
 *
 * @param committed - Snapshot object from `HEAD`.
 * @param working - Snapshot object from the working tree.
 * @returns Differing key names, empty when all non-timestamp fields match.
 */
export function collectSemanticDelta(
    committed: SnapshotRecord | null,
    working: SnapshotRecord | null,
): string[] {
    if (committed === null || working === null) return [];
    const changed: string[] = [];
    for (const key of [...SEMANTIC_KEYS, ...collectExtraSnapshotKeys(committed, working)]) {
        if (JSON.stringify(committed[key]) !== JSON.stringify(working[key])) changed.push(key);
    }
    return changed;
}

function buildClassification(
    committed: SnapshotRecord | null,
    working: SnapshotRecord | null,
): SnapshotClassification {
    if (working === null) return { kind: KIND_ABSENT, changedKeys: [], exists: false };
    if (committed === null)
        return { kind: KIND_SEMANTIC, changedKeys: [...SEMANTIC_KEYS], exists: true };
    const changedKeys = collectSemanticDelta(committed, working);
    if (changedKeys.length > 0) return { kind: KIND_SEMANTIC, changedKeys, exists: true };
    const kind = committed.lastUpdated !== working.lastUpdated ? KIND_TIMESTAMP_ONLY : KIND_ABSENT;
    return { kind, changedKeys: [], exists: true };
}

function inspectSnapshotState(
    repoRoot: string,
    readHeadRaw: (root: string) => string | null = readHeadRawFromGit,
): SnapshotInspectionState {
    const workingPath = path.join(repoRoot, SNAPSHOT_RELATIVE_PATH);
    const { raw: workingRaw, parsed: working } = readSnapshotSource(workingPath);
    const committed = working === null ? null : readHeadSnapshot(repoRoot, readHeadRaw);
    return {
        workingPath,
        workingRaw,
        working,
        committed,
        classification: buildClassification(committed, working),
    };
}

function writeAtomicSnapshot(targetPath: string, payload: string, mode: number): void {
    const stagingPath = `${targetPath}.${process.pid}.${Date.now()}.staging`;
    try {
        fs.writeFileSync(stagingPath, payload, { encoding: ENCODING_UTF8, mode });
        fs.renameSync(stagingPath, targetPath);
    } catch (error: unknown) {
        if (fs.existsSync(stagingPath)) fs.unlinkSync(stagingPath);
        throw error;
    }
}

function applyTimestampRollback(state: SnapshotInspectionState): boolean {
    const { classification, committed, working, workingPath, workingRaw } = state;
    if (classification.kind !== KIND_TIMESTAMP_ONLY || !committed || !working || !workingRaw) {
        return false;
    }
    if (!fs.existsSync(workingPath) || fs.readFileSync(workingPath, ENCODING_UTF8) !== workingRaw) {
        return false;
    }
    const payload = `${JSON.stringify({ ...working, lastUpdated: committed.lastUpdated }, null, 2)}\n`;
    writeAtomicSnapshot(workingPath, payload, fs.statSync(workingPath).mode);
    return true;
}

/**
 * Classifies the working-tree `governance-supervisor.json` delta against `HEAD`.
 *
 * @param repoRoot - Repository root path; defaults to the workspace root owning this CLI.
 * @returns Structured diff classification (`absent`, `timestamp-only`, or `semantic`).
 */
export function classifySnapshotDiff(repoRoot: string = DEFAULT_REPO_ROOT): SnapshotClassification {
    return inspectSnapshotState(repoRoot).classification;
}

/**
 * Restores `lastUpdated` to its committed `HEAD` value when the delta is `timestamp-only`.
 *
 * @param repoRoot - Repository root path; defaults to the workspace root owning this CLI.
 * @returns True when `lastUpdated` was restored on disk; false otherwise.
 */
export function revertTimestampOnly(repoRoot: string = DEFAULT_REPO_ROOT): boolean {
    return applyTimestampRollback(inspectSnapshotState(repoRoot));
}

/**
 * Runs the three-fixture self test validating timestamp-only, semantic, and absent deltas.
 *
 * @returns True when every fixture classifies as expected.
 */
export function runSelfTest(): boolean {
    const sandboxDir = fs.mkdtempSync(path.join(os.tmpdir(), SELF_TEST_PREFIX));
    try {
        const snapshotPath = path.join(sandboxDir, SNAPSHOT_RELATIVE_PATH);
        fs.mkdirSync(path.dirname(snapshotPath), { recursive: true });
        fs.writeFileSync(
            snapshotPath,
            JSON.stringify({ ...SELF_TEST_BASELINE, lastUpdated: SELF_TEST_TS_NEW }),
        );
        const tsOnly =
            collectSemanticDelta(SELF_TEST_BASELINE, readSnapshotSource(snapshotPath).parsed)
                .length === 0;
        const semantic =
            collectSemanticDelta(SELF_TEST_BASELINE, {
                ...SELF_TEST_BASELINE,
                activeIncidents: 2,
            }).join(',') === SEMANTIC_KEYS[3];
        fs.rmSync(snapshotPath);
        return tsOnly && semantic && readSnapshotSource(snapshotPath).parsed === null;
    } finally {
        fs.rmSync(sandboxDir, { recursive: true, force: true });
    }
}

/**
 * Formats a concise human-readable audit summary line for a snapshot classification.
 *
 * @param classification - Output from `classifySnapshotDiff`.
 * @returns Localized summary line matching downstream `audit-all` expectations.
 */
export function formatClassification(classification: SnapshotClassification): string {
    if (classification.kind === KIND_ABSENT) return SUMMARY_NO_CHANGE;
    if (classification.kind === KIND_TIMESTAMP_ONLY) return SUMMARY_TIMESTAMP_ONLY;
    return `治理快照含语义变更: ${classification.changedKeys.join(', ')}`;
}

export { formatClassification as describeClassification };

function resolveRootFlag(args: readonly string[]): string {
    const prefix = `${FLAG_ROOT}=`;
    for (let i = 0; i < args.length; i++) {
        const token = args[i];
        if (token.startsWith(prefix) && token.length > prefix.length) {
            return path.resolve(token.slice(prefix.length));
        }
        if (token === FLAG_ROOT && args[i + 1]) return path.resolve(args[i + 1]);
    }
    return DEFAULT_REPO_ROOT;
}

function emitTimestampRevertOutcome(
    state: ReturnType<typeof inspectSnapshotState>,
    stdout: (line: string) => void,
): void {
    if (!applyTimestampRollback(state)) {
        stdout('治理快照已变化，跳过时间戳回滚');
        return;
    }
    stdout('治理快照仅时间戳变化，已回滚');
    stdout('✔ lastUpdated restored to the committed value');
}

/**
 * Executes the trajectory snapshot redaction/rollback CLI command in-process using a single
 * snapshot inspection pass.
 *
 * @param args - CLI argument tokens (`--self-test`, `--revert-timestamp`, `--root`).
 * @param writers - Optional stdout/stderr writers and git reader for isolated testing.
 * @returns Exit code 0 on success or 1 on parse/write/self-test failure.
 */
export function runTrajectoryRedactCli(
    args: readonly string[],
    writers?: RedactCliWriters,
): number {
    const stdout = writers?.stdout ?? ((line) => process.stdout.write(`${line}\n`));
    const stderr = writers?.stderr ?? ((line) => process.stderr.write(`${line}\n`));
    if (args.includes(FLAG_SELF_TEST)) {
        const selfTestPassed = runSelfTest();
        stdout(
            selfTestPassed ? '✔ snapshot diff classifier self-test passed' : '✖ self-test failed',
        );
        return selfTestPassed ? 0 : 1;
    }
    try {
        const state = inspectSnapshotState(
            resolveRootFlag(args),
            writers?.readHeadRaw ?? readHeadRawFromGit,
        );
        if (
            state.classification.kind === KIND_TIMESTAMP_ONLY &&
            args.includes(FLAG_REVERT_TIMESTAMP)
        ) {
            emitTimestampRevertOutcome(state, stdout);
            return 0;
        }
        stdout(formatClassification(state.classification));
        return 0;
    } catch (error: unknown) {
        const message = error instanceof Error ? error.message : String(error);
        stderr(`✖ snapshot classification failed: ${message}`);
        return 1;
    }
}

if (require.main === module) {
    process.exit(runTrajectoryRedactCli(process.argv.slice(2)));
}
