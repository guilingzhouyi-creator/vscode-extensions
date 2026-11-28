/**
 * Module: Workspace Tooling — Audit Summary Dashboard, CI Summary & Agent Envelope Renderers
 * File Path: scripts/common/lib/audit-summary-renderers.js
 * Architecture Role: Presentation module for v2 unified workspace audit summaries, rendering
 *   the panoramic console dashboard, GitHub Step Summary Markdown tables, and structured AAS
 *   agent envelopes without disk side effects on core governance state.
 * Dependencies & Triggers: Consumes `./audit-scoring-engine`, `./workspace-eloc-rollup`, and
 *   `./audit-markdown-renderer`; invoked by `render-audit-all-summary.js`.
 * Responsibilities:
 *   1. Provide Unicode terminal display width, CJK alignment, and progress bar helpers;
 *   2. Render the 6-pillar + ELOC-weighted 10D + polyglot/ELOC/quant console dashboard;
 *   3. Format GitHub Actions Step Summary tables and `--agent` AAS JSON envelopes.
 * Exit Semantics & Design Rationale: Pure presentation helpers reusing unified SSOT `getGradeTag`.
 */
'use strict';

const fs = require('fs');
const { getGradeTag } = require('./audit-scoring-engine');
const { renderEloc5dMarkdown } = require('./workspace-eloc-rollup');

const TARGET_WIDTH = 75;

function isWideCodePoint(code) {
  if (code >= 0x2500 && code <= 0x259f) return false;
  if (code === 0x2705 || code === 0x274c) return true;
  const wideRanges = [
    [0x2e80, 0x2fff], [0x3400, 0x4dbf], [0x4e00, 0x9fff], [0xf900, 0xfaff],
    [0xff01, 0xff60], [0xffe0, 0xffe6], [0x1f300, 0x1f9ff], [0x20000, 0x2a6df],
  ];
  return wideRanges.some(([lo, hi]) => code >= lo && code <= hi);
}

function strWidth(str) {
  let width = 0;
  for (const ch of str) {
    width += isWideCodePoint(ch.codePointAt(0)) ? 2 : 1;
  }
  return width;
}

function alignCellLeft(text, width) {
  const pad = Math.max(0, width - strWidth(text));
  return text + ' '.repeat(pad);
}

function formatDashboardRow(content) {
  const pad = Math.max(0, TARGET_WIDTH - strWidth(content));
  return '│' + content + ' '.repeat(pad) + '│';
}

function makeBar(score, blocks = 20) {
  const filled = Math.max(0, Math.min(blocks, Math.round((score / 100) * blocks)));
  return '█'.repeat(filled) + '░'.repeat(blocks - filled);
}

function fmtScore(val) {
  const n = Number(val);
  if (!Number.isFinite(n)) return '   N/A';
  return (Number.isInteger(n) ? n.toFixed(1) : String(Math.round(n * 100) / 100)).padStart(6);
}

function formatSectionBorder(title) {
  return '├' + title + '─'.repeat(Math.max(0, TARGET_WIDTH - strWidth(title))) + '┤';
}

function renderTenDimensionsRows(tenDimensions, dimDefinitions) {
  if (!tenDimensions) {
    console.log(formatDashboardRow(' [离线基线快照未就绪 - 优雅降级模式]'));
    return;
  }
  const dims = Array.isArray(dimDefinitions) ? dimDefinitions : [];
  for (const d of dims) {
    const rawScore = tenDimensions[d.key];
    const parsedScore = Number(rawScore ?? 0);
    const valid = rawScore != null && !Number.isNaN(parsedScore) && parsedScore > 0;
    const bar = valid ? makeBar(parsedScore, 20) : ' '.repeat(20);
    const scoreStr = valid ? fmtScore(parsedScore) : '   N/A';
    const gradeTag = valid ? getGradeTag(parsedScore) : '';
    const row = d.num.padEnd(4) + alignCellLeft(d.name, 17) + bar + ' ' + scoreStr + ' ' + gradeTag + ' ' + d.desc;
    console.log(formatDashboardRow(row));
  }
}

function renderTelemetrySummaryLines(summary) {
  const pb = summary.polyglotBreakdown || {};
  const langTokens = [
    ['TS', pb.typescript?.score],
    ['RS', pb.rust?.score],
    ['GD', pb.gdscript?.score],
    ['PY', pb.python?.score],
    ['SH', pb.shell?.score],
  ]
    .map(([k, v]) => `${k}:${typeof v === 'number' ? v.toFixed(1) : 'N/A'}`)
    .join(' ');
  console.log(formatDashboardRow(` 多语言 : ${langTokens}`));

  const lc = summary.eloc5dSummary?.liveCodebase;
  const cd = summary.eloc5dSummary?.currentDiff;
  if (lc && lc.eloc > 0) {
    const elocK = `${Math.round(lc.eloc / 1000)}k`;
    const locK = `${Math.round(lc.loc / 1000)}k`;
    const net = cd?.netElocDelta >= 0 ? `+${cd?.netElocDelta ?? 0}` : String(cd?.netElocDelta ?? 0);
    console.log(formatDashboardRow(` 5D ELOC: ${elocK}/${locK} (${lc.effectiveDensity}%) · TSPR ${lc.weightedTspr} · 净变动 ${net}`));
  }

  const q = summary.quant;
  const ds = summary.debtSummary;
  if (q || ds) {
    const rcr = q ? `RCR ${Number(q.rcr ?? 0).toFixed(2)}x` : '';
    const erq = q ? `ERQ ${Number(q.erq ?? 0).toFixed(2)}` : '';
    const dsi = q ? `DSI ${Number(q.dsi ?? 0).toFixed(2)}` : '';
    const debt = ds
      ? `债务 ${ds.total} (${ds.bySeverity?.error ?? 0}E/${ds.bySeverity?.warning ?? 0}W)`
      : '';
    const line = [rcr, erq, dsi, debt].filter(Boolean).join(' · ');
    console.log(formatDashboardRow(` 风控/债: ${line}`));
  }
}

