/**
 * Module: Unified Workspace Audit Summary & Dashboard Renderer
 * File Path: scripts/common/render-audit-all-summary.js
 * Architecture Role: Orchestrates post-runner v2 aggregation across 6 pillars, live 4-project
 *   telemetry collectors, ELOC-weighted 10-dimensional scoring, polyglot balance, ADR-Q quant
 *   risk analysis, audit/trajectory persistence, and console/JSON/AAS output.
 * Dependencies & Triggers: Consumes `./lib/audit-subproject-collectors`, `./lib/audit-scoring-engine`,
 *   `./lib/audit-summary-renderers`, `./lib/workspace-eloc-rollup`, `./record-workspace-audit`,
 *   `./evaluate-polyglot-balance`, `./evaluate-workspace-quant`, and `./record-workspace-trajectory`;
 *   invoked at the end of `scripts/ps1/audit-all.ps1` and `scripts/sh/audit-all.sh`.
 * Responsibilities:
 *   1. Parse structured `--input` JSON handoff payloads (and legacy positional args);
 *   2. Collect live subproject reports and compute dual-track quality and workspace health scores;
 *   3. Persist v2 snapshots and render dashboard, JSON, or AAS agent envelopes.
 * Exit Semantics & Design Rationale: Exits 0 when all 6 pillars pass with valid telemetry, 1 otherwise.
 */
'use strict';

const fs = require('fs');
const path = require('path');
const { execFileSync, execSync } = require('child_process');
const { buildEloc5dSummary } = require('./lib/workspace-eloc-rollup');
const { readJsonSafe } = require('./lib/fs-json-utils');
const { PILLAR2_GUARDS } = require('./run-workspace-guards');
const { collectSubprojectTelemetry } = require('./lib/audit-subproject-collectors');
const {
  getGradeTag,
  applyGatePenalties,
  computeWeightedGeometricScore,
  computeRawPillarScores,
  computeWorkspaceTenDimensions,
  computeWeightedCaiRate,
} = require('./lib/audit-scoring-engine');
const {
  strWidth,
  makeBar,
  renderConsoleDashboard,
  appendGithubStepSummary,
  buildAgentEnvelope,
} = require('./lib/audit-summary-renderers');
const { recordAuditRun, resolveAuditFailures } = require('./record-workspace-audit');

const TEN_DIM_SPECS = Object.freeze([
  { num: ' 1.', name: '架构一致', key: 'architectureConsistency', desc: '分层边界解耦', labelEn: '架构一致 (Architecture Consistency)' },
  { num: ' 2.', name: '语义纯度', key: 'semanticPurity', desc: '纯函数数据流', labelEn: '语义纯度 (Semantic Purity)' },
  { num: ' 3.', name: '代码安全', key: 'codeSecurity', desc: '输入安全防御', labelEn: '代码安全 (Code Security)' },
  { num: ' 4.', name: '性能预算', key: 'performanceEfficiency', desc: '零循环堆分配', labelEn: '性能预算 (Performance Efficiency)' },
  { num: ' 5.', name: '标准化', key: 'standardization', desc: '命名契约标准', labelEn: '标准化 (Standardization)' },
  { num: ' 6.', name: '现代化', key: 'modernity', desc: '现代语法API', labelEn: '现代化 (Modernity)' },
  { num: ' 7.', name: '可维护性', key: 'maintainability', desc: '控制流复杂度', labelEn: '可维护性 (Maintainability)' },
  { num: ' 8.', name: '注释质量', key: 'commentQuality', desc: 'JSDoc契约完备', labelEn: '注释质量 (Comment Quality)' },
  { num: ' 9.', name: '重复率', key: 'duplication', desc: 'DRY原则去重', labelEn: '重复率 (Duplication)' },
  { num: '10.', name: '技术债风险', key: 'techDebtRisk', desc: '零高危债务防线', labelEn: '技术债风险 (Tech Debt Risk)' },
]);

function normalizeDimNum(rawNum, idx) {
  const base = String(rawNum != null ? rawNum : `${idx + 1}.`).trim();
  const withDot = base.endsWith('.') ? base : `${base}.`;
  return withDot.length < 3 ? ` ${withDot}` : withDot;
}

