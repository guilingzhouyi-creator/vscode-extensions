/**
 * Module: Tooling / Staged Differential Diff & Weighted ELOC Line Classifier
 * File Path: scripts/common/lib/differential-diff-parser.js
 * Architecture Role: Staged git diff parser and weighted ELOC line semantic classifier
 * Dependencies & Triggers: Consumed by gate-differential-bounds.js, pre-commit-gate, and CLI audits
 * Responsibilities:
 *   1. Classify diff line semantics with stateful multi-line block comment tracking;
 *   2. Run git diff --cached and evaluate per-file physical/effective line metrics;
 *   3. Collect staged status list and dual-ledger Jeffreys Beta(0.5, 0.5) admission samples.
 * Exit Semantics & Design Rationale: Pure functional evaluator aligned with diff-bounds-contract.json.
 *   Maintains 100% behavioral parity with fg-algorithms::diff::eloc_5d and fg-gate::diff_bounds.
 */

'use strict';

const fs = require('fs');
const path = require('path');
const {
  LINE_BLANK,
  LINE_COMMENT,
  LINE_DOC_COMMENT,
  LINE_TRAMPOLINE,
  LINE_SUBSTANTIVE,
  isMechanicalTrampoline,
  classifyLineWithState,
  classifyLine,
} = require('./eloc-line-classifier');

const DIFF_BOUNDS_CONTRACT = Object.freeze(require('../diff-bounds-contract.json'));
const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');

const CODE_EXTENSIONS = new Set([
  '.ts', '.tsx', '.js', '.jsx', '.rs', '.gd', '.py', '.sh', '.bash', '.ps1',
]);

const EXEMPT_EXTENSIONS = new Set([
  '.md', '.json', '.yml', '.yaml', '.txt', '.toml', '.svg', '.png', '.lock',
]);

/**
 * Checks if a file path belongs to auditable code files.
 *
 * @param {string} filePath - Path relative to repo root.
 * @returns {boolean} True if auditable source file.
 */
function isAuditableCodeFile(filePath) {
  const ext = path.extname(filePath).toLowerCase();
  if (EXEMPT_EXTENSIONS.has(ext)) return false;
  return CODE_EXTENSIONS.has(ext);
}

/**
 * Parses one NDJSON record into normalized `{ turnover, passed }` form supporting both ledgers.
 *
 * @param {string} trimmedLine - Raw NDJSON record line.
 * @returns {{ turnover: number, passed: boolean } | null} Parsed sample or null.
 */
function parseLedgerSample(trimmedLine) {
  try {
    const parsed = JSON.parse(trimmedLine);
    const turnover =
      typeof parsed.turnover === 'number'
        ? parsed.turnover
        : typeof parsed.netSemanticTurnover === 'number'
          ? parsed.netSemanticTurnover
          : null;
    if (turnover === null || !Number.isFinite(turnover)) return null;
    let passed = turnover >= DIFF_BOUNDS_CONTRACT.empiricalAdmission.turnoverFloor;
    if (typeof parsed.passed === 'boolean') passed = parsed.passed;
    else if (typeof parsed.gatePassed === 'boolean') passed = parsed.gatePassed;
    else if (typeof parsed.verdict === 'string') passed = parsed.verdict === 'ADMITTED';
    return { turnover, passed };
  } catch {
    return null;
  }
}

/**
 * Reads recent admission trajectory samples from both Taxis and auto-refactor NDJSON ledgers.
 *
 * @returns {Array<{ turnover: number, passed: boolean }>}
 */
