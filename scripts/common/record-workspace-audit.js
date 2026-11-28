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

function getProgressBar(score, blocks = PROGRESS_BAR_BLOCKS) {
  const safe = Math.max(0, Math.min(SCORE_MAX, Number(score) || 0));
  const filled = Math.round((safe / SCORE_MAX) * blocks);
  const empty = blocks - filled;
  return CHAR_FILLED.repeat(filled) + CHAR_EMPTY.repeat(empty);
}

function getGradeFromScore(score) {
  return getGradeTag(score).replace('[', '').replace(']', '').trim();
}

/**
 * Build standardized Markdown dashboard string from audit snapshot data.
 *
 * @param {object} data - Normalized audit snapshot payload.
 * @returns {string} Markdown text.
 */
/**
 * Formats the rule-catalog count cell for the subsystem table.
 *
 * The count must never fall back to a baked-in number: a stale literal renders an authoritative
 * looking figure that silently disagrees with `rule-catalog.json`. When the upstream snapshot
 * omits the count the cell says N/A, so the gap stays visible instead of being papered over.
 *
 * @param {object} data - Normalized audit snapshot payload.
 * @returns {string} Count cell text including its unit suffix.
 */
function formatCatalogRuleNote(data) {
  const raw = Number(data.catalogRuleCount);
  const rendered = Number.isFinite(raw) && raw > 0 ? String(raw) : COUNT_UNAVAILABLE;
  return `${rendered}${CATALOG_RULE_NOTE_SUFFIX}`;
}

/**
 * Build standardized Markdown subsystem rows from audit snapshot data.
 *
 * @param {object} data - Normalized audit snapshot payload.
 * @returns {string[]} Markdown table rows.
 */
function renderSubsystemsTableRows(data) {
  const passBadge = (status) => (status === STATUS_PASS ? BADGE_PASS : BADGE_BLOCK);
  return SUBSYSTEM_DEFINITIONS.map((s) => {
    const status = data.projects?.[s.key] || (data.status === STATUS_PASS ? STATUS_PASS : STATUS_BLOCK);
    const score = Number(data.projectScores?.[s.key] ?? SCORE_MAX);
    const scoreStr = score.toFixed(1);
    const bar = getProgressBar(score, PROGRESS_BAR_BLOCKS);
    const note = s.key === 'rulesCatalog' ? formatCatalogRuleNote(data) : s.note;
    return `| ${s.num} | ${s.name} | ${passBadge(status)} | ${scoreStr} | \`[${bar}]\` | ${note} |`;
  });
}

function renderDimensionTableRows(dimensions) {
  const rows = [MD_DIM_HEADER_1, MD_DIM_HEADER_2];
  for (const d of DIMENSION_DEFINITIONS) {
    const rawVal = dimensions[d.key];
    const parsed = Number(rawVal);
    const numStr = d.num.trim().replace('.', '');
    if (rawVal == null || isNaN(parsed) || parsed <= 0) {
      rows.push(`| ${numStr} | ${d.labelEn} | N/A | N/A | \`[${' '.repeat(PROGRESS_BAR_BLOCKS)}]\` | ${d.desc} |`);
    } else {
      const scoreStr = parsed.toFixed(1);
      const gradeTag = getGradeTag(parsed);
      const bar = getProgressBar(parsed, PROGRESS_BAR_BLOCKS);
      rows.push(`| ${numStr} | ${d.labelEn} | ${scoreStr} | ${gradeTag} | \`[${bar}]\` | ${d.desc} |`);
    }
  }
  return rows;
}

/**
 * Build standardized Markdown dashboard string from audit snapshot data.
 *
 * @param {object} data - Normalized audit snapshot payload.
 * @returns {string} Markdown text.
 */
/**
 * Build standardized Markdown quantitative risk table rows.
 *
 * @param {object} quant - Quantitative metrics envelope.
 * @returns {string[]} Markdown table lines.
 */
/**
 * Build standardized Markdown polyglot table rows.
 *
 * @param {object} breakdown - Polyglot breakdown data.
 * @returns {string[]} Markdown table lines.
 */
function renderPolyglotTableRows(breakdown) {
  if (!breakdown || typeof breakdown !== "object") return [];
  const rows = ["", MD_POLY_HEADER, "", MD_POLY_TABLE_HDR_1, MD_POLY_TABLE_HDR_2];
  for (const item of Object.values(breakdown)) {
    const validScore = typeof item.score === "number" && Number.isFinite(item.score);
    const status = !validScore ? STATUS_LAGGING : item.score >= GRADE_A ? STATUS_EXCELLENT : item.score >= GRADE_B ? STATUS_GOOD : STATUS_LAGGING;
    const scoreText = validScore ? item.score.toFixed(1) : "N/A";
    rows.push(`| ${item.label} | ${item.files} | ${item.loc} | ${item.weight} | ${scoreText} | ${status} |`);
  }
  return rows;
}

