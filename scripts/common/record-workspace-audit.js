/**
 * Module: Tooling — Workspace Audit Persistence & Score History Ledger
 * File Path: scripts/common/record-workspace-audit.js
 * Architecture Role: Centralized persistent recorder for workspace-wide v2 audit snapshots,
 *   Agent-Native AAS v1 envelopes, Markdown dashboards, and historical score trajectories.
 * Dependencies & Triggers: Consumes Node.js built-ins, `./evaluate-workspace-quant`,
 *   `./gate-failure-contract`, `./lib/audit-scoring-engine`, `./lib/audit-markdown-renderer`, and
 *   `./lib/workspace-eloc-rollup`; invoked by `render-audit-all-summary.js` or standalone CLI.
 * Responsibilities:
 *   1. Normalize audit summary payloads preserving dual-track quality and gate metrics;
 *   2. Atomically persist `.audit-logs/audit-latest.{json,aas.json,md}` and bounded history JSONL;
 *   3. Expose CLI inspection helpers (`--latest`, `--history`, `--json`, `--aas`, `--record-*`).
 * Exit Semantics & Design Rationale: Exits 0 on clean read/write and 1 on unrecoverable failure.
 */
'use strict';

const fs = require('fs');
const path = require('path');
const { execSync } = require('child_process');
const { evaluateWorkspaceQuant } = require('./evaluate-workspace-quant');
const { ensureLf } = require('./gate-failure-contract');
const { buildEloc5dSummary } = require('./lib/workspace-eloc-rollup');
const { getGradeFromScore, renderMarkdownDashboard } = require('./lib/audit-markdown-renderer');

const REPO_ROOT = path.resolve(__dirname, '..', '..');
const AUDIT_LOG_DIR = path.join(REPO_ROOT, '.audit-logs');
const LATEST_JSON_PATH = path.join(AUDIT_LOG_DIR, 'audit-latest.json');
const LATEST_AAS_PATH = path.join(AUDIT_LOG_DIR, 'audit-latest.aas.json');
const LATEST_MD_PATH = path.join(AUDIT_LOG_DIR, 'audit-latest.md');
const HISTORY_JSONL_PATH = path.join(AUDIT_LOG_DIR, 'audit-history.jsonl');

const DEFAULT_MAX_HISTORY_ENTRIES = 200;
const PROTOCOL_VERSION = '2.0.0';
const COMMIT_REV_LEN = 8;
const RECENT_HISTORY_LIMIT = 15;
const STATUS_PASS = 'PASS';
const STATUS_BLOCK = 'BLOCK';

