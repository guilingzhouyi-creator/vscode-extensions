/**
 * Module: Daemon — Immutable Snapshot Config & Entry Validator
 * File Path: src/daemon/snapshot-validation.ts
 * Architecture Role: Fail-closed validation and Git-object hashing helpers for immutable
 *   `scan_snapshot` requests before execution by `./snapshot-handler`.
 * Dependencies & Triggers: Node crypto, ../core/types, ../core/config/config,
 *   ../core/review/source-snapshot, and ./protocol.
 * Responsibilities:
 *   1. Validate raw snapshot `ScanConfig` inputs and enforce explicit/valid archetypes;
 *   2. Decode caller-supplied UTF-8/base64 payloads and verify Git blob SHA-1 digests;
 *   3. Sanitize repository IDs and derive canonical tree SHA-1 hashes.
 * Exit Semantics & Design Rationale: Throws explicit error codes on bad paths, archetypes,
 *   or digest mismatches so invalid snapshots fail before entering workspace evaluation.
 */

import { createHash } from 'node:crypto';
import type { ProjectArchetype, ScanConfig } from '../core/types';
import { resolveConfig } from '../core/config/config';
import { assertSnapshotPath } from '../core/review/source-snapshot';
import type { SnapshotCaptureEntry, SnapshotFileMode } from '../core/review/source-snapshot';
import type { SnapshotScanEntryInput } from './protocol';

const VALID_ARCHETYPES = new Set<ProjectArchetype>([
    'demo',
    'web',
    'game',
    'library',
    'stdlib',
    'systems_runtime',
]);
const MAX_REPO_ID_CHARS = 128;
const DEFAULT_REPOSITORY_ID = 'snapshot-repo';
const MODE_REGULAR_FILE: SnapshotFileMode = '100644';
const MODE_GIT_SUBMODULE = '160000' as const;
const ALGO_GIT_SHA1 = 'git-sha1' as const;
const GIT_SHA1_BYTES = 20;
const MODE_GIT_TREE = '40000' as const;
const DEFAULT_SILENT_LOG_LEVEL = 'silent' as const;

/** Options controlling daemon-side immutable snapshot scan execution. */
export interface SnapshotScanOptions {
    readonly signal?: AbortSignal;
    readonly repositoryId?: string;
    readonly treeSha1?: string;
    readonly maxEntries?: number;
    readonly maxBlobBytes?: number;
    readonly maxTotalBytes?: number;
}

/**
 * Git object digest helper matching `git hash-object` for snapshot verification.
 *
 * @param bytes - Raw file byte payload to hash.
 * @returns Lowercase hexadecimal Git blob SHA-1 digest.
 */
export function computeGitBlobSha1(bytes: Uint8Array): string {
    return createHash('sha1').update(`blob ${bytes.byteLength}\0`).update(bytes).digest('hex');
}

type TreeChild =
    | { readonly mode: SnapshotFileMode; readonly oid: Buffer }
    | { readonly mode: typeof MODE_GIT_TREE; readonly children: Map<string, TreeChild> };

/**
 * Hash a complete portable tree manifest using Git tree object serialization.
 *
 * @param entries - Flat paths and Git object IDs including links and gitlinks.
 * @returns Git SHA-1 identifier of the root tree.
 */
export function deriveSnapshotTreeSha1(entries: readonly SnapshotCaptureEntry[]): string {
    const rootByName = new Map<string, TreeChild>();
    for (const entry of entries) addTreeEntry(rootByName, entry);
    return hashTreeObject(rootByName).toString('hex');
}

function addTreeEntry(root: Map<string, TreeChild>, entry: SnapshotCaptureEntry): void {
    assertSnapshotPath(entry.path);
    const components = entry.path.split('/');
    const basename = components.pop() ?? '';
    let directory = root;
    for (const component of components) {
        const child = directory.get(component);
        if (child) {
            if (child.mode !== MODE_GIT_TREE) throw new Error('Snapshot file/directory collision');
            directory = child.children;
        } else {
            directory = createTreeDirectory(directory, component);
        }
    }
    if (directory.has(basename)) throw new Error('Snapshot path collision');
    directory.set(basename, { mode: entry.mode, oid: Buffer.from(entry.object.value, 'hex') });
}

function createTreeDirectory(parent: Map<string, TreeChild>, name: string): Map<string, TreeChild> {
    const childrenByName = new Map<string, TreeChild>();
    parent.set(name, { mode: MODE_GIT_TREE, children: childrenByName });
    return childrenByName;
}

function hashTreeObject(children: ReadonlyMap<string, TreeChild>): Buffer {
    const records = [...children].map(([basename, child]) => ({
        order: Buffer.from(child.mode === MODE_GIT_TREE ? `${basename}/` : basename),
        prefix: Buffer.from(`${child.mode} ${basename}\0`),
        child,
    }));
    records.sort((a, b) => a.order.compare(b.order));
    const size = records.reduce((total, { prefix }) => total + prefix.length + GIT_SHA1_BYTES, 0);
    const hash = createHash('sha1').update(`tree ${size}\0`);
    for (const { prefix, child } of records) {
        const oid = child.mode === MODE_GIT_TREE ? hashTreeObject(child.children) : child.oid;
        hash.update(prefix).update(oid);
    }
    return hash.digest();
}

/**
 * Sanitize repository identifier to safe filesystem/evidence characters.
 *
 * @param rawId - Caller-supplied repository identifier candidate.
 * @returns Sanitized identifier clamped to safe characters.
 */
export function sanitizeRepositoryId(rawId: string): string {
    const clean = rawId.replace(/[^A-Za-z0-9._:-]/g, '-').slice(0, MAX_REPO_ID_CHARS);
    return !clean || !/^[A-Za-z0-9]/.test(clean) ? DEFAULT_REPOSITORY_ID : clean;
}

