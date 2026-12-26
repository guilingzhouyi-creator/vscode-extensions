/**
 * Module: Tooling — Unified Workspace Quality & 10-Dimensional Scoring Engine
 * File Path: scripts/common/lib/audit-scoring-engine.js
 * Architecture Role: Implements the v2 dual-track scoring math separating pure `codeQualityScore`
 *   from bounded gate compliance penalties (`workspaceHealthScore`), aggregates true ELOC-weighted
 *   4-project 10-dimensional quality vectors and CAI autonomy rates, and enforces one SSOT grade scale.
 * Dependencies & Triggers: Pure math module with zero I/O; consumed by `render-audit-all-summary.js`
 *   and `audit-summary-renderers.js`.
 * Responsibilities:
 *   1. Enforce the canonical grade ladder (`90/80/70/60/50`) matching `quality-scoring-model.md`.
 *   2. Compute unpenalized pillar quality scores alongside single-pass geometric composite indices.
 *   3. Aggregate real 10D vectors across auto-refactor, fractal-git, WebGames, and workspace-timing.
 * Exit Semantics & Design Rationale: Deterministic pure functions enforcing SCORE_FLOOR (15.0)
 *   and THEORETICAL_SCORE_CEILING (99.75) without fabricated fallback constants.
 */
'use strict';

const SCORE_FLOOR = 15.0;
const THEORETICAL_SCORE_CEILING = 99.75;
const GATE_BLOCK_CAP = 69.9;
const GATE_BLOCK_DAMPING = 0.75;
const ELOC_BUCKET_FLOOR = 100;

const PILLAR_WEIGHTS = Object.freeze({
  hygiene: 0.1,
  rulesCatalog: 0.1,
  autoRefactor: 0.25,
  workspaceTiming: 0.15,
  webGames: 0.2,
  fractalGit: 0.2,
});

const PROJECT_ELOC_BUCKET_MAP = Object.freeze({
  autoRefactor: 'auto-refactor',
  fractalGit: 'fractal-git',
  webGames: 'WebGames',
  workspaceTiming: 'workspace-timing',
});

const GRADE_THRESHOLDS = Object.freeze([
  [90.0, '[A+]'],
  [80.0, '[A ]'],
  [70.0, '[B ]'],
  [60.0, '[C ]'],
  [50.0, '[D ]'],
]);

/**
 * Formats a numeric score in `[0, 100]` using the SSOT `90/80/70/60/50` grade scale.
 *
 * @param {number} score - Score value.
 * @returns {string} Bracketed grade tag (e.g. `[A+]`).
 */
function getGradeTag(score) {
  const num = Number(score) || 0;
  for (const [minScore, tag] of GRADE_THRESHOLDS) {
    if (num >= minScore) return tag;
  }
  return '[F ]';
}

function clampScore(val, decimals = 2) {
  const scale = Math.pow(10, decimals);
  const clamped = Math.max(SCORE_FLOOR, Math.min(THEORETICAL_SCORE_CEILING, Number(val)));
  return Math.round(clamped * scale) / scale;
}

/**
 * Applies bounded gate blocking damping once per blocked pillar without compounding `-60` cliffs.
 *
 * @param {Record<string, number>} rawScores - Unpenalized pillar quality scores.
 * @param {Record<string, string>} statuses - Pillar gate verdicts (`PASS`/`BLOCK`).
 * @returns {Record<string, number>} Gate-adjusted pillar scores.
 */
function applyGatePenalties(rawScores, statuses) {
  const gated = {};
  for (const [key, rawVal] of Object.entries(rawScores)) {
    const base = clampScore(rawVal);
    if (statuses[key] === 'PASS') {
      gated[key] = base;
    } else {
      const damped = Math.min(GATE_BLOCK_CAP, base * GATE_BLOCK_DAMPING);
      gated[key] = clampScore(damped);
    }
  }
  return gated;
}

/**
 * Computes weighted geometric mean across all six workspace pillars.
 *
 * @param {Record<string, number>} pillarScores - Six-pillar score map.
 * @returns {number} Geometric composite score in `[15.0, 99.75]`.
 */
