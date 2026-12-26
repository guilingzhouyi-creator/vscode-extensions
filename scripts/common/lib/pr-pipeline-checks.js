/**
 * Module: Pull Request Pipeline Pure Rules & MITNC-1.0 Guard
 * File Path: scripts/common/lib/pr-pipeline-checks.js
 * Architecture Role: Side-effect-light rule library consumed by
 *   `scripts/common/pr-pipeline.js` for PR routing, title/body validation,
 *   `MITNC-1.0` compliance audits, label derivation, and digest rendering.
 * Dependencies & Triggers: Node.js built-ins + `./branch-taxonomy.js`.
 * Responsibilities:
 *   1. Classify `local_main` vs `pull_request` using diff size and risk triggers;
 *   2. Validate PR title, `FGT-TOP-001` branch, required headings, and breaking parity;
 *   3. Audit root `LICENSE`, `package.json`, and `Cargo.toml` `license-file` paths;
 *   4. Derive allowlisted governance/size labels and render dual-surface Markdown.
 * Exit Semantics & Design Rationale: Pure exports returning `{ ok, errors }`
 *   objects; deterministic and zero-mutation for CI and local selftests.
 */

'use strict';

const fs = require('fs');
const path = require('path');
const { validateBranchName } = require('./branch-taxonomy');

const PR_DIGEST_SCHEMA = 'vscode-ext.pr_digest.v1';
const PR_MARKER = '<!-- vscode-ext-pr-review-bot -->';
const MAX_HEADER_LEN = 88;
const ALLOWED_TYPES = Object.freeze(['feat', 'fix', 'perf', 'security', 'refactor', 'docs', 'style', 'test', 'build', 'ci', 'chore']);
const REQUIRED_HEADINGS = Object.freeze(['## Summary', '## Scope', '## Safety & Contracts', '## Verification Gate']);
const HEADER_RE = /^([a-z]+)\(([a-zA-Z0-9_.,/ -]+)\)(!)?:\s+(\S.{4,})$/;
const PLACEHOLDER_RE = /<!--\s*Replace this comment|<migration steps>|\bTODO_FILL\b/i;
const HIGH_RISK_PREFIXES = Object.freeze(['.github/', '.githooks/', 'LICENSE', 'scripts/common/pr-pipeline.js', 'scripts/common/lib/pr-pipeline-checks.js', 'scripts/common/gate-receipts.js', 'scripts/common/validate-destructive-ops.js']);
const EXPECTED_NPM_MANIFESTS = Object.freeze(['package.json', 'auto-refactor/package.json', 'fractal-git/package.json', 'workspace-timing/package.json']);
const DOMAIN_PREFIX_MAP = Object.freeze([['auto-refactor/', 'auto-refactor'], ['workspace-timing/', 'workspace-timing'], ['WebGames/', 'webgames'], ['fractal-git/', 'fractal-git']]);
const TYPE_LABEL_MAP = Object.freeze([[/^feat\b/, 'enhancement'], [/^fix\b/, 'bug'], [/^perf\b/, 'performance'], [/^refactor\b/, 'refactor'], [/^docs\b/, 'documentation']]);

function classifySizeLabel(churn) {
  if (churn <= 25) return 'size/XS';
  if (churn <= 100) return 'size/S';
  if (churn <= 350) return 'size/M';
  if (churn <= 1000) return 'size/L';
  return 'size/XL';
}

function addUnique(list, item) {
  if (!list.includes(item)) list.push(item);
}

function matchDomain(filePath) {
  for (const [prefix, domain] of DOMAIN_PREFIX_MAP) {
    if (filePath.startsWith(prefix)) return domain;
  }
  return null;
}

function computeRoute(files, churn, title = '') {
  const triggers = [];
  const domains = new Set();
  for (const f of files) {
    const domain = matchDomain(f);
    if (domain) domains.add(domain);
    if (HIGH_RISK_PREFIXES.some((p) => f === p || f.startsWith(p))) addUnique(triggers, 'gate_or_security');
    if (f.endsWith('Cargo.lock') || f.endsWith('package-lock.json')) addUnique(triggers, 'lockfile_change');
  }
  if (files.length > 5) triggers.push('files_exceeded');
  if (churn > 250) triggers.push('churn_exceeded');
  if (domains.size > 2) triggers.push('cross_domain');
  if (/^[a-z]+\([^)]+\)!:/.test(title)) triggers.push('breaking_change');
  return { track: triggers.length > 0 ? 'pull_request' : 'local_main', triggers, domains: [...domains], fileCount: files.length, churn };
}