function formatHealthVal(val) {
  return val % 1 === 0 ? val.toFixed(1) : String(val);
}

function formatFreshTag(fresh, key) {
  const entry = fresh ? fresh[key] : null;
  if (!entry) return '';
  if (!entry.isStale) return ' [实时]';
  const age = entry.ageMinutes != null ? entry.ageMinutes : '?';
  return ` [陈旧${age}m]`;
}

function renderDashboardHeader(summary, borderTop, borderMid) {
  const wsHealth = summary.workspaceHealthScore;
  const wsHealthStr = formatHealthVal(wsHealth);
  const codeQual = summary.codeQualityScore != null ? summary.codeQualityScore : wsHealth;
  const qualStr = formatHealthVal(codeQual);

  console.log('');
  console.log(borderTop);
  const titleText = '全工作区跨项目统一审查与十维质量全景看板 v2';
  const titlePad = Math.max(0, Math.floor((TARGET_WIDTH - strWidth(titleText)) / 2));
  console.log(formatDashboardRow(' '.repeat(titlePad) + titleText));
  console.log(borderMid);

  let summaryText = `健康分: ${wsHealthStr}(${summary.grade}) | 纯质量: ${qualStr}`;
  if (summary.autonomyRate != null) summaryText += ` | CAI: ${Number(summary.autonomyRate).toFixed(1)}%`;
  if (summary.polyglotIndex != null) summaryText += ` | 多语言: ${Number(summary.polyglotIndex).toFixed(1)}`;
  console.log(formatDashboardRow(' ' + summaryText));
}

function renderSystemsSection(summary) {
  console.log(formatSectionBorder('─ [全工作区六大核心子系统基石得分] '));
  const ps = summary.projectScores || {};
  const pj = summary.projects || {};
  const fresh = summary.freshness || {};
  const ruleCount = summary.catalogRuleCount || 0;

  const sysDefinitions = [
    { name: '工作区物理卫生', key: 'hygiene', score: ps.hygiene, note: '(8维物理卫生/同构)' },
    { name: '单源规则目录', key: 'rulesCatalog', score: ps.rulesCatalog, note: `(${ruleCount}规则/SSOT)` },
    { name: 'auto-refactor', key: 'autoRefactor', score: ps.autoRefactor, note: `(AST引擎${formatFreshTag(fresh, 'autoRefactor')})` },
    { name: 'workspace-timing', key: 'workspaceTiming', score: ps.workspaceTiming, note: `(扩展门禁${formatFreshTag(fresh, 'workspaceTiming')})` },
    { name: 'WebGames配置架构', key: 'webGames', score: ps.webGames, note: `(GDScript${formatFreshTag(fresh, 'webGames')})` },
    { name: 'fractal-git', key: 'fractalGit', score: ps.fractalGit, note: `(Rust内核${formatFreshTag(fresh, 'fractalGit')})` },
  ];

  for (const sys of sysDefinitions) {
    const icon = pj[sys.key] === 'PASS' ? '✔' : '✖';
    const row = ` ${icon} ` + alignCellLeft(sys.name, 17) + makeBar(sys.score, 20) + ' ' + fmtScore(sys.score) + ' ' + sys.note;
    console.log(formatDashboardRow(row));
  }
}

function renderDashboardFooter(summary, elapsedSec, borderMid, borderBot) {
  console.log(borderMid);
  const gs = summary.gateSummary || {};
  const gateText = gs.totalPillars ? `${gs.passedPillars}/${gs.totalPillars}通过` : summary.status;
  const globalStatus = summary.status === 'BLOCK' ? '🔴 存在违规异常' : '🟢 全域质量达标';
  console.log(formatDashboardRow(` 耗时: ${elapsedSec}s  |  门禁: ${gateText}  |  全局状态: ${globalStatus}`));
  console.log(borderBot);

  if (summary.status === 'BLOCK' && Array.isArray(summary.failures) && summary.failures.length > 0) {
    for (const f of summary.failures.slice(0, 4)) {
      const filesCount = Array.isArray(f.targetFiles) ? f.targetFiles.length : 0;
      const filesPart = filesCount > 0 ? ` (${filesCount}文件)` : '';
      const id = f.pillarId || f.stepId;
      console.log(`  ✖ [${id}] ${f.errorSummary}${filesPart}`);
    }
  }
  console.log('💡 统一审查快照已落盘至: .audit-logs/audit-latest.json | audit-latest.aas.json | audit-latest.md');
  console.log('💡 质量历史轨迹已追加至: .audit-logs/audit-history.jsonl');
}

