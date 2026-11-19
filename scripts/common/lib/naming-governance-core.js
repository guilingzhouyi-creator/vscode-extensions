/**
 * Module: Governance Guard — Single-Source Naming Contract & Baseline Ratchet Core
 * File Path: scripts/common/lib/naming-governance-core.js
 * Architecture Role: Authoritative naming contract loader, file case-style validator with
 *   grow-only baseline ratchet, PowerShell Verb-Noun / Bash snake_case function auditor,
 *   and workspace-wide naming gate runner.
 * Dependencies & Triggers: Consumes `./naming-contract.json`, `./naming-baseline.json`,
 *   and `../git-env`; consumed by fast-staged-nomenclature, fast-staged-checks,
 *   run-workspace-guards (`naming` group), and test-gate-guards.
 * Responsibilities:
 *   1. Validate staged and tracked file basenames against kebab-case / snake_case contracts;
 *   2. Audit PowerShell `Get-Verb` Verb-Noun and Bash top-level snake_case function names;
 *   3. Enforce the shrink-only legacy baseline ratchet via `auditWorkspaceNaming`;
 *   4. Provide deterministic positive/negative `runSelfProbes` self-verification.
 * Exit Semantics & Design Rationale: Exits 0 when workspace naming and self-probes pass,
 *   1 on any violation or failed self-probe; pure library exports never mutate process exit.
 */
'use strict';

const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');
const { getSafeGitEnv } = require('../git-env');
const RAW_CONTRACT = require('./naming-contract.json');
const RAW_BASELINE = require('./naming-baseline.json');

const REPO_ROOT = path.resolve(__dirname, '../../..');
const NAMING_CONTRACT = Object.freeze({
  ...RAW_CONTRACT,
  files: Object.freeze({ ...RAW_CONTRACT.files }),
  functions: Object.freeze({ ...RAW_CONTRACT.functions }),
});
const NAMING_BASELINE = Object.freeze({
  ...RAW_BASELINE,
  legacyNonKebabFiles: Object.freeze([...(RAW_BASELINE.legacyNonKebabFiles || [])]),
});

const KEBAB_EXTS = new Set(NAMING_CONTRACT.files.kebabExtensions);
const SNAKE_EXTS = new Set(NAMING_CONTRACT.files.snakeExtensions);
const EXEMPT_BASENAMES = new Set(NAMING_CONTRACT.files.exemptBasenames);
const BASELINE_FILES = new Set(NAMING_BASELINE.legacyNonKebabFiles);
const APPROVED_PS_VERBS = new Set(NAMING_CONTRACT.functions.approvedPowerShellVerbs);

const SKIP_PATH_RE = /(?:^|\/)(?:fixtures|testdata|__mocks__|archive|归档库|docs|node_modules|dist|out|target)\//i;
const MULTI_SUFFIX_RE = /(?:\.(?:test|spec|config|bench|stories|e2e|integration|unit|generated))+$/i;
const KEBAB_STEM_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const SNAKE_STEM_RE = /^[a-z0-9]+(?:_[a-z0-9]+)*$/;
const PS_FN_DEF_RE = /^\s*function\s+([A-Za-z0-9_:-]+)/;
const PS_VERB_NOUN_RE = /^[A-Z][a-z]+-[A-Z][A-Za-z0-9]+$/;
const SH_FN_DEF_RE = /^(?:function\s+([A-Za-z_][A-Za-z0-9_-]*)(?:\s*\(\s*\))?|([A-Za-z_][A-Za-z0-9_-]*)\s*\(\s*\))/;
const SH_SNAKE_FN_RE = /^_?[a-z][a-z0-9]*(?:_[a-z0-9]+)*$/;

/**
 * Validates file basename case style (`kebab-case` or `snake_case`) against the SSOT contract.
 *
 * @param {string} relPath - Repo-relative file path.
 * @param {{ ignoreBaseline?: boolean }} [options] - Optional validation flags.
 * @returns {object|null} Violation descriptor or null when compliant/exempt.
 */