function getGitRevision(root) {
  try {
    const out = execSync('git rev-parse --short HEAD', {
      cwd: root,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
    if (out.length > 0) return out.slice(0, COMMIT_REV_LEN);
  } catch (err) {
    void err;
  }
  return '00000000';
}

function appendHistoryLedger(historyPath, entry, maxEntries = DEFAULT_MAX_HISTORY_ENTRIES) {
  const line = JSON.stringify(entry);
  try {
    fs.appendFileSync(historyPath, line + '\n', 'utf8');
    const allLines = fs
      .readFileSync(historyPath, 'utf8')
      .split('\n')
      .map((l) => l.trim())
      .filter((l) => l.length > 0);
    if (allLines.length > maxEntries) {
      fs.writeFileSync(historyPath, allLines.slice(-maxEntries).join('\n') + '\n', 'utf8');
    }
  } catch (err) {
    console.error(`⚠️ [Record-Audit] Append history ledger error: ${err.message}`);
  }
}

function resolveAuditFailures(inputPayload, status) {
  if (Array.isArray(inputPayload.failures)) return inputPayload.failures;
  if (inputPayload.failures && typeof inputPayload.failures === 'object' && Object.keys(inputPayload.failures).length > 0) {
    return [inputPayload.failures];
  }
  if (status !== STATUS_BLOCK) return [];
  const failureLatestPath = path.join(AUDIT_LOG_DIR, 'audit-failure-latest.json');
  if (!fs.existsSync(failureLatestPath)) return [];
  try {
    const failureDoc = JSON.parse(fs.readFileSync(failureLatestPath, 'utf8'));
    return Array.isArray(failureDoc.failures) ? failureDoc.failures : [];
  } catch {
    return [];
  }
}

function formatOptionalNumber(val, decimals = null) {
  if (val == null) return null;
  const num = Number(val);
  return decimals != null ? Number(num.toFixed(decimals)) : num;
}

function orFallback(primary, secondary) {
  return primary || secondary;
}

function toOptionalBool(val) {
  return val != null ? Boolean(val) : null;
}

function buildPayloadHeader(inputPayload, healthScore, codeQualScore, status) {
  return {
    protocolVersion: PROTOCOL_VERSION,
    recordedAt: orFallback(inputPayload.timestamp, new Date().toISOString()),
    gitRevision: orFallback(inputPayload.gitRevision, getGitRevision(REPO_ROOT)),
    fastMode: Boolean(inputPayload.fastMode),
    status,
    exitCode: Number(orFallback(inputPayload.exitCode, 0)),
    elapsedSeconds: Number(orFallback(inputPayload.elapsedSeconds, 0)),
    workspaceHealthScore: Number(healthScore.toFixed(2)),
    codeQualityScore: Number(codeQualScore.toFixed(2)),
    grade: orFallback(inputPayload.grade, getGradeFromScore(healthScore)),
    gateSummary: orFallback(inputPayload.gateSummary, null),
  };
}

function buildPayloadMetrics(inputPayload) {
  return {
    autonomyRate: formatOptionalNumber(inputPayload.autonomyRate, 2),
    polyglotIndex: formatOptionalNumber(inputPayload.polyglotIndex, 2),
    polyglotBreakdown: orFallback(inputPayload.polyglotBreakdown, null),
    totalDebt: formatOptionalNumber(inputPayload.totalDebt),
    debtSummary: orFallback(inputPayload.debtSummary, null),
    catalogRuleCount: formatOptionalNumber(inputPayload.catalogRuleCount),
    catalogCountConsistent: toOptionalBool(inputPayload.catalogCountConsistent),
  };
}

function buildPayloadProjects(inputPayload) {
  const projectScores = orFallback(inputPayload.projectScores, {});
  const tenDims = orFallback(inputPayload.tenDimensions, inputPayload.qualityVector);
  return {
    projects: orFallback(inputPayload.projects, {}),
    rawProjectScores: orFallback(inputPayload.rawProjectScores, projectScores),
    projectScores,
    freshness: orFallback(inputPayload.freshness, null),
    projectTenDimensions: orFallback(inputPayload.projectTenDimensions, null),
    rawTenDimensions: orFallback(inputPayload.rawTenDimensions, null),
    tenDimensions: orFallback(tenDims, null),
    eloc5dSummary: inputPayload.eloc5dSummary || buildEloc5dSummary(REPO_ROOT),
  };
}

function buildNormalizedPayload(inputPayload) {
  const healthRaw = inputPayload.workspaceHealthScore != null
    ? inputPayload.workspaceHealthScore
    : inputPayload.compositeScore;
  const healthScore = Number(healthRaw || 0);
  const codeQualScore =
    inputPayload.codeQualityScore != null ? Number(inputPayload.codeQualityScore) : healthScore;
  const derivedStatus = inputPayload.exitCode === 0 ? STATUS_PASS : STATUS_BLOCK;
  const status = orFallback(inputPayload.status, derivedStatus);
  const quant = inputPayload.quant || evaluateWorkspaceQuant(REPO_ROOT, { isBlocked: status === STATUS_BLOCK });
  const failures = resolveAuditFailures(inputPayload, status);

  return {
    ...buildPayloadHeader(inputPayload, healthScore, codeQualScore, status),
    ...buildPayloadMetrics(inputPayload),
    ...buildPayloadProjects(inputPayload),
    quant,
    failures,
  };
}

function buildAasSnapshot(normalized) {
  const q = normalized.quant;
  return {
    schema: 'aas-v1',
    protocolVersion: PROTOCOL_VERSION,
    tool: 'workspace-audit',
    version: PROTOCOL_VERSION,
    timestamp: normalized.recordedAt,
    root: REPO_ROOT,
    verdict: normalized.status,
    health: {
      score: normalized.workspaceHealthScore,
      codeQualityScore: normalized.codeQualityScore,
      grade: normalized.grade,
      cai: normalized.autonomyRate,
      ...(q ? {
        quant: {
          icr: q.icr, qsr: q.qsr, sortino: q.sortino, debtGini: q.debtGini,
          defectEntropy: q.defectEntropy, var95: q.var95, mdd: q.mdd,
          halfLifeCommits: q.halfLifeCommits, status: q.status,
        },
      } : {}),
      counts: {
        total: normalized.totalDebt ?? 0,
        subsystems: Object.keys(normalized.projects || {}).length,
      },
    },
    ...(normalized.gateSummary ? { gateSummary: normalized.gateSummary } : {}),
    subsystems: normalized.projects,
    rawProjectScores: normalized.rawProjectScores,
    projectScores: normalized.projectScores,
    ...(normalized.freshness ? { freshness: normalized.freshness } : {}),
    ...(normalized.debtSummary ? { debtSummary: normalized.debtSummary } : {}),
    dimensions: normalized.tenDimensions,
    ...(normalized.projectTenDimensions ? { projectDimensions: normalized.projectTenDimensions } : {}),
    ...(normalized.rawTenDimensions ? { rawDimensions: normalized.rawTenDimensions } : {}),
    ...(normalized.eloc5dSummary ? { eloc5d: normalized.eloc5dSummary } : {}),
    failures: normalized.failures,
    defaultVerify: 'pwsh -File scripts/ps1/audit-all.ps1 -Fast',
  };
}

function buildHistoryEntry(normalized) {
  return {
    t: normalized.recordedAt,
    rev: normalized.gitRevision,
    fast: normalized.fastMode,
    status: normalized.status,
    score: normalized.workspaceHealthScore,
    qualityScore: normalized.codeQualityScore,
    grade: normalized.grade,
    autonomy: normalized.autonomyRate,
    polyglot: normalized.polyglotIndex,
    debt: normalized.totalDebt,
    projects: normalized.projectScores,
    dimensions: normalized.tenDimensions,
    elapsed: normalized.elapsedSeconds,
    failedSteps: normalized.failures ? normalized.failures.map((f) => f.pillarId || f.stepId).filter(Boolean) : [],
  };
}

/**
 * Records a full workspace audit snapshot, AAS envelope, Markdown dashboard, and history entry.
 *
 * @param {object} inputPayload - Raw payload emitted by `render-audit-all-summary.js`.
 * @returns {object} Normalized persisted payload.
 */
function recordAuditRun(inputPayload) {
  if (!fs.existsSync(AUDIT_LOG_DIR)) fs.mkdirSync(AUDIT_LOG_DIR, { recursive: true });
  const normalized = buildNormalizedPayload(inputPayload);
  fs.writeFileSync(LATEST_JSON_PATH, ensureLf(JSON.stringify(normalized, null, 2)), 'utf8');
  fs.writeFileSync(LATEST_AAS_PATH, ensureLf(JSON.stringify(buildAasSnapshot(normalized), null, 2)), 'utf8');
  fs.writeFileSync(LATEST_MD_PATH, ensureLf(renderMarkdownDashboard(normalized)), 'utf8');
  appendHistoryLedger(HISTORY_JSONL_PATH, buildHistoryEntry(normalized), DEFAULT_MAX_HISTORY_ENTRIES);
  return normalized;
}

function displayHistoryLedger() {
  if (!fs.existsSync(HISTORY_JSONL_PATH)) {
    console.log('ℹ️ 未检测到全工作区审查历史轨迹 (.audit-logs/audit-history.jsonl)。');
    process.exit(0);
  }
  const lines = fs.readFileSync(HISTORY_JSONL_PATH, 'utf8').split('\n').filter((l) => l.trim().length > 0);
  console.log('\n=================================================================');
  console.log(`📈 全工作区统一审查历史质量轨迹 (最近 ${lines.length} 次记录)`);
  console.log('=================================================================');
  console.log('时间 (UTC)             | Commit   | 模式 | 状态 | 健康分 / 纯质量 | 耗时');
  console.log('-----------------------------------------------------------------');
  for (const line of lines.slice(-RECENT_HISTORY_LIMIT)) {
    const e = JSON.parse(line);
    const timeStr = (e.t || '').replace('T', ' ').slice(0, 19);
    const revStr = (e.rev || '00000000').padEnd(8);
    const modeStr = (e.fast ? 'Fast' : 'Full').padEnd(4);
    const badge = e.status === STATUS_PASS ? '🟢 达标' : '🔴 阻断';
    const health = Number(e.score || 0).toFixed(2).padStart(6);
    const qual = Number(e.qualityScore ?? e.score ?? 0).toFixed(2).padStart(6);
    const elapsed = `${Number(e.elapsed || 0).toFixed(1)}s`.padStart(5);
    console.log(`${timeStr} | ${revStr} | ${modeStr} | ${badge} | ${health} / ${qual} | ${elapsed}`);
  }
  console.log('=================================================================\n');
  process.exit(0);
}

function main() {
  const args = process.argv.slice(2);
  if (args.includes('--view') || args.includes('--latest')) {
    if (!fs.existsSync(LATEST_JSON_PATH)) {
      console.log('ℹ️ 未检测到历史全工作区审查快照 (.audit-logs/audit-latest.json)。');
      process.exit(1);
    }
    console.log(renderMarkdownDashboard(JSON.parse(fs.readFileSync(LATEST_JSON_PATH, 'utf8'))));
    process.exit(0);
  }
  if (args.includes('--history')) {
    displayHistoryLedger();
    return;
  }
  if (args.includes('--aas') || args.includes('--json')) {
    const target = args.includes('--aas') ? LATEST_AAS_PATH : LATEST_JSON_PATH;
    const content = fs.existsSync(target)
      ? fs.readFileSync(target, 'utf8')
      : JSON.stringify({ status: 'NONE', message: 'No audit snapshot recorded yet.' }, null, 2);
    console.log(content);
    process.exit(0);
  }

  let payload = null;
  const fileIdx = args.indexOf('--record-file');
  const jsonIdx = args.indexOf('--record-json');
  if (fileIdx !== -1 && args[fileIdx + 1]) {
    const p = path.resolve(process.cwd(), args[fileIdx + 1]);
    if (fs.existsSync(p)) payload = JSON.parse(fs.readFileSync(p, 'utf8'));
  } else if (jsonIdx !== -1 && args[jsonIdx + 1]) {
    payload = JSON.parse(args[jsonIdx + 1]);
  } else if (args.includes('--record-stdin')) {
    const stdinBuf = fs.readFileSync(0, 'utf8');
    if (stdinBuf.trim()) payload = JSON.parse(stdinBuf);
  }
  if (payload) {
    const res = recordAuditRun(payload);
    console.log(`  ✔ [Audit-Persistence] 全工作区审查快照已留痕 (${res.workspaceHealthScore}分 / 质量 ${res.codeQualityScore}分, Grade: ${res.grade})`);
    process.exit(0);
  }
  console.log('Usage: node scripts/common/record-workspace-audit.js [--latest|--history|--json|--aas|--record-json <json>|--record-file <file>|--record-stdin]');
}

function renderHeaderMeta(data) {
  const wsHealthStr = Number(data.workspaceHealthScore).toFixed(2);
  const wsGrade = data.grade || getGradeFromScore(data.workspaceHealthScore);
  return [
    `> **综合健康分**: **${wsHealthStr}** (Grade: **${wsGrade}**)`,
    data.autonomyRate != null ? `&nbsp;|&nbsp; **自研率**: **${Number(data.autonomyRate).toFixed(2)}%**` : '',
    data.polyglotIndex != null ? `&nbsp;|&nbsp; **语言均衡**: **${Number(data.polyglotIndex).toFixed(2)}**` : '',
    data.totalDebt != null ? `&nbsp;|&nbsp; **技术债总量**: **${data.totalDebt} 项**` : '',
  ].filter(Boolean).join(' ');
}

/**
 * Renders the failure diagnostics table and crash stacks if gate was blocked.
 *
 * @param {object} data - Normalized audit data.
 * @returns {string[]} Failure diagnostics markdown lines.
 */

function displayLatestAudit() {
  if (!fs.existsSync(LATEST_JSON_PATH)) {
    console.log(MSG_NO_SNAPSHOT);
    process.exit(1);
  }
  try {
    const raw = fs.readFileSync(LATEST_JSON_PATH, 'utf8');
    const data = JSON.parse(raw);
    console.log(renderMarkdownDashboard(data));
    process.exit(0);
  } catch (err) {
    console.error(`✖ Parse snapshot error: ${err.message}`);
    process.exit(1);
  }
}

/**
 * Display recent historical runs trend from jsonl ledger.
 */

function handleInspectFlags(args) {
  if (args.includes('--aas')) {
    if (fs.existsSync(LATEST_AAS_PATH)) {
      console.log(fs.readFileSync(LATEST_AAS_PATH, 'utf8'));
    } else {
      console.log(JSON.stringify({ schema: 'aas-v1', status: 'NONE', message: 'No AAS snapshot recorded yet.' }, null, 2));
    }
    process.exit(0);
  }

  if (args.includes(FLAG_JSON)) {
    if (fs.existsSync(LATEST_JSON_PATH)) {
      console.log(fs.readFileSync(LATEST_JSON_PATH, 'utf8'));
    } else {
      console.log(JSON.stringify({ status: 'NONE', message: 'No audit snapshot recorded yet.' }, null, 2));
    }
    process.exit(0);
  }
}

/**
 * Resolves CLI record payload from file, argument string, or stdin.
 *
 * @param {string[]} args - Process arguments.
 * @returns {object|null} Parsed record payload or null.
 */
function resolveRecordPayload(args) {
  const recordFileIdx = args.indexOf(FLAG_RECORD_FILE);
  if (recordFileIdx !== -1 && args[recordFileIdx + 1]) {
    const fPath = path.resolve(process.cwd(), args[recordFileIdx + 1]);
    if (fs.existsSync(fPath)) {
      return JSON.parse(fs.readFileSync(fPath, 'utf8'));
    }
  }

  const recordJsonIdx = args.indexOf(FLAG_RECORD_JSON);
  if (recordJsonIdx !== -1 && args[recordJsonIdx + 1]) {
    return JSON.parse(args[recordJsonIdx + 1]);
  }

  if (args.includes(FLAG_RECORD_STDIN)) {
    const inputBuf = fs.readFileSync(0, 'utf8');
    if (inputBuf.trim()) {
      return JSON.parse(inputBuf);
    }
  }

  return null;
}


if (require.main === module) {
  main();
}

module.exports = {
  recordAuditRun,
  renderMarkdownDashboard,
  appendHistoryLedger,
  resolveAuditFailures,
  LATEST_JSON_PATH,
  LATEST_MD_PATH,
  HISTORY_JSONL_PATH,
};