function loadRecentAdmissionSamples() {
  const candidateLedgers = [
    path.join(REPO_ROOT, DIFF_BOUNDS_CONTRACT.ledgers.taxisRelative),
    ...(DIFF_BOUNDS_CONTRACT.ledgers.taxisLegacyRelative
      ? [path.join(REPO_ROOT, DIFF_BOUNDS_CONTRACT.ledgers.taxisLegacyRelative)]
      : []),
    path.join(REPO_ROOT, DIFF_BOUNDS_CONTRACT.ledgers.autoRefactorRelative),
    path.join(REPO_ROOT, 'auto-refactor', DIFF_BOUNDS_CONTRACT.ledgers.autoRefactorRelative),
  ];
  const samples = [];
  for (const ledgerPath of candidateLedgers) {
    if (!fs.existsSync(ledgerPath)) continue;
    try {
      const content = fs.readFileSync(ledgerPath, 'utf8');
      for (const line of content.split(/\r?\n/)) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        const sample = parseLedgerSample(trimmed);
        if (sample) samples.push(sample);
      }
    } catch {
      // Ignore unreadable ledger file
    }
  }
  return samples;
}

/**
 * Reads historical turnover numbers from dual admission ledgers.
 *
 * @returns {number[]}
 */
function loadRecentTurnoverRecords() {
  return loadRecentAdmissionSamples().map((sample) => sample.turnover);
}

/**
 * Normalizes mixed numeric/sample trajectory inputs into `{ turnover, passed }` records.
 *
 * @param {Array<number | { turnover?: number, netSemanticTurnover?: number, passed?: boolean, gatePassed?: boolean, verdict?: string }>} entries
 * @param {number} floor
 * @returns {Array<{ turnover: number, passed: boolean }>}
 */
function normalizeTrajectorySamples(entries, floor) {
  if (!Array.isArray(entries)) return [];
  const normalized = [];
  for (const entry of entries) {
    if (typeof entry === 'number' && Number.isFinite(entry)) {
      normalized.push({ turnover: entry, passed: entry >= floor });
      continue;
    }
    if (!entry || typeof entry !== 'object') continue;
    const turnover =
      typeof entry.turnover === 'number'
        ? entry.turnover
        : typeof entry.netSemanticTurnover === 'number'
          ? entry.netSemanticTurnover
          : null;
    if (turnover === null || !Number.isFinite(turnover)) continue;
    let passed = turnover >= floor;
    if (typeof entry.passed === 'boolean') passed = entry.passed;
    else if (typeof entry.gatePassed === 'boolean') passed = entry.gatePassed;
    else if (typeof entry.verdict === 'string') passed = entry.verdict === 'ADMITTED';
    normalized.push({ turnover, passed });
  }
  return normalized;
}

/**
 * Calculates Bayesian Jeffreys Beta(0.5, 0.5) empirical admission threshold aligned with SSOT contract.
 *
 * Accepts either raw numeric turnovers or structured `{ turnover, passed }` samples. Uses population
 * variance via Welford's algorithm and pass-rate Jeffreys posterior `(passCount + 0.5) / (N + 1.0)`.
 *
 * @param {Array<number | { turnover: number, passed?: boolean }>} recentInput
 * @param {number} [floor]
 * @param {number} [cap]
 * @param {{ currentComplexity?: number, currentEloc?: number }} [options]
 * @returns {number} Calibrated empirical threshold clamped to [floor, cap].
 */