/**
 * Renders the 2-track console dashboard table for audit-all.
 *
 * @param {object} summary - Aggregated workspace audit summary payload.
 * @param {number} elapsedSec - Total audit wall-clock seconds.
 * @param {ReadonlyArray<object>} dimDefinitions - 10-dimension descriptor list.
 */
function renderConsoleDashboard(summary, elapsedSec, dimDefinitions) {
  const borderTop = '┌' + '─'.repeat(TARGET_WIDTH) + '┐';
  const borderMid = '├' + '─'.repeat(TARGET_WIDTH) + '┤';
  const borderBot = '└' + '─'.repeat(TARGET_WIDTH) + '┘';

  renderDashboardHeader(summary, borderTop, borderMid);
  renderSystemsSection(summary);
  console.log(formatSectionBorder('─ [全工作区跨项目加权十维工程质量全景指数] '));
  renderTenDimensionsRows(summary.tenDimensions, dimDefinitions);
  console.log(formatSectionBorder('─ [多语言 · 5D ELOC · 风控与跨项目债务速览] '));
  renderTelemetrySummaryLines(summary);
  renderDashboardFooter(summary, elapsedSec, borderMid, borderBot);
}

function appendGithubStepSummary(summaryFile, summary, elapsedSec, dimDefinitions) {
  if (!summaryFile) return;
  const { renderMarkdownDashboard } = require('./audit-markdown-renderer');
  const md = renderMarkdownDashboard({
    ...summary,
    recordedAt: summary.timestamp || new Date().toISOString(),
    elapsedSeconds: elapsedSec,
  });
  try {
    fs.appendFileSync(summaryFile, md, 'utf8');
  } catch (err) {
    void err;
  }
  void dimDefinitions;
  void renderEloc5dMarkdown;
}

/**
 * Builds the structured AAS v1.0/v2 envelope for `--agent` CLI consumers.
 *
 * @param {object} summary - Workspace audit summary.
 * @param {string} [runner='sh'] - Invoking runner platform (`sh` or `ps1`).
 * @returns {object} Machine-actionable AAS JSON envelope.
 */
function buildAgentEnvelope(summary, runner = 'sh') {
  const pj = summary.projects || {};
  const failedSubsystems = [
    ['hygiene', 'hygiene'],
    ['rulesCatalog', 'rules'],
    ['autoRefactor', 'auto-refactor'],
    ['workspaceTiming', 'workspace-timing'],
    ['webGames', 'WebGames'],
    ['fractalGit', 'fractal-git'],
  ]
    .filter(([key]) => pj[key] !== 'PASS')
    .map(([, label]) => label);

  const verifyCmd =
    runner === 'ps1'
      ? 'pwsh -File scripts/ps1/audit-all.ps1 -Fast'
      : 'bash scripts/sh/audit-all.sh --fast';

  const targetFiles = [];
  for (const f of summary.failures || []) {
    for (const file of f.targetFiles || []) {
      if (!targetFiles.includes(file) && targetFiles.length < 30) {
        targetFiles.push(file);
      }
    }
  }

  return {
    schema: 'aas-v1',
    protocolVersion: '2.0.0',
    recordedAt: new Date().toISOString(),
    status: summary.status,
    gate: 'audit-all',
    exitCode: summary.exitCode,
    summary:
      summary.status === 'BLOCK'
        ? `Unified workspace review failed with violations in: ${failedSubsystems.join(', ')}.`
        : 'All workspace quality checks passed across 6 core subsystems.',
    compositeHealth: summary.workspaceHealthScore,
    codeQualityScore: summary.codeQualityScore,
    grade: summary.grade,
    gateSummary: summary.gateSummary,
    subsystems: {
      hygiene: pj.hygiene,
      rules: pj.rulesCatalog,
      autoRefactor: pj.autoRefactor,
      workspaceTiming: pj.workspaceTiming,
      webGames: pj.webGames,
      fractalGit: pj.fractalGit,
    },
    ...(summary.freshness ? { freshness: summary.freshness } : {}),
    ...(summary.debtSummary ? { debtSummary: summary.debtSummary } : {}),
    ...(summary.projectTenDimensions ? { projectTenDimensions: summary.projectTenDimensions } : {}),
    quant: summary.quant,
    failures: summary.failures || [],
    agentDirectives: {
      targetFiles,
      remediationPriority: failedSubsystems,
      verificationCommand: verifyCmd,
      fastRecheckCommand: verifyCmd,
    },
  };
}

module.exports = Object.freeze({
  TARGET_WIDTH,
  getGradeTag,
  isWideCodePoint,
  strWidth,
  alignCellLeft,
  formatDashboardRow,
  makeBar,
  renderTenDimensionsRows,
  renderConsoleDashboard,
  appendGithubStepSummary,
  buildAgentEnvelope,
});