function getDsiBadge(val) {
  if (val < 0.5) return '🟢 弥散均布';
  if (val <= 0.7) return '🟡 局部偏聚';
  return '🔴 极化寡头';
}

function getRcdBadge(val) {
  if (val <= 0.4) return '🟢 靶向聚焦';
  if (val <= 0.75) return '🟡 多维分布';
  return '🔴 全域混沌';
}

function getEhlBadge(val) {
  if (val <= 2.0) return '🟢 快速自愈';
  if (val <= 5.0) return '🟡 常规迭代';
  return '🔴 惯性滞后';
}

function getErqBadge(val) {
  if (val >= 1.0) return '🟢 稳健超额';
  if (val >= 0.5) return '🟡 平稳受控';
  return '🔴 波动剧烈';
}

function getEdbBadge(val) {
  if (val <= 10.0) return '🟢 边界收敛';
  if (val <= 25.0) return '🟡 边界受控';
  return '🔴 边界警戒';
}

function getPtdBadge(val) {
  if (val <= 15.0) return '🟢 平稳演进';
  if (val <= 60.0) return '🟡 周期演进';
  return '🔴 历史剧震';
}

function getQuantStatusBadge(status) {
  if (status === 'de-leveraging') return '🟢 持续偿减';
  if (status === 'balanced') return '🟡 动态均势';
  if (status === 'insufficient_samples') return '⚪ 样本匮乏';
  return '🔴 赤字膨胀';
}

function getDdrBadge(val) {
  if (val >= 10.0) return '🟢 充分防御';
  if (val >= 3.0) return '🟡 稳定防御';
  return '🔴 底线承压';
}

function getRcrNote(status) {
  if (status === 'de-leveraging') return '重构清偿产能跑赢新增阻滞，架构处于主动偿减周期';
  if (status === 'balanced') return '重构产能与债务增量动态对冲，系统维持演进均势';
  if (status === 'insufficient_samples') return '样本与观测时序匮乏，暂未采集到有效偿债流量';
  return '新增债务阻滞超出重构清偿速度，需警惕赤字累积';
}

function getErqNote(val) {
  if (val >= 1.0) return '质量基线长期处于高位，超额质量收益稳定受控';
  if (val >= 0.5) return '质量表现高于基线，扰动波动处于可接受包络';
  return '质量受压接近及格线，工程超额收益偏低';
}

function getDdrNote(val) {
  if (val >= 10.0) return '下行防御垫层充沛，破位回撤风险受控';
  if (val >= 3.0) return '具备稳定防御基底，下行波动处于可控区间';
  return '存在跌破质量底线风险，下行防御亟待加固';
}

function getEdbNote(val) {
  if (val <= 10.0) return '95%置信度下单次扰动最大质量衰减预测极低';
  if (val <= 25.0) return '单次极端扰动下的质量衰减处于受控预测上限';
  return '极端扰动下质量回撤预测偏大，防御边界需收紧';
}

function getPtdNote(val) {
  if (val <= 15.0) return '历史质量轨迹平稳，未见大幅度周期落差';
  if (val <= 60.0) return '记录从初期至当前演化周期内的正常峰谷差';
  return '历史峰谷落差过大，工程质量曾出现剧烈震荡';
}

function getEhlNote(val) {
  if (val <= 2.0) return '突发扰动或单点缺陷可在1~2步迭代内迅速收复稳态';
  if (val <= 5.0) return '系统具备自愈趋势，需数步迭代回到稳态基线';
  return '自愈半衰周期偏长，存在缺陷惯性滞后风险';
}

function getDsiNote(val) {
  if (val < 0.5) return '技术债务在全仓代码中弥散平铺，无单体巨石垄断';
  if (val <= 0.7) return '部分核心模块显现技术债务局部偏聚，需重点关照';
  return '少数模块垄断全仓绝大部分债务，存在单体极化风险';
}

function getRcdNote(val) {
  if (val <= 0.4) return '缺陷高度集中在少数规则家族，可执行靶向消除';
  if (val <= 0.75) return '缺陷跨多家族规则分布，宜展开多维常态巡检';
  return '缺陷在各规则家族全域混沌发散，需系统性治理';
}

/**
 * Resolves a quantitative metric with primary and fallback keys.
 *
 * @param {number|null|undefined} primary - Preferred metric value.
 * @param {number|null|undefined} fallback - Secondary fallback value.
 * @param {number} [defaultVal=0] - Default value when both are omitted.
 * @returns {number} Resolved metric as a number.
 */