function loadDimDefinitions() {
  let contract = null;
  try {
    contract = require('./ten-dimensions-contract.json');
  } catch {
    contract = null;
  }
  if (!contract || !Array.isArray(contract.dimensions) || contract.dimensions.length !== 10) {
    return TEN_DIM_SPECS;
  }
  return Object.freeze(
    contract.dimensions.map((d, idx) => {
      const zhName = d.name || d.zhName || TEN_DIM_SPECS[idx].name;
      const enName = d.enName || '';
      return {
        num: normalizeDimNum(d.num, idx),
        name: zhName,
        key: d.key || TEN_DIM_SPECS[idx].key,
        desc: d.desc || d.shortDesc || TEN_DIM_SPECS[idx].desc,
        labelEn: d.labelEn || (enName ? `${zhName} (${enName})` : TEN_DIM_SPECS[idx].labelEn),
      };
    }),
  );
}

const DIM_DEFINITIONS = loadDimDefinitions();
const RULE_CODE_INDICES = Object.freeze([
  12, 19, 26, 13, 20, 40, 21, 27, 22, 23, 28, 41, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
]);

function argInt(argv, idx) {
  return Number(argv[idx]) || 0;
}

const STATUS_FIELD_MAP = Object.freeze([
  ['statusHygiene', 'hygiene'],
  ['statusRules', 'rules'],
  ['statusAr', 'ar'],
  ['statusWt', 'wt'],
  ['statusWg', 'wg'],
  ['statusFg', 'fg'],
]);

const CODE_FIELD_MAP = Object.freeze([
  ['codeHygiene', 'hygiene'],
  ['codeIso', 'iso'],
  ['codeGi', 'gi'],
  ['codeDensity', 'density'],
  ['codeEloc', 'eloc'],
]);

function resolveRuleCodesFromPayload(payload) {
  if (Array.isArray(payload.ruleCodes) && payload.ruleCodes.length > 0) {
    return payload.ruleCodes.map((c) => Number(c) || 0);
  }
  if (payload.guardResults && typeof payload.guardResults === 'object') {
    return PILLAR2_GUARDS.map((guard) => {
      const entry = payload.guardResults[guard.id];
      const raw = entry && typeof entry === 'object' ? entry.exitCode : entry;
      return Number(raw) || 0;
    });
  }
  const codes = payload.codes || {};
  return ['catalog', 'skills']
    .filter((key) => codes[key] !== undefined && codes[key] !== null)
    .map((key) => Number(codes[key]) || 0);
}

function resolveStatusesFromPayload(payload) {
  const src = payload.statuses || {};
  const out = {};
  for (const [legacyKey, key] of STATUS_FIELD_MAP) {
    out[legacyKey] = src[key] || payload[legacyKey] || 'PASS';
  }
  return out;
}

function resolveCodesFromPayload(payload, ruleCodes) {
  const src = payload.codes || {};
  const out = {};
  for (const [legacyKey, key] of CODE_FIELD_MAP) {
    const raw = src[key] !== undefined ? src[key] : payload[legacyKey];
    out[legacyKey] = Number(raw) || 0;
  }
  const catalogRaw =
    src.catalog !== undefined ? src.catalog : payload.codeCatalog !== undefined ? payload.codeCatalog : ruleCodes[0];
  out.codeCatalog = Number(catalogRaw) || 0;
  return out;
}

function parseInputJsonPayload(payload) {
  const ruleCodes = resolveRuleCodesFromPayload(payload);
  return {
    startTime: Number(payload.startTime) || Date.now(),
    failed: Boolean(payload.failed),
    jsonMode: Boolean(payload.jsonMode),
    fastMode: Boolean(payload.fastMode),
    agentMode: Boolean(payload.agentMode),
    commitLedger: Boolean(payload.commitLedger),
    runner: payload.runner === 'ps1' ? 'ps1' : 'sh',
    rootDir: payload.rootDir || process.cwd(),
    hygieneReportFile: payload.hygieneReportFile || '',
    ...resolveStatusesFromPayload(payload),
    ...resolveCodesFromPayload(payload, ruleCodes),
    ruleCodes,
  };
}

