/**
 * Module: Tooling — Structured Audit Step Failure Parser
 * File Path: scripts/common/lib/audit-failure-parser.js
 * Architecture Role: Extracts high-signal failure summaries, affected file paths, and violated rule
 *   IDs from JSON step outputs (`validate-physical-hygiene`, subproject reports) and stderr logs.
 * Dependencies & Triggers: Consumes Node.js `fs`, `path`, `./fs-json-utils`; invoked via CLI by
 *   `gate-failure-collector.ps1` and directly by Node audit orchestration scripts.
 * Responsibilities:
 *   1. Parse physical hygiene JSON payloads into top violating files and rule IDs.
 *   2. Parse subproject JSON reports (`workspace-timing`, `fractal-git`, `WebGames`) on failure.
 *   3. Provide bounded log-tail extraction stripping bare JSON brace noise for text fallbacks.
 * Exit Semantics & Design Rationale: Exits 0 emitting compact JSON diagnostics; degrades safely to
 *   text-tail analysis when structured reports are unavailable or partially written.
 */
'use strict';

const fs = require('fs');
const path = require('path');
const { readJsonSafe } = require('./fs-json-utils');

const MAX_TARGET_FILES = 10;
const MAX_RULE_IDS = 12;
const MAX_STACK_LINES = 30;
const RULE_ID_RE = /\b[A-Z]{2,5}-[A-Z0-9]{2,5}-\d{3}\b/g;

function pushUnique(set, items, limit) {
  for (const item of items) {
    if (set.size >= limit) break;
    if (typeof item === 'string' && item.trim().length > 0) {
      set.add(item.trim());
    }
  }
}

function tryParseJsonText(rawText) {
  if (!rawText || typeof rawText !== 'string') return null;
  const trimmed = rawText.trim();
  const startIdx = trimmed.indexOf('{');
  const endIdx = trimmed.lastIndexOf('}');
  if (startIdx === -1 || endIdx <= startIdx) return null;
  try {
    return JSON.parse(trimmed.slice(startIdx, endIdx + 1));
  } catch {
    return null;
  }
}

function parsePhysicalHygieneLog(rawText) {
  const parsed = tryParseJsonText(rawText);
  if (!parsed || !parsed.violations || typeof parsed.violations !== 'object') return null;
  const targetFiles = new Set();
  const ruleIds = new Set();
  let total = 0;

  for (const entries of Object.values(parsed.violations)) {
    if (!Array.isArray(entries)) continue;
    total += entries.length;
    for (const entry of entries) {
      if (!entry || typeof entry !== 'object') continue;
      if (entry.path) pushUnique(targetFiles, [entry.path], MAX_TARGET_FILES);
      if (entry.ruleId) pushUnique(ruleIds, [entry.ruleId], MAX_RULE_IDS);
    }
  }

  const ruleText = [...ruleIds].join(', ') || 'HYG-*';
  return {
    errorSummary: `物理卫生发现 ${total || Number(parsed.totalViolations || 0)} 项违规 (${ruleText})`,
    targetFiles: [...targetFiles],
    violationRules: [...ruleIds],
    stackSnippet: [...targetFiles]
      .slice(0, MAX_TARGET_FILES)
      .map((p) => `- ${p}`)
      .join('\n') || 'Physical hygiene reported violations.',
  };
}

function parseWorkspaceTimingReport(repoRoot) {
  const reportPath = path.join(repoRoot, 'workspace-timing', 'reports', 'review', 'report-latest.json');
  const report = readJsonSafe(reportPath);
  if (!report || !Array.isArray(report.results)) return null;

  const failedCheckers = [];
  const targetFiles = new Set();
  const ruleIds = new Set();
  for (const res of report.results) {
    if (!res || res.status === 'PASS') continue;
    failedCheckers.push(`${res.checker || 'checker'}(${res.status}:${res.findings?.length ?? 0})`);
    for (const f of res.findings || []) {
      if (f?.file) pushUnique(targetFiles, [`workspace-timing/${f.file}`], MAX_TARGET_FILES);
      if (f?.ruleId) pushUnique(ruleIds, [f.ruleId], MAX_RULE_IDS);
    }
  }
  if (failedCheckers.length === 0) return null;

  return {
    errorSummary: `workspace-timing 阻断: ${failedCheckers.join(', ')}`,
    targetFiles: [...targetFiles],
    violationRules: [...ruleIds],
  };
}