function calculateEmpiricalAdmissionThreshold(
  recentInput,
  floor = DIFF_BOUNDS_CONTRACT.empiricalAdmission.turnoverFloor,
  cap = DIFF_BOUNDS_CONTRACT.empiricalAdmission.turnoverCap,
  options = {},
) {
  const policy = DIFF_BOUNDS_CONTRACT.empiricalAdmission;
  const samples = normalizeTrajectorySamples(recentInput, floor).slice(-policy.trajectoryWindowSize);
  if (samples.length < policy.minTrajectorySamples) {
    return floor;
  }

  let validCount = 0;
  let runningMean = 0;
  let secondMomentSum = 0;
  let passCount = 0;

  for (const sample of samples) {
    validCount += 1;
    if (sample.passed) passCount += 1;
    const delta = sample.turnover - runningMean;
    runningMean += delta / validCount;
    const deltaAfter = sample.turnover - runningMean;
    secondMomentSum += delta * deltaAfter;
  }

  if (validCount < policy.minTrajectorySamples) {
    return floor;
  }

  const variance = Math.max(0, secondMomentSum / validCount);
  const standardDeviation = Math.sqrt(variance);
  const posteriorConfidence =
    (passCount + policy.jeffreysPriorAlpha) /
    (validCount + policy.jeffreysPriorAlpha + policy.jeffreysPriorBeta);

  const complexity = Number(options.currentComplexity || 0);
  const eloc = Math.max(1, Number(options.currentEloc || 1));
  const rawNoise = Number.isFinite(complexity) && complexity > 0 ? complexity / eloc : 0;
  const noiseFactor = Math.min(Math.max(rawNoise, 0), policy.maxNoiseCeiling) / policy.maxNoiseCeiling;

  const statisticalCenter = Math.max(0, runningMean - policy.stdDevDiscountFactor * standardDeviation);
  const calibrated = statisticalCenter * (1.0 - noiseFactor) * posteriorConfidence;
  const clamped = Math.min(Math.max(calibrated, floor), cap);
  return Math.round(clamped * 100) / 100;
}

/**
 * Classifies every line of a file text snapshot in stateful block-comment order (1-based indexed).
 *
 * @param {string} sourceText - Full file content at a given git revision/index.
 * @param {string} [filePath=''] - Optional path whose extension selects language-specific comment syntax.
 * @returns {number[]} 0-based array mapping lineIdx -> LINE_* constant.
 */
function classifyAllLinesWithState(sourceText, filePath = '') {
  const ext = filePath ? path.extname(filePath).toLowerCase() : '';
  const state = { inBlockComment: false, inDocComment: false };
  return sourceText.split(/\r?\n/).map((line) => classifyLineWithState(line, state, ext));
}

/** Resolves a hunk line against full revision context, with stateful fallback for absent blobs. */
function resolveDiffLineKind(line, lineNumber, kinds, fallbackState, ext = '') {
  const index = lineNumber - 1;
  if (kinds && index >= 0 && index < kinds.length) {
    return kinds[index];
  }
  return classifyLineWithState(line.slice(1), fallbackState, ext);
}

/** Accumulates hunk counts using full-file classifications and revision line coordinates. */
function countClassifiedDiffLines(diffRaw, oldLineKinds, newLineKinds, ext = '') {
  const counts = {
    physAdd: 0,
    physDel: 0,
    substantiveAdd: 0,
    substantiveDel: 0,
    nonCommentNonBlankAdd: 0,
    docCommentAdd: 0,
    blankAdd: 0,
    executableDel: 0,
  };
  let oldLineNum = 0;
  let newLineNum = 0;
  const addFallbackState = { inBlockComment: false, inDocComment: false };
  const delFallbackState = { inBlockComment: false, inDocComment: false };
  let inHunk = false;
  for (const line of diffRaw.split(/\r?\n/)) {
    const hunkMatch = /^@@\s+-(\d+)(?:,\d+)?\s+\+(\d+)(?:,\d+)?\s+@@/.exec(line);
    if (hunkMatch) {
      oldLineNum = Number(hunkMatch[1]);
      newLineNum = Number(hunkMatch[2]);
      inHunk = true;
      continue;
    }
    if (!inHunk) {
      continue;
    }
    if (line.startsWith(' ')) {
      oldLineNum += 1;
      newLineNum += 1;
      continue;
    }
    if (line.startsWith('+')) {
      counts.physAdd += 1;
      const kind = resolveDiffLineKind(line, newLineNum++, newLineKinds, addFallbackState, ext);
      counts.substantiveAdd += Number(kind === LINE_SUBSTANTIVE);
      counts.nonCommentNonBlankAdd += Number(kind === LINE_SUBSTANTIVE || kind === LINE_TRAMPOLINE);
      counts.docCommentAdd += Number(kind === LINE_DOC_COMMENT);
      counts.blankAdd += Number(kind === LINE_BLANK);
    } else if (line.startsWith('-')) {
      counts.physDel += 1;
      const kind = resolveDiffLineKind(line, oldLineNum++, oldLineKinds, delFallbackState, ext);
      counts.substantiveDel += Number(kind === LINE_SUBSTANTIVE);
      counts.executableDel += Number(kind === LINE_SUBSTANTIVE || kind === LINE_TRAMPOLINE);
    }
  }
  return counts;
}

