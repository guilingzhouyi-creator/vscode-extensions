/**
 * Module: Governance — Differential Gate Git Input
 * File Path: scripts/common/lib/staged-diff-input.js
 * Architecture Role: Supplies matching per-file patch and blob content to the differential gate.
 * Dependencies: Git raw and batch object protocols through the shared Git runner.
 * Data Flow: Stage-zero changes yield full object IDs, then regular-file blobs are read by ID.
 * Exit Semantics: Invalid patches, unmerged paths and missing objects abort input collection.
 */
'use strict';

const { GitIndexError, readGitBlobsBatch, runGit } = require('../git-env');

const RAW_HEADER = /^:([0-7]{6}) ([0-7]{6}) ([a-f0-9]{40}|[a-f0-9]{64}) ([a-f0-9]{40}|[a-f0-9]{64}) ([ADMRT][0-9]*)$/;
const REGULAR_FILE = /^100[0-7]{3}$/;
const PATH_DECODER = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
const PATCH_OPTIONS = [
  '-c', 'diff.suppressBlankEmpty=false',
  'diff', '--cached', '--raw', '-z', '--patch', '--no-abbrev', '--no-color',
  '--no-ext-diff', '--no-textconv', '--find-renames', '--submodule=short',
  '--ignore-submodules=none', '--output-indicator-new=+', '--output-indicator-old=-',
  '--output-indicator-context= ', '--inter-hunk-context=0', '--ita-invisible-in-index', '-U0',
];

/** Parses one NUL-delimited raw entry and consumes the corresponding patch section(s). */
function parseEntry(fields, cursor, patches) {
  const header = RAW_HEADER.exec(fields[cursor.field++]);
  const oldPath = fields[cursor.field++];
  if (!header || !oldPath) throw new Error('Invalid or unmerged raw Git diff entry.');
  const [, oldMode, newMode, oldId, newId, status] = header;
  const filePath = status.startsWith('R') ? fields[cursor.field++] : oldPath;
  const patch = patches[cursor.patch++];
  if (!filePath || !patch) throw new Error('Incomplete raw Git diff entry.');
  const oldIsRegular = REGULAR_FILE.test(oldMode);
  const newIsRegular = REGULAR_FILE.test(newMode);
  const newPatch = status === 'T' ? patches[cursor.patch++] : patch;
  if (!newPatch) throw new Error('Incomplete Git type-change patch.');
  return {
    oldPath,
    path: filePath,
    status,
    oldId: oldIsRegular ? oldId : null,
    newId: newIsRegular ? newId : null,
    diff: newIsRegular ? newPatch : oldIsRegular ? patch : '',
  };
}

/** Decodes Git raw headers without interpreting patch path quoting or whitespace in names. */
function parseStagedDiff(raw) {
  if (raw.length === 0) return [];
  const boundary = raw.indexOf('\0\0');
  if (boundary === -1) throw new Error('Missing Git raw diff boundary.');
  const fields = PATH_DECODER.decode(raw.subarray(0, boundary)).split('\0');
  const patchText = raw.subarray(boundary + 2).toString('utf8');
  const patches = patchText.split(/(?:^|\n)diff --git /);
  if (patches.shift() !== '') throw new Error('Invalid Git patch header.');
  const entries = [];
  const cursor = { field: 0, patch: 0 };
  while (cursor.field < fields.length) entries.push(parseEntry(fields, cursor, patches));
  if (cursor.patch !== patches.length) throw new Error('Unexpected Git patch sections.');
  return entries;
}

/** Distinguishes an unborn branch from a ref that Git failed to resolve. */
function referenceExists(repoRoot, ref) {
  try {
    runGit(['show-ref', '--exists', ref], { cwd: repoRoot, stdio: 'pipe' });
    return true;
  } catch (error) {
    if (error.status === 2) return false;
    throw error;
  }
}

/** Resolves the base revision for both diff and attributes, including the first commit. */
function readBaseRevision(repoRoot) {
  try {
    return runGit(['rev-parse', '--verify', '--quiet', 'HEAD'], {
      cwd: repoRoot, encoding: 'utf8',
    }).trim();
  } catch (error) {
    if (error.status !== 1) throw error;
    const headRef = runGit(['symbolic-ref', '--quiet', 'HEAD'], {
      cwd: repoRoot, encoding: 'utf8',
    }).trim();
    if (referenceExists(repoRoot, headRef)) throw error;
    return runGit(['hash-object', '-t', 'tree', '--stdin'], {
      cwd: repoRoot, encoding: 'utf8', input: '', stdio: ['pipe', 'pipe', 'ignore'],
    }).trim();
  }
}

/** Collects patches and immutable blob bytes for every audited staged path. */
function readStagedDiffInput(repoRoot, isAuditable) {
  try {
    const baseRevision = readBaseRevision(repoRoot);
    const raw = runGit(['--no-replace-objects', `--attr-source=${baseRevision}`, ...PATCH_OPTIONS, baseRevision, '--'], {
      cwd: repoRoot, maxBuffer: 32 * 1024 * 1024,
    });
    const stagedEntries = parseStagedDiff(raw);
    const entries = stagedEntries.filter((entry) => isAuditable(entry.path) || isAuditable(entry.oldPath));
    for (const entry of entries) {
      if (isAuditable(entry.path) && isAuditable(entry.oldPath)) continue;
      if (isAuditable(entry.path)) {
        entry.oldId = null;
        entry.status = 'A';
      } else {
        entry.path = entry.oldPath;
        entry.newId = null;
        entry.status = 'D';
      }
      // Across the audited boundary, account for the full source side of the rename.
      entry.diff = null;
    }
    const ids = new Set();
    for (const entry of entries) {
      if (entry.oldId !== null) ids.add(entry.oldId);
      if (entry.newId !== null) ids.add(entry.newId);
    }
    const blobs = readGitBlobsBatch(repoRoot, ids);
    const content = (id) => id === null ? null : blobs.get(id);
    const files = entries.map((entry) => ({
      path: entry.path,
      status: entry.status,
      diff: entry.diff,
      before: content(entry.oldId),
      after: content(entry.newId),
    }));
    return { stagedCount: stagedEntries.length, files };
  } catch (error) {
    throw new GitIndexError(error);
  }
}

module.exports = { readStagedDiffInput };