function readStrProp(record: Record<string, unknown>, key: string): string | undefined {
    const propVal = record[key];
    return typeof propVal === 'string' ? propVal : undefined;
}

function readStrListProp(record: Record<string, unknown>, key: string): string[] | undefined {
    const propVal = record[key];
    return Array.isArray(propVal) ? (propVal as string[]) : undefined;
}

function resolveSnapshotLogLevel(configJson: Record<string, unknown>): ScanConfig['logLevel'] {
    return (readStrProp(configJson, 'logLevel') ??
        DEFAULT_SILENT_LOG_LEVEL) as ScanConfig['logLevel'];
}

function resolveSnapshotAnalyzers(
    rawAnalyzers: unknown,
    fallback: ScanConfig['analyzers'],
): ScanConfig['analyzers'] {
    const isMap =
        Boolean(rawAnalyzers) && typeof rawAnalyzers === 'object' && !Array.isArray(rawAnalyzers);
    return isMap ? (rawAnalyzers as ScanConfig['analyzers']) : fallback;
}

/**
 * Validate raw snapshot configuration and guarantee a non-empty root and supported archetype.
 *
 * @param configJson - Raw configuration payload from snapshot client request.
 * @param signal - Optional cancellation AbortSignal for long-running scan cancellation.
 * @returns Normalized non-cached ScanConfig bound to an explicit supported archetype.
 */
export function resolveValidatedSnapshotConfig(
    configJson: Record<string, unknown>,
    signal?: AbortSignal,
): ScanConfig {
    const rootPath = configJson ? readStrProp(configJson, 'root') : undefined;
    if (!rootPath || !rootPath.trim()) {
        throw new Error('INVALID_SNAPSHOT_CONFIG: snapshot scan requires a non-empty root path');
    }
    const rawArch = configJson.archetype;
    if (
        rawArch !== undefined &&
        (typeof rawArch !== 'string' || !VALID_ARCHETYPES.has(rawArch as ProjectArchetype))
    ) {
        throw new Error(`INVALID_ARCHETYPE: unsupported archetype "${String(rawArch)}"`);
    }
    const baseResolved = resolveConfig({
        root: rootPath,
        configFile: readStrProp(configJson, 'configFile'),
        analyzers: readStrListProp(configJson, 'analyzers'),
        archetype: typeof rawArch === 'string' ? (rawArch as ProjectArchetype) : undefined,
        cache: false,
        sparseRouting: false,
        persistGovernanceSnapshot: false,
        logLevel: resolveSnapshotLogLevel(configJson),
        signal,
    });
    const include = readStrListProp(configJson, 'include');
    const exclude = readStrListProp(configJson, 'exclude');
    const resolved: ScanConfig = {
        ...baseResolved,
        ...(include ? { include } : {}),
        ...(exclude ? { exclude } : {}),
        analyzers: resolveSnapshotAnalyzers(configJson.analyzers, baseResolved.analyzers),
        cacheEnabled: false,
        sparseRouting: false,
        persistGovernanceSnapshot: false,
        signal,
    };
    if (!resolved.archetype || !VALID_ARCHETYPES.has(resolved.archetype)) {
        throw new Error(
            'MISSING_ARCHETYPE: scan_snapshot requires explicit or configured archetype',
        );
    }
    return resolved;
}

/**
 * Convert and verify one incoming snapshot wire entry into a `SnapshotCaptureEntry`.
 *
 * @param rawEntry - Wire snapshot entry carrying UTF-8 content or base64 bytes.
 * @returns Verified snapshot capture entry with canonical Git object digest.
 */
export function buildSnapshotCaptureEntry(rawEntry: SnapshotScanEntryInput): SnapshotCaptureEntry {
    if (!rawEntry || typeof rawEntry.path !== 'string') {
        throw new Error('INVALID_SNAPSHOT_ENTRY: entry path must be a string');
    }
    const mode: SnapshotFileMode = rawEntry.mode ?? MODE_REGULAR_FILE;
    if (mode === MODE_GIT_SUBMODULE) {
        if (!rawEntry.gitSha1 || !/^[0-9a-f]{40}$/.test(rawEntry.gitSha1)) {
            throw new Error('INVALID_SNAPSHOT_ENTRY: submodule entry requires gitSha1');
        }
        return {
            path: rawEntry.path,
            mode: MODE_GIT_SUBMODULE,
            object: { algorithm: ALGO_GIT_SHA1, value: rawEntry.gitSha1 },
        };
    }
    if (mode !== '100644' && mode !== '100755' && mode !== '120000') {
        throw new Error('INVALID_SNAPSHOT_ENTRY: unsupported Git mode');
    }
    let bytes: Buffer | null = null;
    if (typeof rawEntry.bytesBase64 === 'string') {
        bytes = Buffer.from(rawEntry.bytesBase64, 'base64');
    } else if (typeof rawEntry.content === 'string') {
        bytes = Buffer.from(rawEntry.content, 'utf8');
    }
    if (!bytes) {
        throw new Error(`INVALID_SNAPSHOT_ENTRY: "${rawEntry.path}" needs content or bytesBase64`);
    }
    const sha1 = computeGitBlobSha1(bytes);
    if (rawEntry.gitSha1 !== undefined && rawEntry.gitSha1 !== sha1) {
        throw new Error(`SNAPSHOT_SHA_MISMATCH: "${rawEntry.path}" expected ${sha1}`);
    }
    return {
        path: rawEntry.path,
        mode,
        bytes,
        byteLength: bytes.byteLength,
        object: { algorithm: ALGO_GIT_SHA1, value: sha1 },
    };
}
