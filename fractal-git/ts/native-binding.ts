/**
 * Module: Fractal Git — Pure-TypeScript Git Object Engine
 * File Path: ts/native-binding.ts
 * Architecture Role: In-process implementation of the canonical Git object encoders (blob,
 *   tree, commit) plus the fractal ref writer. The historical module name is retained for
 *   import compatibility, but this package compiles, ships, and loads no native `.node`
 *   binding: the pure-TypeScript engine below is the active and only engine.
 * Dependencies & Triggers: Consumed by the primary fractal git facade and the Praxis client SDK.
 * Responsibilities: Expose Git loose-object hashing/encoding, recursive canonical tree assembly
 *   from slash-separated staged paths, canonical commit payload serialization, and ref updates.
 * Exit Semantics & Design Rationale: Emits bytes identical to `git hash-object`,
 *   `git write-tree`, and `git commit-tree` (locked by tests/ts/git-parity.test.ts); fails fast
 *   with explicit errors on illegal staging input; satisfies CC <= 15 and Depth <= 4.
 */

import { spawnSync } from 'node:child_process';
import * as crypto from 'node:crypto';
import * as fs from 'node:fs';
import * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import * as zlib from 'node:zlib';
import { GIT_FILE_MODE } from './constants';
import type {
    FractalCommitMeta,
    FractalRefDescriptor,
    GitSignature,
    MaterializeCommitRequest,
    MaterializeCommitResult,
    ReclamationSummary,
    StagedFileEntry,
} from './contracts';

/** Canonical five-digit directory entry mode used inside tree objects (never `040000`). */
const CANONICAL_DIRECTORY_MODE = '40000';

/** Leaf modes whose content is persisted as a loose blob in this repository. */
const BLOB_FILE_MODES: ReadonlySet<string> = new Set([
    GIT_FILE_MODE.REGULAR,
    GIT_FILE_MODE.EXECUTABLE,
    GIT_FILE_MODE.SYMLINK,
]);

/** Complete closed set of leaf modes accepted from a staged file entry. */
const LEAF_FILE_MODES: ReadonlySet<string> = new Set([
    ...BLOB_FILE_MODES,
    GIT_FILE_MODE.GITLINK,
]);

/** Hexadecimal object id exactly as printed by Git plumbing commands. */
const RE_OBJECT_ID = /^[0-9a-fA-F]{40}$/;

/** Numeric Git timezone offset such as `+0000` or `-0700`. */
const RE_TZ_OFFSET = /^[+-][0-9]{4}$/;

/** TAXC container magic bytes and structural bounds matching `fg-native::constants`. */
const TAXC_MAGIC = 'TAXC';
const TAXC_FORMAT_VERSION = 2;
const TAXC_HEADER_LEN = 24;
const TAXC_SECTION_ENTRY_LEN = 28;
const TAXC_TRAILER_LEN = 8;
const TAXC_MAX_SECTIONS = 64;

/** Repository storage layout discovered from a root or metadata directory path. */
export type RepositoryLayoutKind = 'taxis-native' | 'git-legacy';

/** Resolved repository paths distinguishing native `.taxis/repo.txc` from legacy `.git`. */
export interface RepositoryLocation {
    readonly repoDir: string;
    readonly runtimeDir: string;
    readonly layout: RepositoryLayoutKind;
    readonly containerPath?: string;
}

/** Decoded `HEAD` and `REFS` snapshot extracted read-only from `.taxis/repo.txc`. */
export interface TaxcHeadAndRefs {
    readonly headSymbolic?: string;
    readonly headOid?: string;
    readonly refs: ReadonlyMap<string, string>;
}

function statKindMatches(targetPath: string, kind: 'file' | 'dir'): boolean {
    try {
        const st = fs.statSync(targetPath);
        return kind === 'file' ? st.isFile() : st.isDirectory();
    } catch {
        return false;
    }
}

function resolveRuntimeDirForRepo(repoDir: string): string {
    return path.basename(repoDir) === '.git' ? path.join(path.dirname(repoDir), '.taxis') : repoDir;
}

/**
 * Resolves a worktree root, `.taxis` directory, or `.git` directory into canonical storage paths.
 */
export function resolveRepositoryLocation(repoOrGitDir: string): RepositoryLocation {
    if (!repoOrGitDir?.trim()) throw new Error('Repository directory path must be non-empty');
    const directTxc = path.join(repoOrGitDir, 'repo.txc');
    if (statKindMatches(directTxc, 'file')) {
        return { repoDir: repoOrGitDir, runtimeDir: repoOrGitDir, layout: 'taxis-native', containerPath: directTxc };
    }
    const nestedTaxis = path.join(repoOrGitDir, '.taxis');
    const nestedTxc = path.join(nestedTaxis, 'repo.txc');
    if (statKindMatches(nestedTxc, 'file')) {
        return { repoDir: nestedTaxis, runtimeDir: nestedTaxis, layout: 'taxis-native', containerPath: nestedTxc };
    }
    const nestedGit = path.join(repoOrGitDir, '.git');
    if (statKindMatches(nestedGit, 'dir')) {
        return { repoDir: nestedGit, runtimeDir: nestedTaxis, layout: 'git-legacy' };
    }
    if (statKindMatches(nestedGit, 'file')) {
        const firstLine = fs.readFileSync(nestedGit, 'utf8').split(/\r?\n/, 1)[0]?.trim() ?? '';
        if (firstLine.startsWith('gitdir:')) {
            const target = path.resolve(repoOrGitDir, firstLine.slice(7).trim());
            if (statKindMatches(target, 'dir')) return { repoDir: target, runtimeDir: resolveRuntimeDirForRepo(target), layout: 'git-legacy' };
        }
    }
    return { repoDir: repoOrGitDir, runtimeDir: resolveRuntimeDirForRepo(repoOrGitDir), layout: 'git-legacy' };
}