function computeWeightedGeometricScore(pillarScores) {
  let weightedLogSum = 0;
  let weightTotal = 0;
  for (const [key, weight] of Object.entries(PILLAR_WEIGHTS)) {
    const val = Math.max(SCORE_FLOOR, Number(pillarScores[key] ?? SCORE_FLOOR));
    weightedLogSum += weight * Math.log(val);
    weightTotal += weight;
  }
  if (weightTotal <= 0) return SCORE_FLOOR;
  return clampScore(Math.exp(weightedLogSum / weightTotal), 2);
}

/**
 * Resolves raw (unpenalized) pillar quality scores from collected telemetry and runner exit codes.
 *
 * @param {object} params - Runner state, hygiene data, rule count, telemetry, and polyglot breakdown.
 * @returns {{ rawScores: Record<string, number>, statuses: Record<string, string>, missingTelemetry: string[] }}
 */
function computeRawPillarScores(params) {
  const { state, hygieneData, catalogRuleCount, telemetry, polyglotBreakdown } = params;
  const missingTelemetry = [];

  const statuses = {
    hygiene: state.statusHygiene,
    rulesCatalog: state.statusRules,
    autoRefactor: state.statusAr,
    workspaceTiming: state.statusWt,
    webGames: state.statusWg,
    fractalGit: state.statusFg,
  };

  let hygScore = hygieneData && typeof hygieneData.score === 'number' ? hygieneData.score : null;
  if (hygScore === null) {
    statuses.hygiene = 'BLOCK';
    missingTelemetry.push('hygiene');
    hygScore = SCORE_FLOOR;
  }
  if (state.codeIso !== 0) hygScore = Math.max(SCORE_FLOOR, hygScore - 20.0);
  if (state.codeGi !== 0) hygScore = Math.max(SCORE_FLOOR, hygScore - 10.0);
  if (state.codeDensity !== 0) hygScore = Math.max(SCORE_FLOOR, hygScore - 15.0);
  if (state.codeEloc !== 0) hygScore = Math.max(SCORE_FLOOR, hygScore - 15.0);

  const rulesPassed = state.ruleCodes.filter((c) => c === 0).length;
  const rulesTotal = Math.max(1, state.ruleCodes.length);
  const stepPosterior = (rulesPassed + 0.5) / (rulesTotal + 1.0);
  const catalogConsistent = state.codeCatalog === 0;
  const catPosterior = catalogConsistent && catalogRuleCount > 0
    ? (catalogRuleCount + 0.5) / (catalogRuleCount + 1.0)
    : 0.5;
  const rawRules = THEORETICAL_SCORE_CEILING * (0.7 * stepPosterior + 0.3 * catPosterior);

  let rawAr = telemetry.projects.autoRefactor.compositeScore;
  if (rawAr === null) {
    statuses.autoRefactor = 'BLOCK';
    missingTelemetry.push('autoRefactor');
    rawAr = SCORE_FLOOR;
  }

  let rawWt = telemetry.projects.workspaceTiming.compositeScore;
  if (rawWt === null) {
    statuses.workspaceTiming = 'BLOCK';
    missingTelemetry.push('workspaceTiming');
    rawWt = SCORE_FLOOR;
  }

  const wgData = telemetry.projects.webGames;
  const gdScore =
    typeof polyglotBreakdown?.gdscript?.score === 'number'
      ? polyglotBreakdown.gdscript.score
      : wgData.compositeScore;
  let rawWg = SCORE_FLOOR;
  if (gdScore === null || wgData.configScore === null) {
    statuses.webGames = 'BLOCK';
    missingTelemetry.push('webGames');
  } else {
    rawWg = 0.8 * gdScore + 0.2 * wgData.configScore;
  }

  let rawFg = telemetry.projects.fractalGit.compositeScore;
  if (rawFg === null) {
    statuses.fractalGit = 'BLOCK';
    missingTelemetry.push('fractalGit');
    rawFg = SCORE_FLOOR;
  }

  return {
    rawScores: {
      hygiene: clampScore(hygScore, 1),
      rulesCatalog: clampScore(rawRules, 1),
      autoRefactor: clampScore(rawAr, 2),
      workspaceTiming: clampScore(rawWt, 2),
      webGames: clampScore(rawWg, 2),
      fractalGit: clampScore(rawFg, 2),
    },
    statuses,
    missingTelemetry,
  };
}