function parseCliInputs(argv) {
  return {
    startTime: Number(argv[1]) || Date.now(),
    failed: argv[2] === '1',
    jsonMode: argv[3] === '1',
    statusHygiene: argv[4] || 'PASS',
    statusRules: argv[5] || 'PASS',
    statusAr: argv[6] || 'PASS',
    statusWt: argv[7] || 'PASS',
    statusWg: argv[8] || 'PASS',
    rootDir: argv[9] || process.cwd(),
    codeHygiene: argInt(argv, 10),
    codeIso: argInt(argv, 11),
    codeCatalog: argInt(argv, 12),
    fastMode: argv[14] === '1',
    agentMode: argv[15] === '1',
    hygieneReportFile: argv[16] || '',
    codeGi: argInt(argv, 17),
    statusFg: argv[18] || 'PASS',
    codeDensity: argInt(argv, 24),
    codeEloc: argInt(argv, 25),
    commitLedger: argv[42] === '1',
    runner: argv[43] === 'ps1' ? 'ps1' : 'sh',
    ruleCodes: RULE_CODE_INDICES.map((idx) => argInt(argv, idx)),
  };
}

function loadRunnerState(cliArgs) {
  const inputIdx = cliArgs.indexOf('--input');
  if (inputIdx === -1) return parseCliInputs([process.argv[0], ...cliArgs]);
  const inputPath = cliArgs[inputIdx + 1];
  if (!inputPath || inputPath.startsWith('--')) throw new Error('--input requires a JSON file path');
  const parsed = JSON.parse(fs.readFileSync(path.resolve(inputPath), 'utf8'));
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(`Invalid JSON object in --input file: ${inputPath}`);
  }
  return parseInputJsonPayload(parsed);
}

function computeDynamicDimensions(baseDims, scores) {
  const projectTenDimensions = scores?.projectTenDimensions || {
    autoRefactor: baseDims || null,
  };
  return computeWorkspaceTenDimensions({
    dimDefs: DIM_DEFINITIONS,
    projectTenDimensions,
    elocByProject: scores?.elocByProject || null,
    fallbackBaseDims: baseDims || null,
  });
}

function samplePolyglotMetrics(rootDir, fastMode) {
  const polyScript = path.join(rootDir, 'scripts', 'common', 'evaluate-polyglot-balance.js');
  if (!fs.existsSync(polyScript)) return { polyglotIndex: null, polyglotBreakdown: null };
  try {
    const pArgs = [polyScript, '--json'];
    if (fastMode) pArgs.push('--fast');
    const pJson = JSON.parse(execFileSync(process.execPath, pArgs, { cwd: rootDir, encoding: 'utf8' }));
    if (pJson && pJson.polyglotIndex != null) {
      return { polyglotIndex: Number(pJson.polyglotIndex), polyglotBreakdown: pJson.breakdown || null };
    }
  } catch (err) {
    if (err && err.code !== 'ENOENT') {
      process.stderr.write(`[audit-all-summary] polyglot sample fallback: ${err.message || String(err)}\n`);
    }
  }
  return { polyglotIndex: null, polyglotBreakdown: null };
}

function resolveGitRevision(rootDir) {
  try {
    return execSync('git rev-parse --short HEAD', { cwd: rootDir, encoding: 'utf8' }).trim().slice(0, 8);
  } catch {
    return '00000000';
  }
}

function enrichAndPersistAuditSummary(rootDir, summary, commitLedger) {
  const failed = summary.status === 'BLOCK';
  const quantScript = path.join(rootDir, 'scripts', 'common', 'evaluate-workspace-quant.js');
  if (fs.existsSync(quantScript)) {
    try {
      const quantArgs = [quantScript, '--json'];
      if (failed) quantArgs.push('--blocked');
      const quantOut = execFileSync(process.execPath, quantArgs, { cwd: rootDir, encoding: 'utf8' });
      if (quantOut && quantOut.trim()) summary.quant = JSON.parse(quantOut);
    } catch {
      summary.quant = null;
    }
  }
  try {
    recordAuditRun(summary);
  } catch (err) {
    if (err && err.code !== 'MODULE_NOT_FOUND') {
      process.stderr.write(`[audit-all-summary] audit persistence skipped: ${err.message || String(err)}\n`);
    }
  }
  const trajScript = path.join(rootDir, 'scripts', 'common', 'record-workspace-trajectory.js');
  if (fs.existsSync(trajScript)) {
    try {
      const trajArgs = [trajScript];
      if (failed) trajArgs.push('--failed');
      if (commitLedger) trajArgs.push('--commit-ledger');
      execFileSync(process.execPath, trajArgs, { cwd: rootDir, stdio: 'ignore' });
    } catch (err) {
      if (err && err.code !== 'ENOENT') {
        process.stderr.write(`[audit-all-summary] trajectory skipped: ${err.message || String(err)}\n`);
      }
    }
  }
}

