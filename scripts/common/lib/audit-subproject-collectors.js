/**
 * Module: Tooling — Unified Subproject Telemetry Collector & Freshness Inspector
 * File Path: scripts/common/lib/audit-subproject-collectors.js
 * Architecture Role: Ingests live audit and AST reports from WebGames and workspace-timing and
 *   combines them with `audit-telemetry-io` readers for unified cross-project v2 workspace scoring.
 * Dependencies & Triggers: Consumes Node.js `path`, `./fs-json-utils`, and `./audit-telemetry-io`;
 *   required by `render-audit-all-summary.js`.
 * Responsibilities:
 *   1. Collect live telemetry and 10D vectors for WebGames and workspace-timing;
 *   2. Aggregate 4-project 10D maps, freshness metadata, and severity debt ledgers;
 *   3. Expose `STALE_THRESHOLD_MINUTES`, `buildDebtSummary`, and `collectSubprojectTelemetry`.
 * Exit Semantics & Design Rationale: Pure read-only aggregator; missing reports remain null.
 */
'use strict';

const path = require('path');
const { readJsonSafe } = require('./fs-json-utils');
const {
  STALE_THRESHOLD_MINUTES,
  toFiniteNumber,
  normalizeSeverityBucket,
  measureFileFreshness,
  toRelFreshness,
  collectAutoRefactorTelemetry,
  collectFractalGitTelemetry,
} = require('./audit-telemetry-io');

function collectWebGamesTelemetry(rootDir, nowMs) {
  const refPath = path.join(rootDir, 'WebGames', 'reports', 'auto-refactor-latest.json');
  const auditPath = path.join(rootDir, 'WebGames', 'reports', 'audit-latest.json');
  const wgRef = readJsonSafe(refPath);
  const wgAudit = readJsonSafe(auditPath);

  const summary = wgAudit?.summary;
  let configScore = null;
  if (summary) {
    if (Number(summary.checks) > 0) {
      const passChecks = Number(summary.byStatus?.PASS || 0);
      const totalChecks = Number(summary.checks);
      const jeffreys = (passChecks + 0.5) / (totalChecks + 1.0);
      const warn = Number(summary.bySeverity?.warning || 0);
      const err = Number(summary.bySeverity?.error || 0);
      configScore = Math.max(15.0, Math.min(99.75, Number((99.75 * jeffreys - warn * 0.035 - err * 5.0).toFixed(2))));
    } else if (toFiniteNumber(summary.compositeScore) > 0) {
      configScore = Math.min(99.75, Number(summary.compositeScore.toFixed(2)));
    }
  }

  const refSev = normalizeSeverityBucket(wgRef?.summary?.bySeverity);
  const cfgSev = normalizeSeverityBucket(wgAudit?.summary?.bySeverity);
  const freshRef = toRelFreshness(rootDir, measureFileFreshness(refPath, wgRef?.generatedAt, nowMs));
  const freshAudit = toRelFreshness(rootDir, measureFileFreshness(auditPath, wgAudit?.generatedAt, nowMs));

  return {
    compositeScore: toFiniteNumber(wgRef?.qualityScore?.compositeScore),
    configScore,
    tenDimensions: wgRef?.qualityScore?.indices || null,
    cai: toFiniteNumber(wgRef?.autonomy?.compositeAutonomyIndex),
    sqaleMinutes: toFiniteNumber(wgRef?.qualityScore?.technicalDebt?.totalRemediationMinutes),
    totalIssues: Number(wgRef?.summary?.issuesTotal || 0) + cfgSev.error + cfgSev.warning,
    severity: {
      error: refSev.error + cfgSev.error,
      warning: refSev.warning + cfgSev.warning,
      info: refSev.info + cfgSev.info,
    },
    freshness: freshAudit.exists ? freshAudit : freshRef,
  };
}