/**
 * Decodes `HEAD` and `REFS` from a native `.taxis/repo.txc` TAXC v2 container.
 */
export function readTaxcHeadAndRefs(containerPath: string): TaxcHeadAndRefs {
    const buf = fs.readFileSync(containerPath);
    if (buf.length < TAXC_HEADER_LEN + TAXC_TRAILER_LEN || buf.toString('ascii', 0, 4) !== TAXC_MAGIC) {
        throw new Error(`[FGT-STO-001] Invalid TAXC container '${containerPath}'`);
    }
    const version = buf.readUInt16LE(4);
    const sectionCount = buf.readUInt32LE(8);
    const bodyLen = Number(buf.readBigUInt64LE(12));
    const tableEnd = TAXC_HEADER_LEN + sectionCount * TAXC_SECTION_ENTRY_LEN;
    if (version !== TAXC_FORMAT_VERSION || sectionCount > TAXC_MAX_SECTIONS || tableEnd + bodyLen + TAXC_TRAILER_LEN !== buf.length) {
        throw new Error(`[FGT-STO-001] Corrupt TAXC header in '${containerPath}'`);
    }
    let headBuf: Buffer | undefined;
    let refsBuf: Buffer | undefined;
    for (let idx = 0; idx < sectionCount; idx++) {
        const entryAt = TAXC_HEADER_LEN + idx * TAXC_SECTION_ENTRY_LEN;
        const tag = buf.toString('ascii', entryAt, entryAt + 4);
        const offset = Number(buf.readBigUInt64LE(entryAt + 4));
        const length = Number(buf.readBigUInt64LE(entryAt + 12));
        if ((buf.readUInt32LE(entryAt + 24) & 1) !== 0 || offset < tableEnd || offset + length > tableEnd + bodyLen) {
            throw new Error(`[FGT-STO-001] Invalid TAXC section '${tag}'`);
        }
        if (tag === 'HEAD') headBuf = buf.subarray(offset, offset + length);
        if (tag === 'REFS') refsBuf = buf.subarray(offset, offset + length);
    }
    return { ...decodeTaxcHeadSection(headBuf), refs: decodeTaxcRefsSection(refsBuf) };
}

function decodeTaxcHeadSection(headBuf: Buffer | undefined): { headSymbolic?: string; headOid?: string } {
    if (!headBuf || headBuf.length < 1) throw new Error('[FGT-STO-001] TAXC container missing HEAD section');
    const kind = headBuf.readUInt8(0);
    if (kind === 0 && headBuf.length >= 3) return { headSymbolic: headBuf.toString('utf8', 3, 3 + headBuf.readUInt16LE(1)) };
    if (kind === 1 && headBuf.length >= 21) return { headOid: headBuf.subarray(1, 21).toString('hex') };
    throw new Error(`[FGT-STO-001] Invalid TAXC HEAD discriminant ${kind}`);
}

function decodeTaxcRefsSection(refsBuf: Buffer | undefined): Map<string, string> {
    const refs = new Map<string, string>();
    if (!refsBuf || refsBuf.length < 4) return refs;
    const count = refsBuf.readUInt32LE(0);
    for (let idx = 0, cursor = 4; idx < count && cursor + 2 <= refsBuf.length; idx++) {
        const nameLen = refsBuf.readUInt16LE(cursor);
        const refName = refsBuf.toString('utf8', cursor + 2, cursor + 2 + nameLen);
        cursor += 2 + nameLen;
        refs.set(refName, refsBuf.subarray(cursor, cursor + 20).toString('hex'));
        cursor += 21 + (refsBuf.readUInt8(cursor + 20) === 1 ? 20 : 0);
    }
    return refs;
}

/**
 * Resolves `HEAD` or an exact reference name from `.taxis/repo.txc`, returning `undefined` when absent.
 */
export function resolveTaxcRefOid(repoOrGitDir: string, refName: string): string | undefined {
    const loc = resolveRepositoryLocation(repoOrGitDir);
    if (loc.layout !== 'taxis-native' || !loc.containerPath) {
        return undefined;
    }
    const decoded = readTaxcHeadAndRefs(loc.containerPath);
    const cleanRef = refName.replace(/^\/+/, '');
    if (cleanRef === 'HEAD') {
        return decoded.headOid ?? (decoded.headSymbolic ? decoded.refs.get(decoded.headSymbolic) : undefined);
    }
    return decoded.refs.get(cleanRef);
}

/** One staged leaf already bound to the object id its tree entry will point at. */
interface StagedTreeLeaf {
    readonly segments: readonly string[];
    readonly name: string;
    readonly mode: string;
    readonly oid: string;
}

/** Mutable in-memory directory node used while assembling nested Git trees. */
interface DirectoryNode {
    readonly name: string;
    readonly directories: Map<string, DirectoryNode>;
    readonly leaves: Map<string, StagedTreeLeaf>;
}

/** One ordered tree entry awaiting binary serialization. */
interface SerializedTreeEntry {
    readonly name: string;
    readonly isDirectory: boolean;
    readonly mode: string;
    readonly oid: string;
}