/** Counts a full source addition or deletion when a rename crosses the audit boundary. */
function countEntireSide(content, lineKinds, added) {
  const physical = content === '' ? 0 : lineKinds.length - Number(content.endsWith('\n'));
  let substantive = 0;
  let executable = 0;
  let docComment = 0;
  let blank = 0;
  for (let index = 0; index < physical; index++) {
    const kind = lineKinds[index];
    substantive += Number(kind === LINE_SUBSTANTIVE);
    executable += Number(kind === LINE_SUBSTANTIVE || kind === LINE_TRAMPOLINE);
    docComment += Number(kind === LINE_DOC_COMMENT);
    blank += Number(kind === LINE_BLANK);
  }
  return {
    physAdd: added ? physical : 0,
    physDel: added ? 0 : physical,
    substantiveAdd: added ? substantive : 0,
    substantiveDel: added ? 0 : substantive,
    nonCommentNonBlankAdd: added ? executable : 0,
    docCommentAdd: added ? docComment : 0,
    blankAdd: added ? blank : 0,
    executableDel: added ? 0 : executable,
  };
}

/** Evaluates a patch against the before and after blobs identified by Git. */
function evaluateStagedFile(entry) {
  const ext = entry.path ? path.extname(entry.path).toLowerCase() : '';
  const oldLineKinds = entry.before === null ? null : classifyAllLinesWithState(entry.before, entry.path);
  const newLineKinds = entry.after === null ? null : classifyAllLinesWithState(entry.after, entry.path);

  const counts = entry.diff === null
    ? countEntireSide(entry.after ?? entry.before ?? '', newLineKinds ?? oldLineKinds ?? [], entry.after !== null)
    : countClassifiedDiffLines(entry.diff, oldLineKinds, newLineKinds, ext);
  const {
    physAdd,
    physDel,
    substantiveAdd,
    substantiveDel,
    nonCommentNonBlankAdd,
    docCommentAdd,
    blankAdd,
    executableDel,
  } = counts;

  const substantiveRatio = physAdd > 0 ? nonCommentNonBlankAdd / physAdd : 1.0;
  const tspr = physAdd === 0 ? 1.0 : nonCommentNonBlankAdd > 0 ? substantiveAdd / nonCommentNonBlankAdd : 0.0;

  return {
    path: entry.path,
    isNew: entry.status === 'A',
    physAdd,
    physDel,
    elocAdd: substantiveAdd,
    elocDel: substantiveDel,
    nonCommentNonBlankAdd,
    docCommentAdd,
    blankAdd,
    executableDel,
    substantiveRatio,
    tspr,
  };
}

module.exports = Object.freeze({
  REPO_ROOT,
  DIFF_BOUNDS_CONTRACT,
  CODE_EXTENSIONS,
  EXEMPT_EXTENSIONS,
  LINE_BLANK,
  LINE_COMMENT,
  LINE_DOC_COMMENT,
  LINE_TRAMPOLINE,
  LINE_SUBSTANTIVE,
  classifyLine,
  classifyLineWithState,
  isMechanicalTrampoline,
  isAuditableCodeFile,
  loadRecentAdmissionSamples,
  loadRecentTurnoverRecords,
  calculateEmpiricalAdmissionThreshold,
  evaluateStagedFile,
});