function validateFileCaseStyle(relPath, options = {}) {
  const norm = String(relPath || '').replace(/\\/g, '/').replace(/^\.\//, '');
  if (!norm || SKIP_PATH_RE.test(norm) || /\.d\.ts$/i.test(norm)) return null;
  const baseName = path.posix.basename(norm);
  if (baseName.startsWith('.')) return null;
  const ext = path.posix.extname(baseName).toLowerCase();
  if (norm.startsWith('WebGames/scripts/js/') && ext === '.mjs') return null;
  const isKebab = KEBAB_EXTS.has(ext);
  const isSnake = SNAKE_EXTS.has(ext);
  if (!isKebab && !isSnake) return null;

  const rawStem = baseName.slice(0, baseName.length - ext.length);
  const stem = rawStem.replace(MULTI_SUFFIX_RE, '');
  if (EXEMPT_BASENAMES.has(stem.toLowerCase())) return null;
  if (options.ignoreBaseline !== true && BASELINE_FILES.has(norm)) return null;

  const valid = isKebab ? KEBAB_STEM_RE.test(stem) : SNAKE_STEM_RE.test(stem);
  if (valid) return null;
  const expected = isKebab ? 'kebab-case' : 'snake_case';
  return {
    ruleId: 'HYG-NAM-001',
    file: norm,
    actual: baseName,
    expected,
    message: `文件名不符合 ${expected} 命名契约: ${norm}`,
    actionableFix: `将文件重命名为规范的 ${expected}（禁止新增历史驼峰命名文件）`,
  };
}

/**
 * Audits PowerShell script function declarations for PascalCase `Verb-Noun` and approved `Get-Verb`.
 *
 * @param {string} relPath - Repo-relative PowerShell script path.
 * @param {string} content - Script source text.
 * @returns {Array<object>} Detected `PS-VERB-001` violations.
 */
function auditPowerShellFunctionNames(relPath, content) {
  const norm = String(relPath || '').replace(/\\/g, '/');
  if (path.posix.basename(norm).toLowerCase() === 'linux-parity.ps1') return [];
  const violations = [];
  const lines = String(content || '').split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const match = PS_FN_DEF_RE.exec(lines[i]);
    if (!match) continue;
    const name = match[1];
    const verb = name.split('-')[0];
    if (PS_VERB_NOUN_RE.test(name) && APPROVED_PS_VERBS.has(verb)) continue;
    violations.push({
      ruleId: 'PS-VERB-001',
      severity: 'BLOCK',
      file: norm,
      line: i + 1,
      actual: name,
      expected: 'Verb-Noun (approved PowerShell Get-Verb)',
      message: `PowerShell 函数 '${name}' 不符合 Verb-Noun 或未使用官方动词: ${norm}:${i + 1}`,
      actionableFix: '使用官方 Get-Verb 动词并采用 PascalCase Verb-Noun 命名（如 Get-GateStatus）',
    });
  }
  return violations;
}

/**
 * Audits top-level Bash function definitions for `snake_case` naming compliance.
 *
 * @param {string} relPath - Repo-relative shell script path.
 * @param {string} content - Script source text.
 * @returns {Array<object>} Detected `HYG-NAM-001` violations.
 */
function auditBashFunctionNames(relPath, content) {
  const norm = String(relPath || '').replace(/\\/g, '/');
  const violations = [];
  const lines = String(content || '').split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    const match = SH_FN_DEF_RE.exec(lines[i]);
    if (!match) continue;
    const name = match[1] || match[2];
    if (SH_SNAKE_FN_RE.test(name)) continue;
    violations.push({
      ruleId: 'HYG-NAM-001',
      severity: 'BLOCK',
      file: norm,
      line: i + 1,
      actual: name,
      expected: 'snake_case',
      message: `Bash 顶层函数 '${name}' 不符合 snake_case 规范: ${norm}:${i + 1}`,
      actionableFix: '将 Bash 函数名修改为小写下划线 snake_case（允许前导 _）',
    });
  }
  return violations;
}

/**
 * Scans all tracked non-fixture/non-archive code files for file and shell-function naming violations.
 *
 * @param {string} [repoRoot] - Repository root directory.
 * @returns {{ ok: boolean, scannedFiles: number, fileViolations: Array<object>, ps1Violations: Array<object>, shViolations: Array<object> }}
 */