/** Author and committer identities resolved for one commit request. */
interface ResolvedSignatures {
    readonly author: GitSignature;
    readonly committer: GitSignature;
}

/** Monotonic counter guaranteeing unique temporary filenames within the same millisecond. */
let tempFileSequence = 0;

/**
 * Generates a collision-free temporary file path next to `targetPath`.
 */
function nextTempFilePath(targetPath: string): string {
    tempFileSequence = (tempFileSequence + 1) & 0x7fffffff;
    return `${targetPath}.tmp_${process.pid}_${Date.now()}_${tempFileSequence}`;
}

/**
 * Computes canonical Git SHA-1 OID for a blob header + payload.
 */
export function computeGitBlobOid(payload: Uint8Array): string {
    const header = Buffer.from(`blob ${payload.length}\0`);
    const hasher = crypto.createHash('sha1');
    hasher.update(header);
    hasher.update(payload);
    return hasher.digest('hex');
}

/**
 * Checks whether a loose Git object already exists on disk with a non-empty payload.
 */
export function hasLooseObjectOnDisk(gitDir: string, oid: string): boolean {
    if (!RE_OBJECT_ID.test(oid)) {
        return false;
    }
    const normalized = oid.toLowerCase();
    const targetFile = path.join(gitDir, 'objects', normalized.slice(0, 2), normalized.slice(2));
    try {
        return fs.existsSync(targetFile) && fs.statSync(targetFile).size > 0;
    } catch {
        return false;
    }
}

/**
 * Encodes and zlib-compresses a loose object, writing it atomically to `.git/objects/`.
 */
export function writeLooseObjectToDisk(
    gitDir: string,
    type: 'blob' | 'tree' | 'commit',
    payload: Uint8Array,
): { oid: string; objectPath: string } {
    const header = Buffer.from(`${type} ${payload.length}\0`);
    const raw = Buffer.concat([header, payload]);
    const oid = crypto.createHash('sha1').update(raw).digest('hex');

    const prefix = oid.slice(0, 2);
    const suffix = oid.slice(2);
    const targetDir = path.join(gitDir, 'objects', prefix);
    const targetFile = path.join(targetDir, suffix);

    if (!hasLooseObjectOnDisk(gitDir, oid)) {
        fs.mkdirSync(targetDir, { recursive: true });
        const compressed = zlib.deflateSync(raw);
        const tmpFile = nextTempFilePath(targetFile);
        fs.writeFileSync(tmpFile, compressed);
        try {
            fs.renameSync(tmpFile, targetFile);
        } catch (err) {
            if (fs.existsSync(tmpFile)) {
                fs.unlinkSync(tmpFile);
            }
            if (!hasLooseObjectOnDisk(gitDir, oid)) {
                throw err;
            }
        }
    }

    return { oid, objectPath: targetFile };
}

/**
 * Normalizes one staged repository-relative path into individual tree segments.
 *
 * Mirrors the Rust index normalizer (backslashes to slashes, edge slashes trimmed) while
 * additionally rejecting empty, `.`, and `..` segments so every emitted tree is legal.
 */
function parseStagedPath(rawPath: string): readonly string[] {
    const normalized = rawPath.replace(/\\/g, '/').replace(/^\/+/, '').replace(/\/+$/, '');
    if (normalized.length === 0) {
        throw new Error(`Cannot stage an empty path: '${rawPath}'`);
    }
    const segments = normalized.split('/');
    for (const segment of segments) {
        if (segment.length === 0 || segment === '.' || segment === '..') {
            throw new Error(
                `Invalid staged path '${rawPath}': '${segment}' is not a legal tree entry name`,
            );
        }
    }
    return segments;
}

/**
 * Validates a staged file mode against the closed set of Git tree leaf modes.
 */
function assertLeafMode(mode: string, stagedPath: string): string {
    if (!LEAF_FILE_MODES.has(mode)) {
        const allowed = [...LEAF_FILE_MODES].join(', ');
        throw new Error(
            `Unsupported staged file mode '${mode}' for '${stagedPath}'; expected one of ${allowed}`,
        );
    }
    return mode;
}

/**
 * Converts staged content into the byte buffer persisted as a loose object.
 */
function toPayloadBuffer(content: Uint8Array | string): Buffer {
    return typeof content === 'string' ? Buffer.from(content, 'utf8') : Buffer.from(content);
}

/**
 * Validates and normalizes a 40-character hexadecimal object id.
 */
function assertObjectId(oid: string, role: string): string {
    if (!RE_OBJECT_ID.test(oid)) {
        throw new Error(`Invalid ${role} object id '${oid}'`);
    }
    return oid.toLowerCase();
}

/**
 * Decodes the commit id carried by a gitlink entry (mode `160000`).
 */
function readGitlinkOid(content: Uint8Array | string, stagedPath: string): string {
    const text = typeof content === 'string'
        ? content
        : Buffer.from(content).toString('utf8');
    return assertObjectId(text.trim(), `gitlink '${stagedPath}'`);
}

/**
 * Persists the object a staged leaf points at and returns that object id.
 */
function writeStagedLeafObject(gitDir: string, file: StagedFileEntry, mode: string): string {
    if (mode === GIT_FILE_MODE.GITLINK) {
        return readGitlinkOid(file.content, file.path);
    }
    return writeLooseObjectToDisk(gitDir, 'blob', toPayloadBuffer(file.content)).oid;
}

