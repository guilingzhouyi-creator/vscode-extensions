/**
 * Module: Tooling — Quant & Polyglot Markdown Table Renderers
 * File Path: scripts/common/lib/audit-quant-markdown.js
 * Architecture Role: Renders polyglot balance and ADR-Q quantitative risk Markdown tables
 *   for unified workspace dashboards cleanly separated from core Markdown assembly.
 * Dependencies & Triggers: Zero external runtime dependencies; invoked by `audit-markdown-renderer.js`.
 * Responsibilities:
 *   1. Format ASCII progress gauges and semantic status badges for polyglot and quant rows;
 *   2. Render the 5-language polyglot balance Markdown table;
 *   3. Render the 8-indicator ADR-Q quantitative risk and debt dynamics table.
 * Exit Semantics & Design Rationale: Pure formatting helpers with shallow nesting and zero I/O.
 */
'use strict';

const PROGRESS_BAR_BLOCKS = 20;
const SCORE_MAX = 100;
const GRADE_A = 90.0;
const GRADE_B = 80.0;

function makeBar(score, blocks = PROGRESS_BAR_BLOCKS) {
  const safe = Math.max(0, Math.min(SCORE_MAX, Number(score) || 0));
  const filled = Math.round((safe / SCORE_MAX) * blocks);
  return '█'.repeat(filled) + '░'.repeat(blocks - filled);
}

function getPolyglotStatusLabel(score) {
  if (typeof score !== 'number' || !Number.isFinite(score)) return '✖ 滞后';
  if (score >= GRADE_A) return '✔ 优秀';
  if (score >= GRADE_B) return '▲ 良好';
  return '✖ 滞后';
}

function renderPolyglotTableRows(breakdown) {
  if (!breakdown || typeof breakdown !== 'object') return [];
  const rows = [
    '',
    '### 🌐 多语言技术栈质量均衡与离散度分布',
    '',
    '| 语言栈 | 源码文件 | 物理行数 (LOC) | 对数权重 | 质量得分 | 状态 |',
    '| :--- | :---: | :---: | :---: | :---: | :--- |',
  ];
  for (const item of Object.values(breakdown)) {
    const valid = typeof item.score === 'number' && Number.isFinite(item.score);
    const scoreText = valid ? item.score.toFixed(1) : 'N/A';
    const status = getPolyglotStatusLabel(item.score);
    rows.push(
      `| ${item.label} | ${item.files} | ${item.loc} | ${item.weight} | ${scoreText} | ${status} |`,
    );
  }
  return rows;
}

const QUANT_STATUS_MAP = Object.freeze({
  'de-leveraging': '🟢 积极去杠杆',
  balanced: '🟡 动态均势',
  insolvent: '🔴 债台高筑',
});

function pickDescendingBadge(val, highCut, midCut, labels) {
  if (val >= highCut) return labels[0];
  if (val >= midCut) return labels[1];
  return labels[2];
}

function pickAscendingBadge(val, lowCut, midCut, labels) {
  if (val <= lowCut) return labels[0];
  if (val <= midCut) return labels[1];
  return labels[2];
}

function getQuantBadge(kind, val) {
  if (kind === 'status') return QUANT_STATUS_MAP[val] || '⚪ 样本积蓄中';
  if (kind === 'erq') return pickDescendingBadge(val, 1.5, 0.8, ['🟢 稳健高韧', '🟡 韧性合格', '🔴 高噪低韧']);
  if (kind === 'ddr') return pickDescendingBadge(val, 2.0, 1.0, ['🟢 坚不可摧', '🟡 守卫达标', '🔴 破位失守']);
  if (kind === 'edb') return pickAscendingBadge(val, 2.0, 5.0, ['🟢 波动极微', '🟡 风险可控', '🔴 尾部崩塌']);
  if (kind === 'ptd') return pickAscendingBadge(val, 2.0, 5.0, ['🟢 磐石稳态', '🟡 轻度扰动', '🔴 深度回撤']);
  if (kind === 'ehl') return pickAscendingBadge(val, 2.0, 5.0, ['🟢 快速自愈', '🟡 常规迭代', '🔴 积重难返']);
  if (kind === 'dsi') {
    const adj = val < 0.5 ? 0 : val <= 0.7 ? 1 : 2;
    return ['🟢 弥散均布', '🟡 局部偏聚', '🔴 极化寡头'][adj];
  }
  return pickAscendingBadge(val, 0.4, 0.75, ['🟢 靶向聚焦', '🟡 多维分布', '🔴 全域混沌']);
}

function formatQuantRow(domain, title, valStr, barPct, badge) {
  const bar = makeBar(barPct, 10);
  return `| ${domain} | ${title} | **${valStr}** | \`[${bar}]\` | ${badge} |`;
}

function renderQuantTableRows(quant) {
  if (!quant || typeof quant !== 'object') return [];
  const num = (a, b, d = 0) => Number(a ?? b ?? d);
  const rcr = num(quant.rcr, quant.icr);
  const erq = num(quant.erq, quant.qsr);
  const ddr = num(quant.ddr, quant.sortino);
  const dsi = num(quant.dsi, quant.debtGini);
  const rcd = num(quant.rcd, quant.defectEntropy);
  const edb = num(quant.edb95, quant.var95);
  const ptd = num(quant.ptd, quant.mdd);
  const ehl = num(quant.ehl, quant.halfLifeCommits);
  const ddrText = ddr >= 100 ? ddr.toFixed(1) : ddr.toFixed(2);

  return [
    '',
    '### 📈 架构动力学与韧性量化看板 (Architecture Dynamics & Resilience, ADR-Q)',
    '',
    '| 观测子域 | 指标名称 (规范代号) | 实时标量 | 动态量规 | 状态等级 |',
    '| :--- | :--- | :---: | :---: | :---: |',
    formatQuantRow('**偿债动力学**', '清偿代偿比 (RCR)', `${rcr.toFixed(2)}x`, Math.min(100, (rcr / 3) * 100), getQuantBadge('status', quant.status)),
    formatQuantRow('**时序韧性**', '质量坚韧商 (ERQ)', erq.toFixed(2), Math.min(100, erq * 100), getQuantBadge('erq', erq)),
    formatQuantRow('', '破位防御度 (DDR)', ddrText, Math.min(100, Math.min(ddr, 10) * 10), getQuantBadge('ddr', ddr)),
    formatQuantRow('', '极端退化包络 (EDB-95)', `${edb.toFixed(2)}%`, Math.min(100, edb), getQuantBadge('edb', edb)),
    formatQuantRow('', '历史峰谷落差 (PTD)', `${ptd.toFixed(2)}%`, Math.min(100, ptd), getQuantBadge('ptd', ptd)),
    formatQuantRow('', '扰动自愈步长 (EHL)', `${ehl.toFixed(1)} 步`, Math.max(0, 100 - (ehl / 5) * 100), getQuantBadge('ehl', ehl)),
    formatQuantRow('**空间拓扑**', '债务偏聚指数 (DSI)', dsi.toFixed(2), dsi * 100, getQuantBadge('dsi', dsi)),
    formatQuantRow('', '根因发散熵 (RCD)', rcd.toFixed(2), rcd * 100, getQuantBadge('rcd', rcd)),
  ];
}

module.exports = Object.freeze({
  makeBar,
  renderPolyglotTableRows,
  renderQuantTableRows,
});