function emitAuditOutput(state, summary, elapsedSec) {
  const exitCode = state.failed ? 1 : 0;
  if (state.jsonMode) {
    console.log(JSON.stringify(summary, null, 2));
    process.exit(exitCode);
  }
  if (state.agentMode) {
    console.log(JSON.stringify(buildAgentEnvelope(summary, state.runner), null, 2));
    process.exit(exitCode);
  }
  renderConsoleDashboard(summary, elapsedSec, DIM_DEFINITIONS);
  appendGithubStepSummary(process.env.GITHUB_STEP_SUMMARY, summary, elapsedSec, DIM_DEFINITIONS);
  process.exit(exitCode);
}

function main() {
  let state;
  try {
    state = loadRunnerState(process.argv.slice(2));
  } catch (err) {
    console.error(`✖ BLOCK render-audit-all-summary: ${err?.message || String(err)}`);
    process.exit(1);
  }

  const elapsedSec = ((Date.now() - state.startTime) / 1000).toFixed(2);
  const telemetry = collectSubprojectTelemetry(state.rootDir);
  const hygieneData = readJsonSafe(state.hygieneReportFile);
  const catalogObj = readJsonSafe(path.join(state.rootDir, 'scripts', 'common', 'rule-catalog.json'));
  const catalogRuleCount = Number(catalogObj?.totalRules || 0);
  const eloc5dSummary = buildEloc5dSummary(state.rootDir);
  const { polyglotIndex, polyglotBreakdown } = samplePolyglotMetrics(state.rootDir, state.fastMode);

  const { rawScores, statuses, missingTelemetry } = computeRawPillarScores({
    state,
    hygieneData,
    catalogRuleCount,
    telemetry,
    polyglotBreakdown,
  });
  if (missingTelemetry.length > 0) state.failed = true;

  const projectScores = applyGatePenalties(rawScores, statuses);
  const codeQualityScore = computeWeightedGeometricScore(rawScores);
  const workspaceHealthScore = computeWeightedGeometricScore(projectScores);
  const wsGrade = getGradeTag(workspaceHealthScore).replace('[', '').replace(']', '').trim();
  const passedPillars = Object.values(statuses).filter((s) => s === 'PASS').length;

  const elocByProject = eloc5dSummary?.liveCodebase?.byProject || null;
  const tenDimensions = computeWorkspaceTenDimensions({
    dimDefs: DIM_DEFINITIONS,
    projectTenDimensions: telemetry.projectTenDimensions,
    elocByProject,
    fallbackBaseDims: telemetry.projects.autoRefactor.tenDimensions,
  });
  const autonomyRate = computeWeightedCaiRate(telemetry.projects, elocByProject);
  const overallStatus = state.failed ? 'BLOCK' : 'PASS';
  const failures = resolveAuditFailures({}, overallStatus);

  const summary = {
    protocolVersion: '2.0.0',
    timestamp: new Date().toISOString(),
    gitRevision: resolveGitRevision(state.rootDir),
    fastMode: state.fastMode,
    status: overallStatus,
    exitCode: state.failed ? 1 : 0,
    elapsedSeconds: Number(elapsedSec),
    workspaceHealthScore,
    codeQualityScore,
    compositeScore: workspaceHealthScore,
    grade: wsGrade,
    gateSummary: {
      passedPillars,
      totalPillars: 6,
      status: overallStatus,
    },
    autonomyRate,
    polyglotIndex: polyglotIndex != null ? Number(polyglotIndex) : null,
    polyglotBreakdown,
    totalDebt: telemetry.debtSummary.total,
    debtSummary: telemetry.debtSummary,
    catalogRuleCount: catalogRuleCount || null,
    catalogCountConsistent: state.codeCatalog === 0,
    projects: statuses,
    rawProjectScores: rawScores,
    projectScores,
    freshness: telemetry.freshness,
    arCompositeScore: telemetry.projects.autoRefactor.compositeScore,
    rawTenDimensions: telemetry.projects.autoRefactor.tenDimensions || null,
    projectTenDimensions: telemetry.projectTenDimensions,
    tenDimensions,
    qualityVector: tenDimensions,
    eloc5dSummary,
    quant: null,
    failures,
  };

  enrichAndPersistAuditSummary(state.rootDir, summary, state.commitLedger);
  emitAuditOutput(state, summary, elapsedSec);
}

