/**
 * Module: Tooling — Workspace Audit Markdown Dashboard Renderer
 * File Path: scripts/common/lib/audit-markdown-renderer.js
 * Architecture Role: Renders `.audit-logs/audit-latest.md` combining dual-track health scores,
 *   failure diagnostics, 6-subsystem pillars, 4-project 10D comparison matrix, data freshness &
 *   cross-project debt breakdown, polyglot/ADR-Q tables, and 5D ELOC cumulative summaries.
 * Dependencies & Triggers: Consumes `../gate-failure-contract`, `./audit-scoring-engine`,
 *   `./audit-quant-markdown`, `./workspace-eloc-rollup`, and `../ten-dimensions-contract.json`.
 * Responsibilities:
 *   1. Format subsystem pillars, 4-project 10D comparison matrix, freshness & debt ledgers;
 *   2. Render failure diagnostic tables and actionable crash stack summaries;
 *   3. Assemble the unified Markdown dashboard cleanly within per-file ELOC budgets.
 * Exit Semantics & Design Rationale: Pure rendering module with bounded CC and zero filesystem I/O.
 */
'use strict';

const { stripAnsi } = require('../gate-failure-contract');
const { getGradeTag } = require('./audit-scoring-engine');
const { makeBar, renderPolyglotTableRows, renderQuantTableRows } = require('./audit-quant-markdown');
const { renderEloc5dMarkdown } = require('./workspace-eloc-rollup');
const TEN_DIM_CONTRACT = require('../ten-dimensions-contract.json');

const SCORE_MAX = 100;
const STATUS_PASS = 'PASS';
const STATUS_BLOCK = 'BLOCK';

const DIMENSION_DEFINITIONS = Object.freeze(
  TEN_DIM_CONTRACT.dimensions.map((d) => ({
    num: String(d.num).padStart(2, ' ') + '.',
    key: d.key,
    name: d.zhName,
    labelEn: `${d.zhName} (${d.enName})`,
    desc: d.shortDesc,
  })),
);

const SUBSYSTEM_DEFINITIONS = Object.freeze([
  { num: 1, name: '工作区物理卫生', key: 'hygiene', note: '全仓零空文件/同构契约' },
  { num: 2, name: '单源规则目录', key: 'rulesCatalog', note: '规则/SSOT一致性' },
  { num: 3, name: 'auto-refactor', key: 'autoRefactor', note: 'CLI静态引擎质量基线' },
  { num: 4, name: 'workspace-timing', key: 'workspaceTiming', note: 'VSCode扩展审查门禁' },
  { num: 5, name: 'WebGames配置架构', key: 'webGames', note: '卡拉尔领域配置审查' },
  { num: 6, name: 'fractal-git', key: 'fractalGit', note: '10子系统/Rust回归套件' },
]);

const PROJECT_COLS = Object.freeze([
  ['autoRefactor', 'auto-refactor'],
  ['fractalGit', 'fractal-git'],
  ['webGames', 'WebGames'],
  ['workspaceTiming', 'workspace-timing'],
]);

function getGradeFromScore(score) {
  return getGradeTag(score).replace('[', '').replace(']', '').trim();
}

function formatScoreCell(val) {
  return typeof val === 'number' && Number.isFinite(val) && val > 0 ? val.toFixed(1) : 'N/A';
}

function renderHeaderMeta(data) {
  const wsHealthStr = Number(data.workspaceHealthScore || 0).toFixed(2);
  const codeQualStr = data.codeQualityScore != null ? Number(data.codeQualityScore).toFixed(2) : null;
  const wsGrade = data.grade || getGradeFromScore(data.workspaceHealthScore);
  return [
    `> **综合健康分**: **${wsHealthStr}** (Grade: **${wsGrade}**)`,
    codeQualStr ? `&nbsp;|&nbsp; **纯代码质量**: **${codeQualStr}**` : '',
    data.autonomyRate != null ? `&nbsp;|&nbsp; **自研率**: **${Number(data.autonomyRate).toFixed(2)}%**` : '',
    data.polyglotIndex != null ? `&nbsp;|&nbsp; **语言均衡**: **${Number(data.polyglotIndex).toFixed(2)}**` : '',
    data.totalDebt != null ? `&nbsp;|&nbsp; **跨项目债务**: **${data.totalDebt} 项**` : '',
  ]
    .filter(Boolean)
    .join(' ');
}