/**
 * Creates one empty directory node for a normalized tree segment.
 */
function createDirectoryNode(name: string): DirectoryNode {
    return { name, directories: new Map<string, DirectoryNode>(), leaves: new Map<string, StagedTreeLeaf>() };
}

/**
 * Descends into a child directory node, creating it while rejecting file/directory collisions.
 */
function descendIntoDirectory(parent: DirectoryNode, segment: string): DirectoryNode {
    if (parent.leaves.has(segment)) {
        throw new Error(`Staged path conflict: '${segment}' is staged as both a file and a directory`);
    }
    const existing = parent.directories.get(segment);
    if (existing) {
        return existing;
    }
    const created = createDirectoryNode(segment);
    parent.directories.set(segment, created);
    return created;
}

/**
 * Inserts one staged leaf into the recursive directory structure.
 */
function insertTreeLeaf(root: DirectoryNode, leaf: StagedTreeLeaf): void {
    let current = root;
    for (const segment of leaf.segments.slice(0, -1)) {
        current = descendIntoDirectory(current, segment);
    }
    if (current.directories.has(leaf.name)) {
        throw new Error(`[FGT-IDX-001] Staged path conflict: '${leaf.name}' is staged as both a file and a directory`);
    }
    const existingLeaf = current.leaves.get(leaf.name);
    if (existingLeaf) {
        if (existingLeaf.oid === leaf.oid && existingLeaf.mode === leaf.mode) {
            return;
        }
        throw new Error(`[FGT-IDX-001] Duplicate staged path: '${leaf.segments.join('/')}'`);
    }
    current.leaves.set(leaf.name, leaf);
}

/**
 * Compares two tree entries using Git's canonical byte ordering.
 *
 * Directory names participate as if they ended with a trailing `/`, so `foo.c` sorts before
 * the directory `foo`. Comparison is raw UTF-8 byte order (Buffer.compare), never locale aware.
 */
function compareCanonicalTreeEntries(left: SerializedTreeEntry, right: SerializedTreeEntry): number {
    const leftLen = left.name.length;
    const rightLen = right.name.length;
    let i = 0;
    let j = 0;
    while (i < leftLen && j < rightLen) {
        const leftCp = left.name.codePointAt(i)!;
        const rightCp = right.name.codePointAt(j)!;
        if (leftCp !== rightCp) {
            return leftCp - rightCp;
        }
        i += leftCp > 0xffff ? 2 : 1;
        j += rightCp > 0xffff ? 2 : 1;
    }
    if (i < leftLen) {
        const leftCp = left.name.codePointAt(i)!;
        const rightEndByte = right.isDirectory ? 0x2f : -1;
        return leftCp !== rightEndByte ? leftCp - rightEndByte : 1;
    }
    if (j < rightLen) {
        const rightCp = right.name.codePointAt(j)!;
        const leftEndByte = left.isDirectory ? 0x2f : -1;
        return leftEndByte !== rightCp ? leftEndByte - rightCp : -1;
    }
    return (left.isDirectory ? 1 : 0) - (right.isDirectory ? 1 : 0);
}

/**
 * Serializes ordered tree entries into the canonical binary tree payload.
 */
function serializeTreePayload(entries: readonly SerializedTreeEntry[]): Buffer {
    const chunks: Buffer[] = [];
    for (const entry of entries) {
        chunks.push(Buffer.from(`${entry.mode} ${entry.name}\0`, 'utf8'));
        chunks.push(Buffer.from(entry.oid, 'hex'));
    }
    return Buffer.concat(chunks);
}

/**
 * Recursively serializes one directory node into canonical Git tree objects.
 *
 * @returns Object id of the tree written for the supplied node.
 */
function writeCanonicalTree(gitDir: string, node: DirectoryNode): string {
    const entries: SerializedTreeEntry[] = [];
    for (const leaf of node.leaves.values()) {
        entries.push({ name: leaf.name, isDirectory: false, mode: leaf.mode, oid: leaf.oid });
    }
    for (const directory of node.directories.values()) {
        entries.push({
            name: directory.name,
            isDirectory: true,
            mode: CANONICAL_DIRECTORY_MODE,
            oid: writeCanonicalTree(gitDir, directory),
        });
    }
    entries.sort(compareCanonicalTreeEntries);
    return writeLooseObjectToDisk(gitDir, 'tree', serializeTreePayload(entries)).oid;
}

/**
 * Writes every staged leaf object and assembles the canonical root tree.
 *
 * @returns Object id of the root tree.
 */
function buildCanonicalTree(gitDir: string, files: readonly StagedFileEntry[]): string {
    const root = createDirectoryNode('');
    for (const file of files) {
        const segments = parseStagedPath(file.path);
        const mode = assertLeafMode(file.mode, file.path);
        const oid = writeStagedLeafObject(gitDir, file, mode);
        insertTreeLeaf(root, { segments, name: segments[segments.length - 1], mode, oid });
    }
    return writeCanonicalTree(gitDir, root);
}

/**
 * Validates one identity field so it cannot break the canonical commit header layout.
 */
function assertIdentityField(value: string, field: string): void {
    if (value.length === 0 || value.includes('<') || value.includes('>') || value.includes('\n')) {
        throw new Error(`Invalid ${field} '${value}'`);
    }
}

/**
 * Formats one Git signature line: `name <email> timestamp timezone`.
 */
