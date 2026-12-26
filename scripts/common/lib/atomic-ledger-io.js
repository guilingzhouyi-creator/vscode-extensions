/**
 * Module: Tooling Library — Atomic Ledger & Snapshot Persistence I/O
 * File Path: scripts/common/lib/atomic-ledger-io.js
 * Architecture Role: Shared low-level atomic file writer, directory initializer, and FIFO JSONL
 *   ledger rotator consumed by gate telemetry, commit guardrails, tech-debt corridor, log rotator,
 *   and async audit I/O modules.
 * Dependencies & Triggers: Node.js standard libraries (crypto, fs, path) and ./file-lock (sleepSync);
 *   imported by scripts/common/* loggers and scripts/common/lib/{async-audit-io,gate-envelope-cli}.js.
 * Responsibilities:
 *   1. Ensure target log/ledger directories exist before writing (`ensureLogDirectory`);
 *   2. Stage-and-rename atomic file writes (`writeAtomicFileSync`) supporting strings and Buffers;
 *   3. Perform PID-salted UTF-8 atomic writes with Windows transient-lock retries (`writeAtomicUtf8`);
 *   4. Enforce byte and line quotas on append-only JSONL history ledgers (`rotateHistoryLedgerIfNeeded`).
 * Exit Semantics & Design Rationale: Pure library helpers without process exit calls; atomic writers
 *   clean up orphaned temp files and rethrow I/O errors so callers control fail-soft policies, while
 *   ledger rotation fails soft to preserve uninterrupted gate execution.
 */
'use strict';

const crypto = require('crypto');
const fs = require('fs');
const path = require('path');
const { sleepSync } = require('./file-lock');

const UTF8 = 'utf8';
const WIN32_RENAME_ATTEMPTS = 6;
const WIN32_RETRY_BACKOFF_MS = 5;
const DEFAULT_MAX_HISTORY_LINES = 2000;
const DEFAULT_RETAIN_HISTORY_LINES = 1500;
const DEFAULT_MAX_HISTORY_BYTES = 1024 * 1024;

let stagedWriteSeq = 0;

/**
 * Ensures the target directory exists, creating missing ancestor directories recursively.
 *
 * @param {string} logDir - Target directory path.
 * @returns {void}
 */
function ensureLogDirectory(logDir) {
  if (logDir && !fs.existsSync(logDir)) {
    fs.mkdirSync(logDir, { recursive: true });
  }
}

/**
 * Returns whether an `fs.renameSync` failure on Windows is a transient lock collision.
 *
 * @param {unknown} err - Caught error object.
 * @returns {boolean} True when retrying may succeed.
 */
function isTransientRenameError(err) {
  return Boolean(err && (err.code === 'EPERM' || err.code === 'EBUSY' || err.code === 'EACCES'));
}

/**
 * Best-effort removal of an ephemeral staged temporary file after a failed rename.
 *
 * @param {string} stagedPath - Ephemeral staged file path.
 * @returns {void}
 */
function unlinkStagedQuietly(stagedPath) {
  try {
    if (fs.existsSync(stagedPath)) {
      fs.unlinkSync(stagedPath);
    }
  } catch {
    // Ignore secondary cleanup error for ephemeral staged file.
  }
}

/**
 * Writes payload to a sibling staged file and swaps it into place via `fs.renameSync`.
 *
 * @param {string} targetPath - Destination file path.
 * @param {string|Buffer} content - Content payload to persist.
 * @param {string} encoding - Encoding used when `content` is a string.
 * @param {number} maxAttempts - Maximum rename attempts (for Windows lock backoff).
 * @returns {void}
 */
function commitStagedSwap(targetPath, content, encoding, maxAttempts) {
  const resolved = path.resolve(targetPath);
  ensureLogDirectory(path.dirname(resolved));
  const salt = `${process.pid}.${++stagedWriteSeq}.${crypto.randomBytes(2).toString('hex')}`;
  const stagedPath = path.join(path.dirname(resolved), `.${path.basename(resolved)}.${salt}.staged`);
  fs.writeFileSync(stagedPath, content, encoding);
  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    try {
      fs.renameSync(stagedPath, resolved);
      return;
    } catch (err) {
      if (isTransientRenameError(err) && attempt < maxAttempts) {
        sleepSync(attempt * WIN32_RETRY_BACKOFF_MS);
        continue;
      }
      unlinkStagedQuietly(stagedPath);
      throw err;
    }
  }
}

/**
 * Atomically writes text or binary data using staged temporary swap.
 *
 * @param {string} filePath - Destination file path.
 * @param {string|Buffer} content - Text or Buffer payload to write.
 * @param {string} [encoding='utf8'] - String encoding format.
 * @returns {void}
 */
function writeAtomicFileSync(filePath, content, encoding = UTF8) {
  commitStagedSwap(filePath, content, encoding, 1);
}

/**
 * Atomically writes UTF-8 text via PID-salted staged rename with Windows transient-lock retry.
 *
 * @param {string} targetPath - Destination file path.
 * @param {string} content - UTF-8 text payload.
 * @param {{ ensureTrailingNewline?: boolean }} [options] - Optional formatting flags.
 * @returns {void}
 */
function writeAtomicUtf8(targetPath, content, options = {}) {
  const ensureNewline = options.ensureTrailingNewline !== false;
  const normalized = ensureNewline && !content.endsWith('\n') ? `${content}\n` : content;
  const maxAttempts = process.platform === 'win32' ? WIN32_RENAME_ATTEMPTS : 1;
  commitStagedSwap(targetPath, normalized, UTF8, maxAttempts);
}

/**
 * Truncates an append-only JSONL history ledger using FIFO retention when line or byte quotas trigger.
 *
 * @param {string} ledgerPath - Absolute path to JSONL ledger file.
 * @param {{ maxLines?: number, retainLines?: number, maxBytes?: number }} [options] - Quota bounds.
 * @returns {void}
 */
function rotateHistoryLedgerIfNeeded(ledgerPath, options = {}) {
  if (!ledgerPath || !fs.existsSync(ledgerPath)) return;
  const maxLines = options.maxLines ?? DEFAULT_MAX_HISTORY_LINES;
  const retainLines = options.retainLines ?? DEFAULT_RETAIN_HISTORY_LINES;
  const maxBytes = options.maxBytes ?? DEFAULT_MAX_HISTORY_BYTES;
  try {
    const stat = fs.statSync(ledgerPath);
    const isOverBytes = stat.size >= maxBytes;
    const raw = fs.readFileSync(ledgerPath, UTF8);
    const lines = raw.split(/\r?\n/).filter(Boolean);
    if (!isOverBytes && lines.length <= maxLines) {
      return;
    }
    const retained = lines.slice(-retainLines);
    writeAtomicFileSync(ledgerPath, `${retained.join('\n')}\n`);
  } catch (err) {
    if (err && err.code !== 'ENOENT') {
      process.stderr.write(`[atomic-ledger-io] rotation skipped: ${err.message || String(err)}\n`);
    }
  }
}

module.exports = Object.freeze({
  ensureLogDirectory,
  writeAtomicFileSync,
  writeAtomicUtf8,
  rotateHistoryLedgerIfNeeded,
});