function renderFailureDetailsSection(failures) {
  const lines = ['', '<details>', '<summary>🔍 点击展开失败步骤详细堆栈与涉事文件 (Crash Stacks)</summary>', ''];
  for (const f of failures) {
    lines.push(`#### 📌 [${f.pillarId || 'PILLAR'}] ${f.stepName || f.stepId || '步骤'}`);
    if (f.command) lines.push(`- **执行命令**: \`${f.command}\``);
    if (Array.isArray(f.targetFiles) && f.targetFiles.length > 0) {
      lines.push(`- **涉事文件**: ${f.targetFiles.map((p) => `\`${p}\``).join(', ')}`);
    }
    if (Array.isArray(f.violationRules) && f.violationRules.length > 0) {
      lines.push(`- **触发规则**: ${f.violationRules.map((r) => `\`${r}\``).join(', ')}`);
    }
    if (f.logFilePath) lines.push(`- **原始日志**: \`${f.logFilePath}\``);
    lines.push('```text', stripAnsi(f.errorStackSnippet || f.errorSummary || 'No stack snippet available.'), '```', '');
  }
  lines.push('</details>', '');
  return lines;
}

function renderFailureDiagnostics(data) {
  if (data.status !== STATUS_BLOCK || !Array.isArray(data.failures) || data.failures.length === 0) {
    return [];
  }
  const lines = [
    '### 🚨 门禁阻断与失败诊断分析 (Failure Diagnostics & Actionable Guidance)',
    '',
    `> ⚠️ 当前工作区审查已被阻断，共检出 **${data.failures.length}** 处失败步骤：`,
    '',
    '| 序号 | 失败支柱/步骤 | 退出码 | 关键错误摘要 | 推荐修复动作 | 一键复现与验证命令 |',
    '| :---: | :--- | :---: | :--- | :--- | :--- |',
  ];
  data.failures.forEach((f, idx) => {
    const stepLabel = `\`${f.pillarId || 'UNKNOWN'}\` (${f.stepName || f.stepId || '步骤'})`;
    const summary = stripAnsi(f.errorSummary || '返回非零退出码').replace(/\|/g, '\\|');
    const fix = stripAnsi(f.actionableFix || '查看输出排查').replace(/\|/g, '\\|');
    const cmd = f.verificationCommand ? `\`${stripAnsi(f.verificationCommand).replace(/\|/g, '\\|')}\`` : 'N/A';
    lines.push(`| ${idx + 1} | ${stepLabel} | \`${f.exitCode ?? 1}\` | ${summary} | ${fix} | ${cmd} |`);
  });
  return lines.concat(renderFailureDetailsSection(data.failures));
}

function renderSubsystemsTableRows(data) {
  return SUBSYSTEM_DEFINITIONS.map((s) => {
    const status = data.projects?.[s.key] || (data.status === STATUS_PASS ? STATUS_PASS : STATUS_BLOCK);
    const badge = status === STATUS_PASS ? '🟢 达标' : '🔴 阻断';
    const score = Number(data.projectScores?.[s.key] ?? SCORE_MAX);
    const rawScore = Number(data.rawProjectScores?.[s.key] ?? score);
    const rawNote = rawScore !== score ? ` (原始质量 ${rawScore.toFixed(1)})` : '';
    const note =
      s.key === 'rulesCatalog'
        ? `${Number(data.catalogRuleCount) > 0 ? data.catalogRuleCount : 'N/A'}规则/SSOT`
        : s.note;
    return `| ${s.num} | ${s.name} | ${badge} | ${score.toFixed(1)}${rawNote} | \`[${makeBar(score)}]\` | ${note} |`;
  });
}

function renderDimensionTableRows(dimensions, projectTenDimensions) {
  const hasMatrix = projectTenDimensions && Object.values(projectTenDimensions).some(Boolean);
  if (!hasMatrix) {
    const rows = [
      '| 序号 | 质量维度 | 得分 | 等级 | 进度可视化 | 维度说明 |',
      '| :---: | :--- | :---: | :---: | :--- | :--- |',
    ];
    for (const d of DIMENSION_DEFINITIONS) {
      const parsed = Number(dimensions?.[d.key]);
      const valid = Number.isFinite(parsed) && parsed > 0;
      rows.push(
        `| ${d.num.trim().replace('.', '')} | ${d.labelEn} | ${valid ? parsed.toFixed(1) : 'N/A'} | ${valid ? getGradeTag(parsed) : 'N/A'} | \`[${makeBar(valid ? parsed : 0)}]\` | ${d.desc} |`,
      );
    }
    return rows;
  }

  const rows = [
    '| 序号 | 质量维度 | auto-refactor | fractal-git | WebGames | workspace-timing | **全区加权** | 等级 |',
    '| :---: | :--- | :---: | :---: | :---: | :---: | :---: | :---: |',
  ];
  for (const d of DIMENSION_DEFINITIONS) {
    const num = d.num.trim().replace('.', '');
    const cells = PROJECT_COLS.map(([k]) => formatScoreCell(Number(projectTenDimensions?.[k]?.[d.key])));
    const agg = Number(dimensions?.[d.key]);
    const valid = Number.isFinite(agg) && agg > 0;
    rows.push(`| ${num} | ${d.labelEn} | ${cells.join(' | ')} | ${valid ? `**${agg.toFixed(1)}**` : 'N/A'} | ${valid ? getGradeTag(agg) : 'N/A'} |`);
  }
  return rows;
}