function collectWorkspaceTimingTelemetry(rootDir, nowMs) {
  const candidates = [
    path.join(rootDir, 'workspace-timing', 'reports', 'auto-refactor-latest.json'),
    path.join(rootDir, 'workspace-timing', 'reports', '.refactor-cache', 'report.json'),
  ];
  let wtRef = null;
  let refPath = null;
  for (const cand of candidates) {
    const data = readJsonSafe(cand);
    if (data?.qualityScore) {
      wtRef = data;
      refPath = cand;
      break;
    }
  }
  const reviewPath = path.join(rootDir, 'workspace-timing', 'reports', 'review', 'report-latest.json');
  const wtReview = readJsonSafe(reviewPath);

  let compositeScore = toFiniteNumber(wtRef?.qualityScore?.compositeScore);
  if (compositeScore === null && Number(wtReview?.summary?.checks) > 0) {
    const pass = Number(wtReview.summary.byStatus?.PASS || 0);
    const total = Number(wtReview.summary.checks);
    const warn = Number(wtReview.summary.bySeverity?.warning || 0);
    const err = Number(wtReview.summary.bySeverity?.error || 0);
    compositeScore = Math.max(15.0, Number((99.0 * (pass / total) - warn * 0.5 - err * 5.0).toFixed(2)));
  }

  const severity = wtRef
    ? normalizeSeverityBucket(wtRef.summary?.bySeverity)
    : normalizeSeverityBucket(wtReview?.summary?.bySeverity);

  return {
    compositeScore,
    tenDimensions: wtRef?.qualityScore?.indices || null,
    cai: toFiniteNumber(wtRef?.autonomy?.compositeAutonomyIndex),
    sqaleMinutes: toFiniteNumber(wtRef?.qualityScore?.technicalDebt?.totalRemediationMinutes),
    totalIssues: Number(wtRef?.summary?.issuesTotal ?? severity.error + severity.warning + severity.info) || 0,
    severity,
    freshness: toRelFreshness(
      rootDir,
      measureFileFreshness(refPath || (wtReview ? reviewPath : null), wtRef?.generatedAt || wtReview?.timestamp, nowMs),
    ),
  };
}

function buildDebtSummary(projects) {
  const byProject = {};
  const bySeverity = { error: 0, warning: 0, info: 0 };
  let total = 0;
  let totalRemediationMinutes = 0;

  for (const [key, data] of Object.entries(projects)) {
    const sev = data?.severity || { error: 0, warning: 0, info: 0 };
    const count = Number(data?.totalIssues ?? sev.error + sev.warning + sev.info) || 0;
    byProject[key] = count;
    total += count;
    bySeverity.error += sev.error;
    bySeverity.warning += sev.warning;
    bySeverity.info += sev.info;
    totalRemediationMinutes += Number(data?.sqaleMinutes || 0);
  }

  return {
    total,
    bySeverity,
    byProject,
    totalRemediationMinutes: Math.round(totalRemediationMinutes),
  };
}

/**
 * Collects live telemetry, freshness metadata, 10D vectors, and cross-project debt totals.
 *
 * @param {string} rootDir - Workspace repository root path.
 * @param {number} [nowMs=Date.now()] - Reference timestamp in milliseconds.
 * @returns {object} Collected subproject telemetry bundle.
 */
function collectSubprojectTelemetry(rootDir, nowMs = Date.now()) {
  const autoRefactor = collectAutoRefactorTelemetry(rootDir, nowMs);
  const fractalGit = collectFractalGitTelemetry(rootDir, nowMs);
  const webGames = collectWebGamesTelemetry(rootDir, nowMs);
  const workspaceTiming = collectWorkspaceTimingTelemetry(rootDir, nowMs);

  const projects = { autoRefactor, fractalGit, webGames, workspaceTiming };
  return {
    projects,
    projectTenDimensions: {
      autoRefactor: autoRefactor.tenDimensions,
      fractalGit: fractalGit.tenDimensions,
      webGames: webGames.tenDimensions,
      workspaceTiming: workspaceTiming.tenDimensions,
    },
    freshness: {
      autoRefactor: autoRefactor.freshness,
      fractalGit: fractalGit.freshness,
      webGames: webGames.freshness,
      workspaceTiming: workspaceTiming.freshness,
    },
    debtSummary: buildDebtSummary(projects),
  };
}

module.exports = Object.freeze({
  STALE_THRESHOLD_MINUTES,
  collectSubprojectTelemetry,
  buildDebtSummary,
});
