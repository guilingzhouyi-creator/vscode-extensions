/**
 * Module: Systematic Pull Request Pipeline CLI
 * File Path: scripts/common/pr-pipeline.js
 * Architecture Role: Thin CLI entrypoint backing local PR routing, CI PR
 *   linting, dual-surface review digests, MITNC-1.0 checks, and head-SHA-locked
 *   squash merges (delegating pure rules to `./lib/pr-pipeline-checks.js`).
 * Dependencies & Triggers: Node.js built-ins + `./lib/pr-pipeline-checks.js`.
 * Responsibilities:
 *   1. Parse CLI flags and invoke Git / `gh` with stripped `GIT_*` hook vars;
 *   2. Emit structured JSON verdicts for `route`, `lint-pr`, `mitnc-check`, `merge-pr`;
 *   3. Persist `pr-digest.json` and `pr-digest.md` read-only artifacts;
 *   4. Provide deterministic zero-network `selftest` verification.
 * Exit Semantics & Design Rationale: 0 = pass/dry-run ok, 1 = gate violation or
 *   command failure, 2 = invalid usage.
 */

'use strict';

const fs = require('fs');
const path = require('path');
const { spawnSync } = require('child_process');
const {
  PR_DIGEST_SCHEMA,
  computeRoute,
  lintPrInput,
  checkMitncCompliance,
  deriveLabels,
  renderDigestMarkdown,
} = require('./lib/pr-pipeline-checks');

const REPO_ROOT = path.resolve(__dirname, '../..');
const GIT_SCRUB_KEYS = Object.freeze([
  'GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE', 'GIT_COMMON_DIR',
  'GIT_OBJECT_DIRECTORY', 'GIT_ALTERNATE_OBJECT_DIRECTORIES', 'GIT_PREFIX', 'GIT_QUARANTINE_PATH',
]);

function runCmd(bin, args, cwd = REPO_ROOT) {
  const env = { ...process.env };
  for (const k of GIT_SCRUB_KEYS) delete env[k];
  return spawnSync(bin, args, { cwd, encoding: 'utf8', windowsHide: true, env });
}

function parseFlags(argv) {
  const opts = {};
  for (let i = 0; i < argv.length; i++) {
    const token = argv[i];
    if (!token.startsWith('--')) continue;
    const key = token.slice(2);
    const next = argv[i + 1];
    if (next !== undefined && !next.startsWith('--')) {
      opts[key] = next;
      i++;
    } else {
      opts[key] = true;
    }
  }
  return opts;
}

function collectDiffStats(baseRef, headRef) {
  const res = runCmd('git', ['diff', '--numstat', `${baseRef}...${headRef}`]);
  if (res.status !== 0) {
    return { ok: false, error: (res.stderr || res.stdout || 'git diff failed').trim() };
  }
  const files = [];
  let added = 0;
  let deleted = 0;
  for (const raw of (res.stdout || '').split(/\r?\n/)) {
    if (!raw.trim()) continue;
    const parts = raw.split('\t');
    if (parts.length < 3) continue;
    added += parts[0] === '-' ? 0 : Number(parts[0]) || 0;
    deleted += parts[1] === '-' ? 0 : Number(parts[1]) || 0;
    files.push(parts[2].replace(/\\/g, '/'));
  }
  return { ok: true, files, added, deleted, churn: added + deleted };
}

function cmdRoute(opts) {
  const base = opts.base || 'origin/main';
  const head = opts.head || 'HEAD';
  const diff = collectDiffStats(base, head);
  if (!diff.ok) {
    console.error(diff.error);
    return 1;
  }
  console.log(JSON.stringify({ ok: true, base, head, ...computeRoute(diff.files, diff.churn, opts.title || '') }, null, 2));
  return 0;
}

function cmdLintPr(opts) {
  const body = opts['body-file'] ? fs.readFileSync(opts['body-file'], 'utf8') : (opts.body || '');
  const lint = lintPrInput({ title: opts.title || '', body, headBranch: opts['head-branch'] || '' });
  console.log(JSON.stringify(lint, null, 2));
  return lint.ok ? 0 : 1;
}

function cmdDigest(opts) {
  const pr = Number(opts.pr);
  if (!Number.isInteger(pr) || pr <= 0) {
    console.error('digest requires integer --pr <N>.');
    return 2;
  }
  const base = opts.base || 'origin/main';
  const head = opts.head || 'HEAD';
  const diff = collectDiffStats(base, head);
  if (!diff.ok) {
    console.error(diff.error);
    return 1;
  }
  const headSha = (runCmd('git', ['rev-parse', head]).stdout || '').trim();
  const body = opts['body-file'] ? fs.readFileSync(opts['body-file'], 'utf8') : '';
  const title = opts.title || '';
  const lint = lintPrInput({ title, body, headBranch: opts['head-branch'] || '' });
  const mitnc = checkMitncCompliance(REPO_ROOT);
  const route = computeRoute(diff.files, diff.churn, title);
  const labels = deriveLabels(route, title, mitnc.ok);
  const digest = { schema: PR_DIGEST_SCHEMA, pr, headSha, added: diff.added, deleted: diff.deleted, route, lint, mitnc, labels };
  const outDir = opts['out-dir'] || '.audit-logs/pr-digest';
  fs.mkdirSync(outDir, { recursive: true });
  fs.writeFileSync(path.join(outDir, 'pr-digest.json'), `${JSON.stringify(digest, null, 2)}\n`, 'utf8');
  fs.writeFileSync(path.join(outDir, 'pr-digest.md'), renderDigestMarkdown(digest), 'utf8');
  console.log(JSON.stringify({ ok: lint.ok && mitnc.ok, outDir, labels, headSha }, null, 2));
  return lint.ok && mitnc.ok ? 0 : 1;
}