function applyAasBaseline(aas, acc) {
  if (!aas || aas.schema !== 'aas-v1' || !aas.health) return;
  const h = aas.health;
  if (h.score != null) acc.compositeScore = h.score;
  if (h.grade != null) acc.grade = h.grade;
  if (h.counts && h.counts.total != null) acc.totalDebt = h.counts.total;
  if (h.cai != null) acc.autonomyRate = h.cai;
  if (aas.dimensions) acc.tenDimensions = aas.dimensions;
}

function firstDefined(...values) {
  return values.find((v) => v !== undefined && v !== null);
}

/**
 * Applies legacy self-audit-baseline.json fallback fields into the accumulator.
 *
 * @param {object|null} base - Parsed self-audit-baseline.json object.
 * @param {object} acc - Mutable baseline accumulator.
 * @returns {void}
 */
function applyJsonBaseline(base, acc) {
  if (!base) return;
  const m = base.metrics || {};
  acc.compositeScore = firstDefined(acc.compositeScore, m.compositeScore, base.compositeScore) ?? null;
  acc.grade = acc.grade ?? (m.grade || null);
  acc.totalDebt = firstDefined(acc.totalDebt, m.totalIssues, m.unsuppressedIssues) ?? null;
  acc.autonomyRate = firstDefined(acc.autonomyRate, base.autonomyRate, m.autonomyRate, base.cai) ?? null;
  if (!acc.tenDimensions && base.tenDimensions) acc.tenDimensions = base.tenDimensions;
}

/**
 * Applies lightweight audit-receipt.json fallback fields into the accumulator.
 *
 * @param {object|null} rc - Parsed audit-receipt.json object.
 * @param {object} acc - Mutable baseline accumulator.
 * @returns {void}
 */
function applyReceiptBaseline(rc, acc) {
  if (!rc || rc.schemaVersion !== '1.0') return;
  acc.compositeScore = rc.healthScore ?? null;
  acc.grade = rc.grade ?? null;
  acc.totalDebt = rc.issuesTotal ?? null;
  acc.autonomyRate = rc.confidence != null ? Number(rc.confidence) * 100 : null;
  if (rc.dimensions) acc.tenDimensions = rc.dimensions;
}

/**
 * Loads auto-refactor baseline telemetry and fuses cross-project CAI autonomy rate.
 *
 * @param {string} rootDir - Workspace repository root.
 * @returns {object} Baseline composite score, grade, debt count, autonomyRate, and 10D vector.
 */
function loadAutoRefactorBaseline(rootDir) {
  const reportsDir = path.join(rootDir, 'auto-refactor', 'reports');
  const acc = {
    compositeScore: null,
    grade: null,
    totalDebt: null,
    autonomyRate: null,
    tenDimensions: null,
  };

  applyAasBaseline(readJsonSafe(path.join(reportsDir, 'self-audit-baseline.aas.json')), acc);
  applyJsonBaseline(readJsonSafe(path.join(reportsDir, 'self-audit-baseline.json')), acc);
  if (acc.compositeScore === null) {
    applyReceiptBaseline(readJsonSafe(path.join(reportsDir, 'audit-receipt.json')), acc);
  }

  const fgData = readJsonSafe(path.join(rootDir, 'fractal-git', 'reports', 'audit-latest.json'));
  const fgCai = fgData?.summary?.caiIndex != null ? Number(fgData.summary.caiIndex) : null;
  if (acc.autonomyRate != null && fgCai != null) {
    acc.autonomyRate = Number((Number(acc.autonomyRate) * 0.67 + fgCai * 0.33).toFixed(2));
  }

  return acc;
}

/**
 * Evaluates Pillar 1 (Physical Hygiene) score without fabricated fallbacks.
 *
 * @param {object} state - Mutable runner state.
 * @returns {number} Clamped hygiene pillar score.
 */
function evaluateHygieneScore(state) {
  const hygData = readJsonSafe(state.hygieneReportFile);
  let baseHygiene = hygData && typeof hygData.score === 'number' ? hygData.score : null;
  if (baseHygiene === null) {
    state.statusHygiene = 'BLOCK';
    state.failed = true;
    baseHygiene = SCORE_FLOOR;
  }
  if (state.codeIso !== 0) baseHygiene = Math.max(SCORE_FLOOR, baseHygiene - 20.0);
  if (state.codeGi !== 0) baseHygiene = Math.max(SCORE_FLOOR, baseHygiene - 10.0);
  if (state.codeDensity !== 0) baseHygiene = Math.max(SCORE_FLOOR, baseHygiene - 15.0);
  if (state.codeEloc !== 0) baseHygiene = Math.max(SCORE_FLOOR, baseHygiene - 15.0);
  return Math.max(SCORE_FLOOR, Math.min(THEORETICAL_SCORE_CEILING, Number(baseHygiene.toFixed(1))));
}