function sectionSlice(body, heading) {
  const lines = body.split(/\r?\n/);
  const start = lines.findIndex((l) => l.trim() === heading);
  if (start < 0) return null;
  let end = lines.length;
  for (let i = start + 1; i < lines.length; i++) {
    if (/^##\s+/.test(lines[i])) {
      end = i;
      break;
    }
  }
  return lines.slice(start + 1, end).join('\n');
}

function validatePrTitle(rawTitle, errors) {
  const title = rawTitle.trim();
  if (!title) {
    errors.push('PR title is required.');
    return false;
  }
  if (title.length > MAX_HEADER_LEN) {
    errors.push(`PR title length ${title.length} exceeds ${MAX_HEADER_LEN}.`);
  }
  if (title.endsWith('.')) errors.push('PR title must not end with a period.');
  const match = HEADER_RE.exec(title);
  if (!match) {
    errors.push('PR title must match <type>(<scope>)[!]: <subject>.');
    return false;
  }
  if (!ALLOWED_TYPES.includes(match[1])) {
    errors.push(`Disallowed PR type '${match[1]}'.`);
  }
  return Boolean(match[3]);
}

function validatePrBodySections(body, errors) {
  if (PLACEHOLDER_RE.test(body)) errors.push('PR body contains unreplaced template placeholder.');
  if (/file:\/\/\//i.test(body)) errors.push('PR body must not contain local file URIs.');
  for (const h of REQUIRED_HEADINGS) {
    if (sectionSlice(body, h) === null) errors.push(`Missing required heading '${h}'.`);
  }
  const scopeText = sectionSlice(body, '## Scope') || '';
  if (!/^\s*-\s+\[[xX]\]\s+/m.test(scopeText)) {
    errors.push('At least one checkbox must be checked under "## Scope".');
  }
  const verifyText = sectionSlice(body, '## Verification Gate') || '';
  const hasVerify = /^\s*-\s+\[[xX]\]\s+/m.test(verifyText)
    || /\b(PASS|FAIL|SKIPPED|BLOCKED|NOT RUN)\b/.test(verifyText);
  if (!hasVerify) {
    errors.push('Check an item or record explicit result status under "## Verification Gate".');
  }
}

function lintPrInput({ title = '', body = '', headBranch = '' }) {
  const errors = [];
  const breakingTitle = validatePrTitle(title, errors);
  if (headBranch) {
    const parsed = validateBranchName(headBranch);
    if (!parsed.valid) errors.push(`Branch '${headBranch}' violates FGT-TOP-001: ${parsed.error}`);
  }
  validatePrBodySections(body, errors);
  const hasBreakingTrailer = /^BREAKING CHANGE:\s+\S+/m.test(body);
  if (breakingTitle !== hasBreakingTrailer) {
    errors.push('Header "!" marker and "BREAKING CHANGE:" trailer must match strictly.');
  }
  return { ok: errors.length === 0, errors, breaking: breakingTitle };
}

function findCargoManifests(rootDir, relDir = '', depth = 0, out = []) {
  if (depth > 4) return out;
  const full = path.join(rootDir, relDir);
  let entries = [];
  try {
    entries = fs.readdirSync(full, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const e of entries) {
    if (e.name === 'node_modules' || e.name === 'target' || e.name === '.git') continue;
    const childRel = relDir ? `${relDir}/${e.name}` : e.name;
    if (e.isDirectory()) findCargoManifests(rootDir, childRel, depth + 1, out);
    else if (e.name === 'Cargo.toml') out.push(childRel);
  }
  return out;
}

function checkCargoLicense(rootDir, rootLic, rel) {
  const manifestPath = path.join(rootDir, rel);
  const text = fs.readFileSync(manifestPath, 'utf8');
  if (!/^\[package\]/m.test(text)) return null;
  let targetFile = manifestPath;
  let m = /^\s*license-file\s*=\s*"([^"]+)"/m.exec(text);
  if (!m && /^\s*license-file\.workspace\s*=\s*true\b/m.test(text)) {
    const wsPath = path.resolve(path.dirname(manifestPath), '..', 'Cargo.toml');
    if (fs.existsSync(wsPath)) {
      const wsText = fs.readFileSync(wsPath, 'utf8');
      m = /^\s*license-file\s*=\s*"([^"]+)"/m.exec(wsText);
      targetFile = wsPath;
    }
  }
  if (!m) return `${rel}: missing license-file pointing to root LICENSE.`;
  const resolved = path.resolve(path.dirname(targetFile), m[1]);
  return resolved === path.resolve(rootLic) ? null : `${rel}: license-file resolves to ${m[1]}, expected root LICENSE.`;
}