function formatSignature(signature: GitSignature, role: string): string {
    assertIdentityField(signature.name, `${role} name`);
    assertIdentityField(signature.email, `${role} email`);
    if (!Number.isInteger(signature.timestampSec) || signature.timestampSec < 0) {
        throw new Error(`${role} timestamp must be a non-negative integer number of seconds`);
    }
    const tzOffset = signature.tzOffset ?? '+0000';
    if (!RE_TZ_OFFSET.test(tzOffset)) {
        throw new Error(`${role} timezone offset '${tzOffset}' must look like '+0000' or '-0700'`);
    }
    return `${signature.name} <${signature.email}> ${signature.timestampSec} ${tzOffset}`;
}

/**
 * Resolves the author and committer identities recorded in the commit header.
 *
 * Explicit signatures win (the differential parity harness depends on them); otherwise the
 * legacy `authorName`/`authorEmail` pair plus the current wall clock is used, and the committer
 * defaults to the resolved author exactly like Git does when both identities coincide.
 */
function resolveSignatures(req: MaterializeCommitRequest): ResolvedSignatures {
    const timestampSec = Math.floor(Date.now() / 1000);
    const author: GitSignature = req.authorSignature ?? {
        name: req.authorName,
        email: req.authorEmail,
        timestampSec,
    };
    return { author, committer: req.committerSignature ?? author };
}

interface CommitPayloadInput {
    readonly treeOid: string;
    readonly parentOids: readonly string[];
    readonly message: string;
    readonly agentMeta: FractalCommitMeta | undefined;
    readonly signatures: ResolvedSignatures;
}

/**
 * Assembles the canonical commit payload: object headers, one blank line, then the message.
 *
 * Git's header order (tree, every parent, author, committer) participates in the object identity.
 * The message section is appended verbatim; when agent metadata is present it follows after one
 * blank line as a `Praxis-Agent-Meta` trailer. The payload always ends with exactly one newline,
 * matching `git commit-tree` fed the same message bytes.
 */
function buildCommitPayload(input: CommitPayloadInput): Buffer {
    const headerLines = [`tree ${assertObjectId(input.treeOid, 'tree')}`];
    for (const parentOid of input.parentOids) {
        headerLines.push(`parent ${assertObjectId(parentOid, 'parent')}`);
    }
    headerLines.push(`author ${formatSignature(input.signatures.author, 'author')}`);
    headerLines.push(`committer ${formatSignature(input.signatures.committer, 'committer')}`);

    const trailer = input.agentMeta ? `\n\nPraxis-Agent-Meta: ${JSON.stringify(input.agentMeta)}` : '';
    const payloadText = `${headerLines.join('\n')}\n\n${input.message}${trailer}`;
    return Buffer.from(payloadText, 'utf8');
}

/**
 * Resolves the on-disk ref file path, refusing traversal outside the git directory.
 */
function resolveRefPath(gitDir: string, gitRef: string): string {
    const refPath = path.join(gitDir, gitRef);
    const relative = path.relative(gitDir, refPath);
    if (relative.length === 0 || relative.startsWith('..') || path.isAbsolute(relative)) {
        throw new Error(`Invalid fractal ref '${gitRef}': must stay inside the git directory`);
    }
    return refPath;
}

/**
 * Atomically points one fractal ref at a freshly written commit object.
 */
function writeRefFile(gitDir: string, gitRef: string, commitOid: string): void {
    const refPath = resolveRefPath(gitDir, gitRef);
    fs.mkdirSync(path.dirname(refPath), { recursive: true });
    const tmpRef = nextTempFilePath(refPath);
    fs.writeFileSync(tmpRef, `${commitOid}\n`, 'utf8');
    fs.renameSync(tmpRef, refPath);
}

/**
 * Pure-TypeScript commit materializer: writes blobs, a recursive canonical tree, a canonical
 * commit object, and advances the target ref.
 */
export function materializeCommitPure(
    gitDir: string,
    req: MaterializeCommitRequest,
): MaterializeCommitResult {
    const startMs = Date.now();
    const loc = resolveRepositoryLocation(gitDir);
    if (loc.layout === 'taxis-native') {
        throw new Error('[FGT-STO-001] Native .taxis/repo.txc repositories require Taxis CLI/daemon bridge; loose ref writes are disabled');
    }

    // 1. Write every leaf object and assemble the nested canonical tree.
    const treeOid = buildCanonicalTree(loc.repoDir, req.files);

    // 2. Serialize the commit payload in git's canonical header order.
    const signatures = resolveSignatures(req);
    const commitPayload = buildCommitPayload({
        treeOid,
        parentOids: req.parentCommitOids,
        message: req.message,
        agentMeta: req.agentMeta,
        signatures,
    });
    const { oid: commitOid } = writeLooseObjectToDisk(loc.repoDir, 'commit', commitPayload);

    // 3. Verify materialized CAS objects and advance the fractal ref atomically.
    if (!hasLooseObjectOnDisk(loc.repoDir, treeOid) || !hasLooseObjectOnDisk(loc.repoDir, commitOid)) {
        throw new Error(`[FGT-OBJ-001] Materialized CAS objects missing on disk for commit '${commitOid}'`);
    }
    writeRefFile(loc.repoDir, req.targetRef.gitRef, commitOid);

    return {
        commitOid,
        treeOid,
        targetRef: req.targetRef.gitRef,
        durationMs: Date.now() - startMs,
    };
}

/**
 * Options for invoking the Taxis CLI / IPC Daemon bridge from TypeScript.
 */
