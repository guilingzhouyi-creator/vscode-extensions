/**
 * Module: Tooling — Subproject Telemetry IO & Freshness Collectors
 * File Path: scripts/common/lib/audit-telemetry-io.js
 * Architecture Role: Low-level report readers and freshness metadata evaluators for
 *   auto-refactor and fractal-git subproject audit artifacts.
 * Dependencies & Triggers: Consumes Node.js `fs`, `path`, `./fs-json-utils`; consumed by
 *   `./audit-subproject-collectors.js`.
 * Responsibilities:
 *   1. Parse finite scalar and severity buckets safely from JSON reports.
 *   2. Compute report freshness age in minutes and flag stale artifacts (`> 24h`).
 *   3. Collect live untracked/baseline telemetry for `auto-refactor` and `fractal-git`.
 * Exit Semantics & Design Rationale: Pure read-only helpers failing closed on missing files.
 */
'use strict';

const fs = require('fs');
const path = require('path');
const { readJsonSafe } = require('./fs-json-utils');

const STALE_THRESHOLD_MINUTES = 24 * 60;
const MS_PER_MINUTE = 60_000;

function toFiniteNumber(val) {
  return typeof val === 'number' && Number.isFinite(val) ? val : null;
}

function normalizeSeverityBucket(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  return {
    error: Number(src.error ?? src.errors ?? 0) || 0,
    warning: Number(src.warning ?? src.warns ?? src.warnings ?? 0) || 0,
    info: Number(src.info ?? 0) || 0,
  };
}

function measureFileFreshness(absPath, rawTimestamp, nowMs) {
  if (!absPath || !fs.existsSync(absPath)) {
    return { source: null, generatedAt: null, ageMinutes: null, isStale: true, exists: false };
  }
  let mtimeMs = nowMs;
  try {
    mtimeMs = fs.statSync(absPath).mtimeMs;
  } catch {
    mtimeMs = nowMs;
  }
  const parsedMs = rawTimestamp && typeof rawTimestamp === 'string' ? Date.parse(rawTimestamp) : NaN;
  const effectiveMs = Number.isFinite(parsedMs) ? parsedMs : mtimeMs;
  const ageMinutes = Math.max(0, Math.round((nowMs - effectiveMs) / MS_PER_MINUTE));
  return {
    source: absPath,
    generatedAt: new Date(effectiveMs).toISOString(),
    ageMinutes,
    isStale: ageMinutes > STALE_THRESHOLD_MINUTES,
    exists: true,
  };
}

function toRelFreshness(rootDir, meta) {
  if (!meta.source) return meta;
  return { ...meta, source: path.relative(rootDir, meta.source).replace(/\\/g, '/') };
}

function getField(obj, key) {
  return obj ? obj[key] : undefined;
}

function firstDefined(values) {
  for (let i = 0; i < values.length; i++) {
    if (values[i] !== null && values[i] !== undefined) return values[i];
  }
  return null;
}

function firstTruthy(values) {
  for (let i = 0; i < values.length; i++) {
    if (values[i]) return values[i];
  }
  return null;
}

function findAutoRefactorPair(rootDir) {
  const candidates = [
    {
      aas: path.join(rootDir, '.audit-logs', 'auto-refactor-latest.aas.json'),
      base: path.join(rootDir, '.audit-logs', 'auto-refactor-latest.json'),
    },
    {
      aas: path.join(rootDir, 'auto-refactor', 'reports', 'self-audit-baseline.aas.json'),
      base: path.join(rootDir, 'auto-refactor', 'reports', 'self-audit-baseline.json'),
    },
  ];
  for (const pair of candidates) {
    const aas = readJsonSafe(pair.aas);
    const base = readJsonSafe(pair.base);
    if (aas || base) {
      return { aas, base, sourcePath: aas ? pair.aas : pair.base };
    }
  }
  return { aas: null, base: null, sourcePath: null };
}

function collectReceiptFallback(rootDir, nowMs) {
  const receiptPath = path.join(rootDir, 'auto-refactor', 'reports', 'audit-receipt.json');
  const rc = readJsonSafe(receiptPath);
  if (!rc || rc.schemaVersion !== '1.0') {
    return {
      compositeScore: null, grade: null, tenDimensions: null, cai: null,
      sqaleMinutes: null, totalIssues: 0, severity: normalizeSeverityBucket(null),
      freshness: measureFileFreshness(null, null, nowMs),
    };
  }
  const cai = rc.confidence != null ? Number((Number(rc.confidence) * 100).toFixed(2)) : null;
  return {
    compositeScore: toFiniteNumber(rc.healthScore),
    grade: rc.grade || null,
    tenDimensions: rc.dimensions || null,
    cai,
    sqaleMinutes: null,
    totalIssues: Number(rc.issuesTotal || 0) || 0,
    severity: normalizeSeverityBucket(null),
    freshness: toRelFreshness(rootDir, measureFileFreshness(receiptPath, rc.timestamp, nowMs)),
  };
}