function cmdMergePr(opts) {
  const pr = String(opts.pr || '');
  const matchHead = String(opts['match-head'] || '');
  if (!/^\d+$/.test(pr) || !/^[0-9a-f]{7,40}$/i.test(matchHead)) {
    console.error('merge-pr requires --pr <N> --match-head <SHA>.');
    return 2;
  }
  const view = runCmd('gh', ['pr', 'view', pr, '--json', 'state,isDraft,headRefOid,statusCheckRollup']);
  if (view.status !== 0) {
    console.error((view.stderr || view.stdout || 'gh pr view failed').trim());
    return 1;
  }
  const data = JSON.parse(view.stdout);
  const checks = Array.isArray(data.statusCheckRollup) ? data.statusCheckRollup : [];
  const badChecks = checks.filter((c) => !['SUCCESS', 'SKIPPED', 'NEUTRAL'].includes(String(c.conclusion || c.state || '').toUpperCase()));
  const ok = data.state === 'OPEN' && !data.isDraft && String(data.headRefOid).startsWith(matchHead) && badChecks.length === 0;
  if (!ok || !opts.approve) {
    console.log(JSON.stringify({ ok, approved: Boolean(opts.approve), state: data.state, head: data.headRefOid, badChecks }, null, 2));
    return ok ? 0 : 1;
  }
  const merge = runCmd('gh', ['pr', 'merge', pr, '--squash', '--match-head-commit', data.headRefOid, '--delete-branch']);
  if (merge.status !== 0) {
    console.error((merge.stderr || merge.stdout || 'gh pr merge failed').trim());
    return 1;
  }
  console.log((merge.stdout || '').trim() || `Merged PR #${pr} at ${data.headRefOid}.`);
  return 0;
}

function cmdSelftest() {
  const goodBody = [
    '## Summary',
    '- Add PR pipeline',
    '',
    '## Scope',
    '- [x] Governance',
    '',
    '## Safety & Contracts',
    '- [x] PR title follows `<type>(<scope>)[!]: <subject>` and MITNC-1.0',
    '',
    '## Verification Gate',
    '- [x] selftest (PASS)',
    '',
  ].join('\n');
  const assertions = [
    ['lint valid PR with template prose', lintPrInput({ title: 'ci(governance): add systematic PR pipeline', body: goodBody, headBranch: 'chore/governance/sync-200-mitnc' }).ok === true],
    ['lint rejects html comment placeholder', lintPrInput({ title: 'ci(governance): add gate', body: `${goodBody}\n<!-- Replace this comment -->\n` }).ok === false],
    ['lint rejects bad title', lintPrInput({ title: 'bad title.', body: goodBody }).ok === false],
    ['lint rejects breaking mismatch', lintPrInput({ title: 'feat(core)!: change API', body: goodBody }).ok === false],
    ['lint accepts matching breaking', lintPrInput({ title: 'feat(core)!: change API', body: `${goodBody}\nBREAKING CHANGE: migrate callers\n` }).ok === true],
    ['lint rejects unchecked scope', lintPrInput({ title: 'ci(governance): add gate', body: goodBody.replace('[x] Governance', '[ ] Governance') }).ok === false],
    ['route small change to local_main', computeRoute(['docs/a.md'], 20, 'docs(core): update notes').track === 'local_main'],
    ['route gate file to pull_request', computeRoute(['.github/workflows/ci.yml'], 2, 'ci(core): tweak').track === 'pull_request'],
    ['mitnc compliance check', checkMitncCompliance(REPO_ROOT).ok === true],
  ];
  let failed = 0;
  for (const [label, pass] of assertions) {
    console.log(`  ${pass ? 'PASS' : 'FAIL'} ${label}`);
    if (!pass) failed++;
  }
  return failed === 0 ? 0 : 1;
}

function main() {
  const [sub, ...rest] = process.argv.slice(2);
  const opts = parseFlags(rest);
  if (sub === 'route') return cmdRoute(opts);
  if (sub === 'lint-pr') return cmdLintPr(opts);
  if (sub === 'digest') return cmdDigest(opts);
  if (sub === 'mitnc-check') {
    const res = checkMitncCompliance(REPO_ROOT);
    console.log(JSON.stringify(res, null, 2));
    return res.ok ? 0 : 1;
  }
  if (sub === 'merge-pr') return cmdMergePr(opts);
  if (sub === 'selftest' || sub === '--selftest') return cmdSelftest();
  console.error('Usage: node scripts/common/pr-pipeline.js <route|lint-pr|digest|mitnc-check|merge-pr|selftest> [options]');
  return 2;
}

if (require.main === module) process.exit(main());