function renderFreshnessAndDebtRows(data) {
  if (!data.freshness && !data.debtSummary) return [];
  const rows = [
    '',
    '### 🕒 子项目报告新鲜度与跨项目技术债分布',
    '',
    '| 子项目 | 报告数据源 | 时效状态 | Error / Warn / Info | 待偿项总计 |',
    '| :--- | :--- | :---: | :---: | :---: |',
  ];
  for (const [key, label] of PROJECT_COLS) {
    const f = data.freshness?.[key];
    const badge = !f || !f.exists ? '🔴 缺失' : f.isStale ? `🟡 陈旧(${f.ageMinutes}m)` : `🟢 实时(${f.ageMinutes}m)`;
    const src = f?.source ? `\`${f.source}\`` : 'N/A';
    rows.push(`| \`${label}\` | ${src} | ${badge} | - | ${data.debtSummary?.byProject?.[key] ?? 0} |`);
  }
  if (data.debtSummary?.bySeverity) {
    const s = data.debtSummary.bySeverity;
    rows.push(
      `| **全区汇总** | 四项目聚合 | 修复估算 ${data.debtSummary.totalRemediationMinutes ?? 0}m | ${s.error} / ${s.warning} / ${s.info} | **${data.debtSummary.total}** |`,
    );
  }
  return rows;
}

/**
 * Renders the complete unified workspace audit Markdown dashboard (`audit-latest.md`).
 *
 * @param {object} data - Normalized audit payload.
 * @returns {string} GitHub-flavored Markdown string with single LF EOF newline.
 */
function renderMarkdownDashboard(data) {
  const globalBadge = data.status === STATUS_PASS ? '🟢 全域质量达标' : '🔴 存在违规异常';
  const dimHeader =
    data.projectTenDimensions && Object.values(data.projectTenDimensions).some(Boolean)
      ? '### 🎯 全工作区跨项目加权十维工程质量全景矩阵'
      : '### 🎯 全工作区十维工程质量全景指数';
  const lines = [
    '# 🌐 全工作区跨项目统一审查与十维质量全景看板',
    '',
    renderHeaderMeta(data),
    '',
    `> **记录时间**: ${data.recordedAt} &nbsp;|&nbsp; **Git Revision**: \`${data.gitRevision}\` &nbsp;|&nbsp; **模式**: ${data.fastMode ? 'Fast' : 'Full'} &nbsp;|&nbsp; **耗时**: ${data.elapsedSeconds}s &nbsp;|&nbsp; **状态**: ${globalBadge}`,
    '',
    ...renderFailureDiagnostics(data),
    '### 📊 全工作区六大核心子系统基石得分',
    '',
    '| 序号 | 核心子系统 | 判定结果 | 归一化得分 | 进度可视化 | 覆盖说明 |',
    '| :---: | :--- | :---: | :---: | :--- | :--- |',
    ...renderSubsystemsTableRows(data),
    ...renderPolyglotTableRows(data.polyglotBreakdown),
    '',
    dimHeader,
    '',
    ...(data.tenDimensions && typeof data.tenDimensions === 'object'
      ? renderDimensionTableRows(data.tenDimensions, data.projectTenDimensions)
      : ['> ⚠️ [离线基线快照未就绪 - 优雅降级模式]']),
    ...renderFreshnessAndDebtRows(data),
    ...renderQuantTableRows(data.quant),
    ...renderEloc5dMarkdown(data.eloc5dSummary),
    '',
  ];
  return lines.join('\n') + '\n';
}

module.exports = Object.freeze({
  DIMENSION_DEFINITIONS,
  SUBSYSTEM_DEFINITIONS,
  getGradeFromScore,
  renderMarkdownDashboard,
});