function collectAutoRefactorTelemetry(rootDir, nowMs) {
  const { aas, base, sourcePath } = findAutoRefactorPair(rootDir);
  if (!aas && !base) return collectReceiptFallback(rootDir, nowMs);

  const health = getField(aas, 'schema') === 'aas-v1' ? getField(aas, 'health') : null;
  const metrics = getField(base, 'metrics');
  const healthCounts = getField(health, 'counts');
  const severity = normalizeSeverityBucket(firstTruthy([healthCounts, getField(metrics, 'bySeverity')]));
  const rawTotal = firstDefined([
    getField(healthCounts, 'total'),
    getField(metrics, 'totalIssues'),
    getField(metrics, 'unsuppressedIssues'),
    0,
  ]);
  const totalIssues = Number(rawTotal) || severity.error + severity.warning + severity.info;
  const sqaleMin = firstDefined([
    getField(getField(health, 'sqale'), 'remediationMinutes'),
    getField(getField(metrics, 'sqale'), 'remediationMinutes'),
  ]);
  const ts = firstTruthy([getField(aas, 'timestamp'), getField(base, 'timestamp')]);

  return {
    compositeScore: toFiniteNumber(firstDefined([
      getField(health, 'score'),
      getField(metrics, 'compositeScore'),
      getField(base, 'compositeScore'),
    ])),
    grade: firstTruthy([getField(health, 'grade'), getField(metrics, 'grade')]),
    tenDimensions: firstTruthy([getField(aas, 'dimensions'), getField(base, 'tenDimensions')]),
    cai: toFiniteNumber(firstDefined([
      getField(health, 'cai'),
      getField(base, 'autonomyRate'),
      getField(metrics, 'autonomyRate'),
      getField(base, 'cai'),
    ])),
    sqaleMinutes: toFiniteNumber(sqaleMin),
    totalIssues,
    severity,
    freshness: toRelFreshness(rootDir, measureFileFreshness(sourcePath, ts, nowMs)),
  };
}

function collectFractalGitTelemetry(rootDir, nowMs) {
  const reportPath = path.join(rootDir, 'fractal-git', 'reports', 'audit-latest.json');
  const fgData = readJsonSafe(reportPath);
  const summary = fgData?.summary;
  if (!fgData || !summary) {
    return {
      compositeScore: null, tenDimensions: null, cai: null, sqaleMinutes: null,
      totalIssues: 0, severity: normalizeSeverityBucket(null),
      freshness: measureFileFreshness(null, null, nowMs),
    };
  }

  let compositeScore = toFiniteNumber(
    summary.compositeScore > 0 ? summary.compositeScore : fgData.qualityEnvelope?.composite_score,
  );
  if (compositeScore === null && Number(summary.checks) > 0) {
    const ratio = Number(summary.byStatus?.PASS || 0) / Number(summary.checks);
    const warn = Number(summary.bySeverity?.warning || 0);
    const err = Number(summary.bySeverity?.error || 0);
    const baseline = toFiniteNumber(summary.bayesianConfidence?.credibleScore) ?? 100.0 * ratio;
    compositeScore = Math.max(15.0, Number((baseline - warn * 0.035 - err * 5.0).toFixed(2)));
  }

  const astSev = normalizeSeverityBucket(summary.astIssues?.bySeverity || summary.bySeverity);
  const totalIssues =
    Number(summary.astIssues?.issuesTotal ?? astSev.error + astSev.warning + astSev.info) || 0;

  return {
    compositeScore,
    tenDimensions: fgData.tenDimensions || null,
    cai: toFiniteNumber(summary.caiIndex ?? fgData.qualityEnvelope?.cai_score),
    sqaleMinutes: toFiniteNumber(summary.sqaleMinutes),
    totalIssues,
    severity: astSev,
    freshness: toRelFreshness(rootDir, measureFileFreshness(reportPath, fgData.generatedAt, nowMs)),
  };
}

module.exports = Object.freeze({
  STALE_THRESHOLD_MINUTES,
  toFiniteNumber,
  normalizeSeverityBucket,
  measureFileFreshness,
  toRelFreshness,
  collectAutoRefactorTelemetry,
  collectFractalGitTelemetry,
});