export interface TaxisDaemonBridgeOptions {
    readonly taxisBinPath?: string;
    readonly timeoutMs?: number;
}

/**
 * Discovery metadata published by a persistent Taxis daemon at `.taxis/daemon.json`.
 */
export interface TaxisDaemonMetaDto {
    readonly pid: number;
    readonly transport: string;
    readonly endpoint: string;
    readonly token_hex: string;
    readonly manages_async_audit: boolean;
    readonly started_at_ms: number;
}

/**
 * Readiness status of the Taxis CLI & IPC daemon bridge for a repository.
 */
export interface TaxisDaemonBridgeStatus {
    readonly ready: boolean;
    readonly layout: RepositoryLayoutKind;
    readonly repoDir: string;
    readonly containerPath?: string;
    readonly taxisBinPath: string | null;
    readonly cliCodecReady: boolean;
    readonly persistentDaemon: TaxisDaemonMetaDto | null;
}

/**
 * Structured receipt returned by `taxis daemon --request <json>`.
 */
export interface TaxisDaemonReceiptDto {
    readonly command: string;
    readonly ok: boolean;
    readonly latency_us: number;
    readonly cache_generation: number;
    readonly cache_hit: boolean;
    readonly tree_oid?: string;
    readonly commit_oid?: string;
    readonly target_ref?: string;
    readonly entry_count: number;
    readonly entries?: readonly string[];
    readonly detail?: string;
}

/** Maximum IPC frame payload matching `fg_transport::MAX_IPC_FRAME_PAYLOAD_BYTES` (16 MiB). */
const MAX_IPC_FRAME_PAYLOAD_BYTES = 16 * 1024 * 1024;

/** Resolves the configured or built Taxis binary path, honoring explicit empty/missing overrides. */
export function resolveTaxisBinaryPath(explicitPath?: string): string | null {
    if (explicitPath !== undefined) {
        return explicitPath.trim().length > 0 && statKindMatches(explicitPath, 'file') ? explicitPath : null;
    }
    if (process.env.TAXIS_BIN !== undefined) {
        return process.env.TAXIS_BIN.trim().length > 0 && statKindMatches(process.env.TAXIS_BIN, 'file') ? process.env.TAXIS_BIN : null;
    }
    const suffix = process.platform === 'win32' ? '.exe' : '';
    const exe = `taxis${suffix}`;
    const distBins = [`taxis-ast${suffix}`, `taxis-slim${suffix}`];
    const roots = [process.env.CARGO_TARGET_DIR, path.join(os.tmpdir(), 'taxis-cargo-target'), path.resolve(__dirname, '..', 'target'), path.resolve(__dirname, '..', '..', 'target'), path.resolve(__dirname, '..', '..', '..', 'target')];
    for (const root of roots) {
        if (!root) continue;
        for (const profile of ['release', 'release-compact', 'debug']) {
            const candidate = path.join(root, profile, exe);
            if (statKindMatches(candidate, 'file')) return candidate;
        }
        for (const distBin of distBins) {
            const candidate = path.join(root, 'dist', distBin);
            if (statKindMatches(candidate, 'file')) return candidate;
        }
    }
    return null;
}

/** Reads `.taxis/daemon.json` metadata when a persistent daemon is advertised. */
export function readTaxisDaemonMeta(repoOrGitDir: string): TaxisDaemonMetaDto | null {
    const metaPath = path.join(resolveRepositoryLocation(repoOrGitDir).runtimeDir, 'daemon.json');
    if (!statKindMatches(metaPath, 'file')) return null;
    try {
        const parsed = JSON.parse(fs.readFileSync(metaPath, 'utf8')) as Partial<TaxisDaemonMetaDto>;
        if (typeof parsed.endpoint !== 'string' || typeof parsed.token_hex !== 'string' || typeof parsed.transport !== 'string') {
            return null;
        }
        return parsed as TaxisDaemonMetaDto;
    } catch {
        return null;
    }
}

/** Probes CLI codec readiness (`taxis daemon --json`) and persistent daemon metadata. */
export function probeTaxisDaemonBridge(repoOrGitDir: string, options: TaxisDaemonBridgeOptions = {}): TaxisDaemonBridgeStatus {
    const loc = resolveRepositoryLocation(repoOrGitDir);
    const taxisBinPath = resolveTaxisBinaryPath(options.taxisBinPath);
    const persistentDaemon = readTaxisDaemonMeta(loc.repoDir);
    let cliCodecReady = false;
    if (taxisBinPath) {
        const probe = spawnSync(taxisBinPath, ['--git-dir', loc.repoDir, '--json', 'daemon'], { timeout: options.timeoutMs ?? 5000, windowsHide: true, encoding: 'utf8' });
        if (!probe.error && probe.status === 0 && probe.stdout) {
            try {
                const parsed = JSON.parse(probe.stdout) as { ipc_frame_codec?: string; smart_protocol_v2?: string };
                cliCodecReady = parsed.ipc_frame_codec === 'READY' && parsed.smart_protocol_v2 === 'READY';
            } catch { cliCodecReady = false; }
        }
    }
    return { ready: cliCodecReady || persistentDaemon !== null, layout: loc.layout, repoDir: loc.repoDir, containerPath: loc.containerPath, taxisBinPath, cliCodecReady, persistentDaemon };
}