/**
 * Samples polyglot balance index and language-stack score breakdown.
 *
 * @param {string} rootDir - Workspace repository root.
 * @param {boolean} fastMode - Whether fast mode is active.
 * @returns {{ polyglotIndex: number|null, polyglotBreakdown: object|null }} Polyglot telemetry.
 */

function evaluateWorkspaceTimingScore(state) {
  let baseWt = null;
  const candidates = [
    path.join(state.rootDir, 'workspace-timing', 'reports', 'auto-refactor-latest.json'),
    path.join(state.rootDir, 'workspace-timing', 'reports', '.refactor-cache', 'report.json'),
  ];
  for (const cand of candidates) {
    const data = readJsonSafe(cand);
    if (data?.qualityScore && typeof data.qualityScore.compositeScore === 'number') {
      baseWt = Number(data.qualityScore.compositeScore.toFixed(2));
      break;
    }
  }

  if (baseWt === null) {
    const wtReport = readJsonSafe(path.join(state.rootDir, 'workspace-timing', 'reports', 'review', 'report-latest.json'));
    const totalChecks = Number(wtReport?.summary?.checks || 0);
    if (totalChecks > 0) {
      const passChecks = Number(wtReport.summary.byStatus?.PASS || 0);
      const warnCount = Number(wtReport.summary.bySeverity?.warning || 0);
      const errCount = Number(wtReport.summary.bySeverity?.error || 0);
      const rawWt = 99.0 * (passChecks / totalChecks) - warnCount * 0.5 - errCount * 5.0;
      baseWt = Math.max(SCORE_FLOOR, Number(rawWt.toFixed(1)));
    }
  }

  if (baseWt === null) {
    state.statusWt = 'BLOCK';
    state.failed = true;
    baseWt = SCORE_FLOOR;
  }
  return state.statusWt === 'PASS' ? baseWt : Math.max(SCORE_FLOOR, Number((baseWt - 60.0).toFixed(1)));
}

/**
 * Evaluates Pillar 5 (WebGames) score from live GDScript + config audit telemetry.
 *
 * @param {object} state - Mutable runner state.
 * @param {object|null} polyglotBreakdown - Polyglot language breakdown.
 * @returns {number} Clamped WebGames pillar score.
 */
function evaluateWebGamesScore(state, polyglotBreakdown) {
  let gdScore =
    typeof polyglotBreakdown?.gdscript?.score === 'number' ? polyglotBreakdown.gdscript.score : null;
  if (gdScore === null) {
    const wgRef = readJsonSafe(path.join(state.rootDir, 'WebGames', 'reports', 'auto-refactor-latest.json'));
    if (typeof wgRef?.qualityScore?.compositeScore === 'number') {
      gdScore = Number(wgRef.qualityScore.compositeScore);
    }
  }

  let configScore = null;
  const wgData = readJsonSafe(path.join(state.rootDir, 'WebGames', 'reports', 'audit-latest.json'));
  const summary = wgData?.summary;
  if (summary) {
    if (Number(summary.checks) > 0) {
      const passChecksWg = Number(summary.byStatus?.PASS || 0);
      const totalChecksWg = Number(summary.checks);
      const jeffreysMeanWg = (passChecksWg + 0.5) / (totalChecksWg + 1.0);
      const warnWg = Number(summary.bySeverity?.warning || 0);
      const errWg = Number(summary.bySeverity?.error || 0);
      const rawWg = THEORETICAL_SCORE_CEILING * jeffreysMeanWg - warnWg * 0.035 - errWg * 5.0;
      configScore = Math.max(SCORE_FLOOR, Math.min(THEORETICAL_SCORE_CEILING, Number(rawWg.toFixed(1))));
    } else if (typeof summary.compositeScore === 'number' && summary.compositeScore > 0) {
      configScore = Math.max(SCORE_FLOOR, Math.min(THEORETICAL_SCORE_CEILING, Number(summary.compositeScore.toFixed(1))));
    }
  }

  let baseWg = SCORE_FLOOR;
  if (gdScore === null || configScore === null) {
    state.statusWg = 'BLOCK';
    state.failed = true;
  } else {
    baseWg = Math.min(THEORETICAL_SCORE_CEILING, Number((0.8 * gdScore + 0.2 * configScore).toFixed(1)));
  }
  return state.statusWg === 'PASS' ? baseWg : Math.max(SCORE_FLOOR, Number((baseWg - 60.0).toFixed(1)));
}

