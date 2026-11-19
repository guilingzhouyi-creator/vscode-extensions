/**
 * Module: Tooling Library — Safe JSON Reading, Filtered File Collection & Worktree Probing
 * File Path: scripts/common/lib/fs-json-utils.js
 * Architecture Role: Shared filesystem, JSON parsing, and Git worktree detection primitives
 *   eliminating duplicated boilerplate across governance validators and audit scripts.
 * Dependencies & Triggers: Pure Node.js built-ins (fs, path); consumed by scripts/common/*
 *   validators, evaluators, and hook/range tools.
 * Responsibilities:
 *   1. Safely read and parse UTF-8 JSON files with caller-specified fallback (`readJsonSafe`);
 *   2. Recursively collect files matching extension and directory-ignore filters (`collectFilesByFilter`);
 *   3. Detect whether a directory resides inside a Git worktree and resolve its root (`probeWorktree`).
 * Exit Semantics & Design Rationale: Pure library helpers with zero `process.exit` calls and zero
 *   side effects; `readJsonSafe` and `collectFilesByFilter` fail soft on missing/corrupt inputs.
 */
'use strict';

const fs = require('fs');
const path = require('path');

/**
 * Safely reads and parses a UTF-8 JSON file on disk, returning `fallback` when missing or invalid.
 *
 * @template T
 * @param {string} filePath - Path to JSON file.
 * @param {T} [fallback=null] - Fallback value returned when missing, unreadable, or malformed.
 * @returns {any|T} Parsed JSON value or `fallback`.
 */
function readJsonSafe(filePath, fallback = null) {
  if (!filePath) return fallback;
  try {
    if (!fs.existsSync(filePath)) return fallback;
    return JSON.parse(fs.readFileSync(filePath, 'utf8'));
  } catch {
    return fallback;
  }
}

/**
 * Recursively collects file paths under `rootDir` matching optional extension and ignore sets.
 *
 * @param {string} rootDir - Root directory to traverse.
 * @param {object} [opts] - Traversal filter options.
 * @param {Set<string>|string[]} [opts.extensions] - Allowed file extensions (including leading dot).
 * @param {Set<string>|string[]} [opts.ignoredDirs] - Directory names to skip.
 * @param {string[]} [opts.acc] - Optional target accumulator array.
 * @returns {string[]} Collected file paths.
 */
function collectFilesByFilter(rootDir, opts = {}) {
  const acc = Array.isArray(opts.acc) ? opts.acc : [];
  if (!rootDir || !fs.existsSync(rootDir)) return acc;

  const ignored = opts.ignoredDirs instanceof Set
    ? opts.ignoredDirs
    : new Set(Array.isArray(opts.ignoredDirs) ? opts.ignoredDirs : []);
  const extSet = opts.extensions instanceof Set
    ? opts.extensions
    : (Array.isArray(opts.extensions) ? new Set(opts.extensions) : null);

  for (const entry of fs.readdirSync(rootDir, { withFileTypes: true })) {
    if (ignored.has(entry.name)) continue;
    const full = path.join(rootDir, entry.name);
    if (entry.isDirectory()) {
      collectFilesByFilter(full, { extensions: extSet, ignoredDirs: ignored, acc });
      continue;
    }
    if (!extSet || extSet.has(path.extname(entry.name))) {
      acc.push(full);
    }
  }
  return acc;
}

/**
 * Detects whether a directory resides inside a Git worktree and resolves its top-level root.
 *
 * @param {string} repoRoot - Directory to probe.
 * @param {function(string[], string): { ok: boolean, stdout: string }} runGitFn - Git runner callback.
 * @returns {{ ok: boolean, root: string }} Probe outcome; `root` is empty when outside a worktree.
 */
function probeWorktree(repoRoot, runGitFn) {
  if (typeof runGitFn !== 'function') {
    throw new TypeError('probeWorktree requires a runGitFn callback');
  }
  const probe = runGitFn(['rev-parse', '--is-inside-work-tree'], repoRoot);
  if (!probe.ok || probe.stdout.trim() !== 'true') {
    return { ok: false, root: '' };
  }
  const topLevel = runGitFn(['rev-parse', '--show-toplevel'], repoRoot);
  const root = topLevel.stdout.trim();
  if (!topLevel.ok || root.length === 0) {
    return { ok: false, root: '' };
  }
  return { ok: true, root };
}

module.exports = Object.freeze({
  readJsonSafe,
  collectFilesByFilter,
  probeWorktree,
});