function checkMitncCompliance(rootDir) {
  const errors = [];
  const rootLic = path.join(rootDir, 'LICENSE');
  if (!fs.existsSync(rootLic)) {
    errors.push('Missing root LICENSE file.');
  } else {
    const licText = fs.readFileSync(rootLic, 'utf8');
    if (!licText.includes('MITNC-1.0') && !licText.includes('NO CLAUDE')) {
      errors.push('Root LICENSE does not appear to be MITNC-1.0.');
    }
  }
  for (const rel of EXPECTED_NPM_MANIFESTS) {
    const full = path.join(rootDir, rel);
    if (!fs.existsSync(full)) continue;
    const pkg = JSON.parse(fs.readFileSync(full, 'utf8'));
    if (pkg.license !== 'SEE LICENSE IN LICENSE') {
      errors.push(`${rel}: expected license "SEE LICENSE IN LICENSE", got "${pkg.license || ''}".`);
    }
  }
  for (const rel of findCargoManifests(rootDir)) {
    const err = checkCargoLicense(rootDir, rootLic, rel);
    if (err) errors.push(err);
  }
  return { ok: errors.length === 0, errors };
}

function deriveLabels(route, title, mitncOk) {
  const labels = new Set([classifySizeLabel(route.churn)]);
  for (const d of route.domains) labels.add(`area: ${d}`);
  if (route.triggers.includes('gate_or_security')) labels.add('gate-touched');
  if (route.triggers.includes('breaking_change')) labels.add('breaking-change');
  if (route.triggers.includes('lockfile_change')) labels.add('dependencies');
  for (const [re, label] of TYPE_LABEL_MAP) {
    if (re.test(title)) labels.add(label);
  }
  if (!mitncOk) labels.add('harm-stop');
  return [...labels].sort();
}

function renderDigestMarkdown(digest) {
  const lines = [
    PR_MARKER, `### PR Review Digest — #${digest.pr}`, '',
    '| Field | Value |', '| :--- | :--- |',
    `| Head SHA | \`${digest.headSha.slice(0, 12)}\` |`,
    `| Route | \`${digest.route.track}\` (${digest.route.fileCount} files, +${digest.added}/-${digest.deleted}) |`,
    `| Lint | ${digest.lint.ok ? 'PASS' : 'BLOCK'} |`,
    `| MITNC-1.0 | ${digest.mitnc.ok ? 'PASS' : 'BLOCK'} |`,
    `| Triggers | ${digest.route.triggers.length ? digest.route.triggers.join(', ') : 'none'} |`, '',
  ];
  const allErrors = [...digest.lint.errors, ...digest.mitnc.errors];
  if (allErrors.length > 0) {
    lines.push('#### Blockers');
    for (const err of allErrors) lines.push(`- ${err}`);
    lines.push('');
  }
  lines.push('<details><summary>Agent Digest JSON</summary>', '', '```json', JSON.stringify(digest, null, 2), '```', '</details>');
  return `${lines.join('\n')}\n`;
}

module.exports = {
  PR_DIGEST_SCHEMA,
  classifySizeLabel,
  computeRoute,
  lintPrInput,
  checkMitncCompliance,
  deriveLabels,
  renderDigestMarkdown,
};