function parseSubprojectAuditReport(repoRoot, relPath, prefix) {
  const report = readJsonSafe(path.join(repoRoot, relPath));
  if (!report) return null;
  const targetFiles = new Set();
  const ruleIds = new Set();
  const violations = Array.isArray(report.violations) ? report.violations : [];
  for (const item of violations) {
    const text = typeof item === 'string' ? item : JSON.stringify(item);
    const rules = text.match(RULE_ID_RE) || [];
    pushUnique(ruleIds, rules, MAX_RULE_IDS);
    if (item && typeof item === 'object' && item.file) {
      pushUnique(targetFiles, [`${prefix}/${item.file}`], MAX_TARGET_FILES);
    }
  }
  if (violations.length === 0) return null;
  return {
    errorSummary: `${prefix} 审查阻断 (${violations.length} 项): ${String(violations[0]).slice(0, 140)}`,
    targetFiles: [...targetFiles],
    violationRules: [...ruleIds],
  };
}

function extractTextDiagnostics(rawText, exitCode) {
  const rawLines = rawText ? rawText.split(/\r?\n/) : [];
  const nonEmpty = rawLines.filter((line) => line.trim().length > 0);
  const meaningful = nonEmpty.filter((line) => {
    const t = line.trim();
    return !/^[\{\}\[\],]+$/.test(t) && !/^"[^"]+":\s*\[\],?$/.test(t) && !/^Node\.js v\d+/.test(t);
  });
  const diagnosticLines = meaningful.filter((line) =>
    /(?:^|[ \t])(?:✖|❌|AssertionError|Error:|FAIL|FAILED|BLOCK\b|mismatch)/.test(line),
  );

  const errorSummary =
    diagnosticLines.at(-1)?.trim() ||
    meaningful.at(-1)?.trim() ||
    nonEmpty.at(-1)?.trim() ||
    `命令执行返回非零退出码 (${exitCode})`;

  const ruleIds = new Set();
  for (const line of meaningful) {
    const matches = line.match(RULE_ID_RE);
    if (matches) pushUnique(ruleIds, matches, MAX_RULE_IDS);
  }

  return {
    errorSummary,
    targetFiles: [],
    violationRules: [...ruleIds],
    stackSnippet: nonEmpty.slice(-MAX_STACK_LINES).join('\n'),
  };
}

/**
 * Extracts structured failure summary, target files, and rule IDs for one failing audit step.
 *
 * @param {object} options - Step metadata (`stepId`, `logFile`, `repoRoot`, `exitCode`).
 * @returns {{ errorSummary: string, targetFiles: string[], violationRules: string[], stackSnippet: string }}
 */
function parseStepFailure(options) {
  const { stepId, logFile, repoRoot, exitCode = 1 } = options || {};
  let rawText = '';
  if (logFile && fs.existsSync(logFile)) {
    try {
      rawText = fs.readFileSync(logFile, 'utf8');
    } catch {
      rawText = '';
    }
  }

  const textFallback = extractTextDiagnostics(rawText, exitCode);
  if (stepId === 'physical-hygiene') {
    const hyg = parsePhysicalHygieneLog(rawText);
    if (hyg) return hyg;
  }
  if (stepId === 'workspace-timing-review' && repoRoot) {
    const wt = parseWorkspaceTimingReport(repoRoot);
    if (wt) return { ...textFallback, ...wt };
  }
  if (stepId === 'fractal-git-taxis' && repoRoot) {
    const fg = parseSubprojectAuditReport(repoRoot, 'fractal-git/reports/audit-latest.json', 'fractal-git');
    if (fg) return { ...textFallback, ...fg };
  }
  if (stepId === 'webgames-domain-audit' && repoRoot) {
    const wg = parseSubprojectAuditReport(repoRoot, 'WebGames/reports/audit-latest.json', 'WebGames');
    if (wg) return { ...textFallback, ...wg };
  }
  return textFallback;
}

if (require.main === module) {
  const args = process.argv.slice(2);
  const readFlag = (name) => {
    const idx = args.indexOf(name);
    return idx !== -1 && args[idx + 1] ? args[idx + 1] : '';
  };
  const result = parseStepFailure({
    stepId: readFlag('--step'),
    logFile: readFlag('--log'),
    repoRoot: readFlag('--root'),
    exitCode: Number(readFlag('--exit-code') || 1) || 1,
  });
  process.stdout.write(JSON.stringify(result) + '\n');
}

module.exports = Object.freeze({ parseStepFailure });