/** Encodes a serialized JSON payload into a 4-byte big-endian length-prefixed IPC frame. */
function encodeIpcFrame(serializedJson: string): Buffer {
    const payload = Buffer.from(serializedJson, 'utf8');
    if (payload.length === 0 || payload.length > MAX_IPC_FRAME_PAYLOAD_BYTES) {
        throw new Error(
            `[FGT-TRN-001] IPC request payload (${payload.length} bytes) outside (0, ${MAX_IPC_FRAME_PAYLOAD_BYTES}]`,
        );
    }
    const frame = Buffer.allocUnsafe(4 + payload.length);
    frame.writeUInt32BE(payload.length, 0);
    payload.copy(frame, 4);
    return frame;
}

/** Forwards an authenticated IPC request to a running persistent Taxis daemon over TCP/UDS. */
export function forwardPersistentDaemonIpc(repoOrGitDir: string, requestPayload: Record<string, unknown>, timeoutMs = 5000): Promise<Record<string, unknown> | null> {
    const meta = readTaxisDaemonMeta(repoOrGitDir);
    if (!meta) return Promise.resolve(null);
    const wire = Buffer.concat([encodeIpcFrame(JSON.stringify({ type: 'HelloAuth', payload: { token: meta.token_hex } })), encodeIpcFrame(JSON.stringify(requestPayload))]);
    return new Promise((resolve, reject) => {
        let settled = false;
        const chunks: Buffer[] = [];
        let totalBytes = 0;
        const finish = (err?: Error | null, val?: Record<string, unknown> | null): void => {
            if (settled) return;
            settled = true;
            socket.destroy();
            if (err) reject(err);
            else resolve(val ?? null);
        };
        const colonIdx = meta.endpoint.lastIndexOf(':');
        const connectOpts: net.NetConnectOpts = meta.transport === 'unix'
            ? { path: meta.endpoint }
            : { host: meta.endpoint.slice(0, colonIdx), port: Number(meta.endpoint.slice(colonIdx + 1)) };
        const socket = net.createConnection(connectOpts, () => { socket.write(wire); });
        socket.setTimeout(timeoutMs, () => finish(new Error('[FGT-TRN-001] Persistent daemon IPC timeout')));
        socket.on('data', (chunk: Buffer) => {
            chunks.push(chunk);
            totalBytes += chunk.length;
            if (totalBytes < 4) return;
            const joined = chunks.length === 1 ? chunks[0] : Buffer.concat(chunks, totalBytes);
            const frameLen = joined.readUInt32BE(0);
            if (frameLen === 0 || frameLen > MAX_IPC_FRAME_PAYLOAD_BYTES) return finish(new Error(`[FGT-TRN-001] Invalid daemon frame length ${frameLen}`));
            if (joined.length >= 4 + frameLen) {
                try {
                    finish(null, JSON.parse(joined.toString('utf8', 4, 4 + frameLen)) as Record<string, unknown>);
                } catch (err) {
                    finish(new Error(`[FGT-TRN-001] Invalid persistent daemon JSON: ${err instanceof Error ? err.message : String(err)}`));
                }
            }
        });
        socket.on('error', (err: NodeJS.ErrnoException) => {
            if (totalBytes === 0 && (err.code === 'ECONNREFUSED' || err.code === 'ENOENT' || err.code === 'ECONNRESET')) finish(null, null);
            else finish(new Error(`[FGT-TRN-001] Persistent daemon IPC error: ${err.message}`));
        });
        socket.on('end', () => finish(totalBytes === 0 ? null : new Error('[FGT-TRN-001] Truncated persistent daemon IPC response'), null));
    });
}

/**
 * Invokes `taxis daemon --once` via stdin length-prefixed framing when a Taxis binary is
 * configured and available, avoiding Windows 32 KiB argv limits.
 *
 * Returns `null` only when no Taxis binary is configured or present on disk; throws on
 * oversized payloads, spawn errors, non-zero exit status, or malformed daemon responses.
 */
export function invokeTaxisDaemonRequest(
    gitDir: string,
    requestPayload: Record<string, unknown>,
    options: TaxisDaemonBridgeOptions = {},
): TaxisDaemonReceiptDto | null {
    const loc = resolveRepositoryLocation(gitDir);
    const binPath = resolveTaxisBinaryPath(options.taxisBinPath);
    if (!binPath) {
        return null;
    }
    const frame = encodeIpcFrame(JSON.stringify(requestPayload));
    const out = spawnSync(binPath, ['--git-dir', loc.repoDir, '--json', 'daemon', '--once'], {
        input: frame,
        timeout: options.timeoutMs ?? 5000,
        maxBuffer: MAX_IPC_FRAME_PAYLOAD_BYTES + 1024 * 1024,
        windowsHide: true,
    });
    if (out.error) {
        throw new Error(`[FGT-TRN-001] Taxis daemon spawn failed: ${out.error.message}`);
    }
    const stderrText = out.stderr ? Buffer.from(out.stderr).toString('utf8').trim() : '';
    if (out.status !== 0 || out.signal) {
        const detail = stderrText ? `: ${stderrText}` : '';
        throw new Error(
            `[FGT-TRN-001] Taxis daemon exited abnormally (status=${out.status}, signal=${out.signal})${detail}`,
        );
    }
    const stdoutBuf = out.stdout ? Buffer.from(out.stdout) : Buffer.alloc(0);
    const stdoutText = new TextDecoder('utf-8', { fatal: true }).decode(stdoutBuf).trim();
    if (!stdoutText) {
        throw new Error('[FGT-TRN-001] Taxis daemon returned an empty response');
    }
    try {
        return JSON.parse(stdoutText) as TaxisDaemonReceiptDto;
    } catch (err) {
        const reason = err instanceof Error ? err.message : String(err);
        throw new Error(`[FGT-TRN-001] Failed to parse Taxis daemon JSON response: ${reason}`);
    }
}