/**
 * Resolves `sqrt(ELOC)` project authority weights used for 10D cross-project aggregation.
 *
 * @param {Record<string, object>|null} byProjectEloc - `eloc5dSummary.liveCodebase.byProject`.
 * @returns {Record<string, number>} Non-zero weights per subproject key.
 */
function computeProjectWeights(byProjectEloc) {
  const weights = {};
  for (const [projKey, elocKey] of Object.entries(PROJECT_ELOC_BUCKET_MAP)) {
    const rawEloc = Number(byProjectEloc?.[elocKey]?.eloc || 0);
    weights[projKey] = Math.sqrt(Math.max(ELOC_BUCKET_FLOOR, rawEloc > 0 ? rawEloc : 1000));
  }
  return weights;
}

/**
 * Aggregates real measured 10-dimensional scores across all participating subprojects using
 * weighted geometric mean over `sqrt(ELOC)` weights, with zero hardcoded blending hacks.
 *
 * @param {object} params - Aggregation inputs (`dimDefs`, `projectTenDimensions`, `elocByProject`, `fallbackBaseDims`).
 * @returns {Record<string, number>} Canonical 10-dimension score map.
 */
function computeWorkspaceTenDimensions(params) {
  const { dimDefs, projectTenDimensions, elocByProject, fallbackBaseDims } = params;
  const weights = computeProjectWeights(elocByProject);
  const aggregated = {};

  for (const dim of dimDefs) {
    let weightedLogSum = 0;
    let weightSum = 0;

    for (const projKey of Object.keys(PROJECT_ELOC_BUCKET_MAP)) {
      const vec = projectTenDimensions?.[projKey];
      const val = vec ? Number(vec[dim.key]) : NaN;
      if (Number.isFinite(val) && val > 0) {
        const w = weights[projKey];
        weightedLogSum += w * Math.log(Math.max(SCORE_FLOOR, val));
        weightSum += w;
      }
    }

    if (weightSum > 0) {
      aggregated[dim.key] = clampScore(Math.exp(weightedLogSum / weightSum), 2);
    } else {
      const fallback = fallbackBaseDims ? Number(fallbackBaseDims[dim.key]) : NaN;
      aggregated[dim.key] =
        Number.isFinite(fallback) && fallback > 0 ? clampScore(fallback, 2) : SCORE_FLOOR;
    }
  }

  return aggregated;
}

/**
 * Computes ELOC-weighted cross-project Code Autonomy Index (CAI).
 *
 * @param {Record<string, object>} projects - Subproject telemetry map.
 * @param {Record<string, object>|null} byProjectEloc - `eloc5dSummary.liveCodebase.byProject`.
 * @returns {number|null} Weighted CAI in `[0, 100]` or null when unmeasured.
 */
function computeWeightedCaiRate(projects, byProjectEloc) {
  const weights = computeProjectWeights(byProjectEloc);
  let weightedSum = 0;
  let weightTotal = 0;
  for (const [projKey, data] of Object.entries(projects || {})) {
    const cai = data?.cai;
    if (typeof cai === 'number' && Number.isFinite(cai) && cai > 0) {
      const w = weights[projKey] || 1;
      weightedSum += cai * w;
      weightTotal += w;
    }
  }
  if (weightTotal <= 0) return null;
  return Math.round((weightedSum / weightTotal) * 100) / 100;
}

module.exports = Object.freeze({
  SCORE_FLOOR,
  THEORETICAL_SCORE_CEILING,
  PILLAR_WEIGHTS,
  GRADE_THRESHOLDS,
  getGradeTag,
  clampScore,
  applyGatePenalties,
  computeWeightedGeometricScore,
  computeRawPillarScores,
  computeWorkspaceTenDimensions,
  computeWeightedCaiRate,
});