function auditWorkspaceNaming(repoRoot = REPO_ROOT) {
  const raw = execFileSync('git', ['ls-files'], {
    cwd: repoRoot,
    env: getSafeGitEnv(repoRoot),
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
  const files = raw.split(/\r?\n/).filter(Boolean);
  const fileViolations = [];
  const ps1Violations = [];
  const shViolations = [];
  let scannedFiles = 0;

  for (const rel of files) {
    const fullPath = path.join(repoRoot, rel);
    if (!fs.existsSync(fullPath)) continue;
    scannedFiles += 1;
    const caseErr = validateFileCaseStyle(rel);
    if (caseErr) fileViolations.push(caseErr);
    if (rel.endsWith('.ps1')) {
      ps1Violations.push(...auditPowerShellFunctionNames(rel, fs.readFileSync(fullPath, 'utf8')));
    } else if (rel.endsWith('.sh')) {
      shViolations.push(...auditBashFunctionNames(rel, fs.readFileSync(fullPath, 'utf8')));
    }
  }
  const ok = fileViolations.length === 0 && ps1Violations.length === 0 && shViolations.length === 0;
  return { ok, scannedFiles, fileViolations, ps1Violations, shViolations };
}

/**
 * Runs positive and negative self-probes proving every naming detector catches its defect class.
 *
 * @returns {string[]} Error messages for any probe that failed (empty array when all pass).
 */
function runSelfProbes() {
  const probes = [
    ['kebab-ts-pass', () => validateFileCaseStyle('scripts/common/foo-bar.ts') === null],
    ['kebab-ts-fail', () => validateFileCaseStyle('scripts/common/fooBar.ts')?.ruleId === 'HYG-NAM-001'],
    ['snake-rs-pass', () => validateFileCaseStyle('crates/foo_bar.rs') === null],
    ['snake-rs-fail', () => validateFileCaseStyle('crates/fooBar.rs')?.ruleId === 'HYG-NAM-001'],
    ['ps1-verb-pass', () => auditPowerShellFunctionNames('scripts/ps1/demo.ps1', 'function Get-GateStatus {}').length === 0],
    ['ps1-unapproved-verb', () => auditPowerShellFunctionNames('scripts/ps1/demo.ps1', 'function Make-Thing {}')[0]?.ruleId === 'PS-VERB-001'],
    ['ps1-non-verb-noun', () => auditPowerShellFunctionNames('scripts/ps1/demo.ps1', 'function bad_ps_fn {}')[0]?.ruleId === 'PS-VERB-001'],
    ['sh-snake-pass', () => auditBashFunctionNames('scripts/sh/demo.sh', 'good_snake_fn() {\n  echo ok\n}').length === 0],
    ['sh-camel-fail', () => auditBashFunctionNames('scripts/sh/demo.sh', 'badCamelCase() {\n  echo ok\n}')[0]?.ruleId === 'HYG-NAM-001'],
  ];
  return probes.filter(([, fn]) => !fn()).map(([id]) => `probe failed: ${id}`);
}

if (require.main === module) {
  const isJson = process.argv.includes('--json');
  const probeErrors = runSelfProbes();
  const audit = auditWorkspaceNaming(REPO_ROOT);
  const ok = audit.ok && probeErrors.length === 0;
  if (isJson) {
    console.log(JSON.stringify({ ok, probeErrors, ...audit }, null, 2));
  } else if (ok) {
    console.log(`✔ PASS  命名单源契约与基线棘轮检查通过 (已扫描 ${audit.scannedFiles} 份受控文件，0 违规)`);
  } else {
    for (const err of probeErrors) console.error(`✖ BLOCK  [SELF-PROBE] ${err}`);
    for (const v of [...audit.fileViolations, ...audit.ps1Violations, ...audit.shViolations].slice(0, 30)) {
      console.error(`✖ BLOCK  [${v.ruleId}] ${v.message}`);
    }
  }
  process.exit(ok ? 0 : 1);
}

module.exports = Object.freeze({
  NAMING_CONTRACT,
  NAMING_BASELINE,
  validateFileCaseStyle,
  auditPowerShellFunctionNames,
  auditBashFunctionNames,
  auditWorkspaceNaming,
  runSelfProbes,
});