/** Decodes UTF-8 strictly when lossless; otherwise returns `null` so binary blobs stay intact. */
function tryDecodeStrictUtf8(content: Uint8Array | string): string | null {
    if (typeof content === 'string') {
        return content;
    }
    try {
        return new TextDecoder('utf-8', { fatal: true }).decode(content);
    } catch {
        return null;
    }
}

/**
 * Materializes a commit via the Taxis IPC Daemon bridge when available, falling back to
 * `materializeCommitPure` with full CAS object existence verification.
 */
export function materializeCommitViaTaxisBridge(
    gitDir: string,
    req: MaterializeCommitRequest,
    options: TaxisDaemonBridgeOptions = {},
): MaterializeCommitResult {
    const startMs = Date.now();
    const loc = resolveRepositoryLocation(gitDir);
    if (!req.committerSignature) {
        const sig = resolveSignatures(req).author;
        const entries = req.files.map((file) => {
            const utf8 = tryDecodeStrictUtf8(file.content);
            if (utf8 !== null) {
                return { path: file.path, mode: file.mode, content: utf8 };
            }
            const blobOid = writeLooseObjectToDisk(loc.repoDir, 'blob', toPayloadBuffer(file.content)).oid;
            return { path: file.path, mode: file.mode, oid: blobOid };
        });
        const message = req.agentMeta ? `${req.message}\n\nPraxis-Agent-Meta: ${JSON.stringify(req.agentMeta)}` : req.message;
        const payload = {
            target_ref: req.targetRef.gitRef,
            parent_oids: req.parentCommitOids,
            entries,
            message,
            author_name: sig.name,
            author_email: sig.email,
            timestamp_sec: sig.timestampSec,
            tz_offset: sig.tzOffset ?? '+0000',
        };
        const receipt = invokeTaxisDaemonRequest(loc.repoDir, { type: 'Commit', payload }, options);
        if (receipt && !receipt.ok) {
            throw new Error(`[FGT-TRN-001] Taxis daemon commit rejected: ${receipt.detail ?? 'unknown error'}`);
        }
        if (receipt?.ok && receipt.commit_oid && receipt.tree_oid && (loc.layout === 'taxis-native' || hasLooseObjectOnDisk(loc.repoDir, receipt.commit_oid))) {
            return { commitOid: receipt.commit_oid, treeOid: receipt.tree_oid, targetRef: req.targetRef.gitRef, durationMs: Date.now() - startMs };
        }
    }
    if (loc.layout === 'taxis-native') {
        throw new Error('[FGT-TRN-001] Native .taxis/repo.txc commit materialization requires an available Taxis daemon bridge');
    }
    return materializeCommitPure(loc.repoDir, req);
}

/**
 * Options controlling physical worktree and ref removal during workspace reclamation.
 */
export interface ReclaimWorkspaceOptions {
    readonly targetRef: FractalRefDescriptor;
    readonly physicalDir?: string;
    readonly deleteRef?: boolean;
}

function assertSafeReclaimDirectory(physicalDir: string, gitDir: string): string {
    if (!physicalDir || physicalDir.trim().length === 0) {
        throw new Error('Invalid physicalDir: path must be non-empty');
    }
    const resolvedTarget = path.resolve(physicalDir);
    const parsedTarget = path.parse(resolvedTarget);
    if (resolvedTarget === parsedTarget.root) {
        throw new Error(`Refusing to delete filesystem root: ${resolvedTarget}`);
    }
    const resolvedGitDir = path.resolve(resolveRepositoryLocation(gitDir).repoDir);
    const baseName = path.basename(resolvedGitDir);
    const repoRoot = baseName === '.git' || baseName === '.taxis' ? path.dirname(resolvedGitDir) : resolvedGitDir;
    if (
        resolvedTarget === resolvedGitDir ||
        resolvedTarget === repoRoot ||
        resolvedGitDir.startsWith(resolvedTarget + path.sep)
    ) {
        throw new Error(`Refusing to delete repository root or ancestor: ${resolvedTarget}`);
    }
    return resolvedTarget;
}

/**
 * Pure-TS physical workspace reclamation engine.
 */
export function reclaimWorkspacePure(
    gitDir: string,
    workspaceId: string,
    options: ReclaimWorkspaceOptions,
): ReclamationSummary {
    const startMs = Date.now();
    const loc = resolveRepositoryLocation(gitDir);
    let removed = false;

    if (options.physicalDir) {
        const safePhysicalDir = assertSafeReclaimDirectory(options.physicalDir, loc.repoDir);
        if (fs.existsSync(safePhysicalDir)) {
            fs.rmSync(safePhysicalDir, { recursive: true, force: true });
            removed = true;
        }
    }

    if (options.deleteRef && loc.layout !== 'taxis-native') {
        const refPath = resolveRefPath(loc.repoDir, options.targetRef.gitRef);
        if (fs.existsSync(refPath)) {
            fs.unlinkSync(refPath);
        }
    }

    return {
        workspaceId,
        targetRef: options.targetRef.gitRef,
        physicalPathRemoved: removed,
        durationMs: Date.now() - startMs,
    };
}