/**
 * Evaluates Pillar 6 (fractal-git) score from live audit-latest.json telemetry.
 *
 * @param {object} state - Mutable runner state.
 * @returns {number} Clamped fractal-git pillar score.
 */
function evaluateFractalGitScore(state) {
  let baseFg = null;
  const fgData = readJsonSafe(path.join(state.rootDir, 'fractal-git', 'reports', 'audit-latest.json'));
  const summary = fgData?.summary;
  if (summary) {
    if (typeof summary.compositeScore === 'number' && summary.compositeScore > 0) {
      baseFg = Number(summary.compositeScore.toFixed(2));
    } else if (typeof fgData.qualityEnvelope?.composite_score === 'number') {
      baseFg = Number(fgData.qualityEnvelope.composite_score.toFixed(2));
    } else if (Number(summary.checks) > 0) {
      const ratioFg = Number(summary.byStatus?.PASS || 0) / Number(summary.checks);
      const warnFg = Number(summary.bySeverity?.warning || 0);
      const errFg = Number(summary.bySeverity?.error || 0);
      const credibleFg = summary.bayesianConfidence?.credibleScore;
      const baseline = typeof credibleFg === 'number' ? credibleFg : 100.0 * ratioFg;
      baseFg = Math.max(SCORE_FLOOR, Number((baseline - warnFg * 0.035 - errFg * 5.0).toFixed(1)));
    }
  }

  if (baseFg === null) {
    state.statusFg = 'BLOCK';
    state.failed = true;
    baseFg = SCORE_FLOOR;
  }
  return state.statusFg === 'PASS' ? baseFg : Math.max(SCORE_FLOOR, Number((baseFg - 60.0).toFixed(1)));
}

/**
 * Computes a single blended 10-dimensional fallback score for a dimension key.
 *
 * @param {string} dimKey - Canonical dimension identifier.
 * @param {object} scores - Pillar and polyglot scores.
 * @returns {number} Blended dimension score.
 */
function computeBlendedDimScore(dimKey, scores) {
  const { scoreHygiene, scoreRules, scoreAr, scoreWt, scoreWg, scoreFg, polyglotIndex } = scores;
  const weights = {
    codeSecurity: scoreAr * 0.65 + scoreFg * 0.35,
    architectureConsistency: scoreAr * 0.35 + scoreRules * 0.25 + scoreWg * 0.2 + scoreFg * 0.2,
    performanceEfficiency: scoreAr * 0.4 + scoreWg * 0.35 + scoreFg * 0.25,
    maintainability: scoreAr * 0.45 + scoreWt * 0.3 + scoreHygiene * 0.25,
    standardization: scoreHygiene * 0.45 + scoreRules * 0.3 + scoreAr * 0.25,
    modernity: scoreAr * 0.5 + (polyglotIndex != null ? polyglotIndex : scoreAr) * 0.5,
    semanticPurity: scoreAr * 0.6 + scoreWt * 0.4,
    duplication: scoreAr * 0.65 + scoreHygiene * 0.35,
    commentQuality: scoreAr * 0.6 + scoreWt * 0.4,
    techDebtRisk: scoreAr * 0.4 + scoreWg * 0.3 + scoreFg * 0.3,
  };
  const raw = weights[dimKey] !== undefined ? weights[dimKey] : scoreAr;
  return Math.round(raw * 10) / 10;
}

/**
 * Projects the 10-dimensional quality vector across all workspace pillars.
 *
 * @param {object|null} baseDims - Raw tenDimensions from auto-refactor baseline.
 * @param {object} scores - Pillar scores and failure state.
 * @returns {object} Normalized 10-dimension score map.
 */

if (require.main === module) {
  main();
}

module.exports = {
  DIM_DEFINITIONS,
  loadDimDefinitions,
  parseInputJsonPayload,
  loadRunnerState,
  computeDynamicDimensions,
  getGradeTag,
  strWidth,
  makeBar,
};