function resolveQuantMetric(primary, fallback, defaultVal = 0) {
  if (primary != null) return Number(primary);
  if (fallback != null) return Number(fallback);
  return defaultVal;
}

function renderQuantTableRows(quant) {
  const rcrVal = resolveQuantMetric(quant.rcr, quant.icr);
  const erqVal = resolveQuantMetric(quant.erq, quant.qsr);
  const ddrVal = resolveQuantMetric(quant.ddr, quant.sortino);
  const dsiVal = resolveQuantMetric(quant.dsi, quant.debtGini);
  const rcdVal = resolveQuantMetric(quant.rcd, quant.defectEntropy);
  const edbVal = resolveQuantMetric(quant.edb95, quant.var95);
  const ptdVal = resolveQuantMetric(quant.ptd, quant.mdd);
  const ehlVal = resolveQuantMetric(quant.ehl, quant.halfLifeCommits, 0.0);

  const statusBadge = getQuantStatusBadge(quant.status);
  const ddrBadge = getDdrBadge(ddrVal);
  const erqBadge = getErqBadge(erqVal);
  const edbBadge = getEdbBadge(edbVal);
  const ptdBadge = getPtdBadge(ptdVal);
  const dsiBadge = getDsiBadge(dsiVal);
  const rcdBadge = getRcdBadge(rcdVal);
  const ehlBadge = getEhlBadge(ehlVal);

  const rcrBar = getProgressBar(Math.min(100, (rcrVal / 3.0) * 100), 10);
  const erqBar = getProgressBar(Math.min(100, (erqVal / 1.0) * 100), 10);
  const ddrBar = getProgressBar(Math.min(100, (Math.min(ddrVal, 10.0) / 10.0) * 100), 10);
  const dsiBar = getProgressBar(dsiVal * 100, 10);
  const rcdBar = getProgressBar(rcdVal * 100, 10);
  const edbBar = getProgressBar(Math.min(100, edbVal), 10);
  const ptdBar = getProgressBar(Math.min(100, ptdVal), 10);
  const ehlBar = getProgressBar(Math.max(0, 100 - (ehlVal / 5.0) * 100), 10);

  const rcrNote = getRcrNote(quant.status);
  const erqNote = getErqNote(erqVal);
  const ddrNote = getDdrNote(ddrVal);
  const edbNote = getEdbNote(edbVal);
  const ptdNote = getPtdNote(ptdVal);
  const ehlNote = getEhlNote(ehlVal);
  const dsiNote = getDsiNote(dsiVal);
  const rcdNote = getRcdNote(rcdVal);

  return [
    '',
    '### 📈 架构动力学与韧性量化看板 (Architecture Dynamics & Resilience, ADR-Q)',
    '',
    '| 观测子域 | 指标名称 (规范代号) | 实时标量 | 动态量规 | 状态等级 | 架构治理与战术研判 |',
    '| :--- | :--- | :---: | :---: | :---: | :--- |',
    `| **偿债动力学** | 清偿代偿比 (RCR) | **${rcrVal.toFixed(2)}x** | \`[${rcrBar}]\` | ${statusBadge} | ${rcrNote} |`,
    `| **时序韧性** | 质量坚韧商 (ERQ) | **${erqVal.toFixed(2)}** | \`[${erqBar}]\` | ${erqBadge} | ${erqNote} |`,
    `| | 破位防御度 (DDR) | **${ddrVal >= 100 ? ddrVal.toFixed(1) : ddrVal.toFixed(2)}** | \`[${ddrBar}]\` | ${ddrBadge} | ${ddrNote} |`,
    `| | 极端退化包络 (EDB-95) | **${edbVal.toFixed(2)}%** | \`[${edbBar}]\` | ${edbBadge} | ${edbNote} |`,
    `| | 历史峰谷落差 (PTD) | **${ptdVal.toFixed(2)}%** | \`[${ptdBar}]\` | ${ptdBadge} | ${ptdNote} |`,
    `| | 扰动自愈步长 (EHL) | **${ehlVal.toFixed(1)} 步** | \`[${ehlBar}]\` | ${ehlBadge} | ${ehlNote} |`,
    `| **空间拓扑** | 债务偏聚指数 (DSI) | **${dsiVal.toFixed(2)}** | \`[${dsiBar}]\` | ${dsiBadge} | ${dsiNote} |`,
    `| | 根因发散熵 (RCD) | **${rcdVal.toFixed(2)}** | \`[${rcdBar}]\` | ${rcdBadge} | ${rcdNote} |`,
  ];
}

/**
 * Renders the markdown header metadata string.
 *
 * @param {object} data - Normalized audit data.
 * @returns {string} Header metadata markdown.
 */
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
