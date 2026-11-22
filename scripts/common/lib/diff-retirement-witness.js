/**
 * Module: Governance Guard — Zero-Reference Whole-File Retirement Witness
 * File Path: scripts/common/lib/diff-retirement-witness.js
 * Architecture Role: Verifies whether a staged whole-file deletion (`status === 'D'`) is a genuine
 *   dead-file retirement with zero live imports, manifest hooks, or Rust module declarations in the
 *   staged Git index.
 * Dependencies & Triggers: Node.js child_process/path, eloc-line-classifier.js, and
 *   differential-diff-parser.js; lazily invoked by diff-envelope-judge.js and diff-batch-judge.js
 *   only when staged deletions exceed standard ceilings.
 * Responsibilities:
 *   1. Discover whole-file deletions staged in the Git index (`--diff-filter=D`).
 *   2. Verify zero live code, manifest, or Rust `mod`/`Cargo.toml` references in the staged index.
 *   3. Measure exact retired substantive ELOC from `HEAD` blobs for macro batch accounting.
 * Exit Semantics & Design Rationale: Strictly fail-closed — any Git error, unreadable blob, partial
 *   truncation, or live reference denies the retirement witness so standard deletion envelopes stay
 *   enforced. Normal commits below deletion ceilings incur zero subprocess overhead.
 */
'use strict';

const path = require('path');
const { execFileSync } = require('child_process');
const { LINE_SUBSTANTIVE, classifyLineWithState } = require('./eloc-line-classifier');

const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const CODE_EXTENSIONS = new Set(['.ts', '.tsx', '.js', '.jsx', '.mjs', '.cjs', '.rs', '.gd', '.py', '.sh', '.bash', '.ps1']);
const JS_TS_EXTENSIONS = new Set(['.ts', '.tsx', '.js', '.jsx', '.mjs', '.cjs']);
const SHELL_SCRIPT_EXTENSIONS = new Set(['.ps1', '.sh', '.bash', '.py', '.gd']);
const GREP_EXCLUDES = Object.freeze([
    ':!*.md', ':!docs/**', ':!**/docs/**', ':!**/reports/**',
    ':!**/.refactor-trajectory/**', ':!**/baselines/**',
    ':!**/Cargo.lock', ':!**/package-lock.json', ':!**/pnpm-lock.yaml',
]);
const MANIFEST_BASENAMES = new Set([
    'package.json',
    'suite-manifest.json',
    'test-parallel.js',
    'suite-registry.ts',
]);
const IMPORT_SPEC_RE = /(?:import\s+(?:type\s+)?[\s\S]*?\s+from|export\s+[\s\S]*?\s+from|require\s*\(|import\s*\()\s*['"]([^'"]+)['"]/g;
const EXEC_REF_RE = /(?:spawnSync|spawn|execFileSync|execFile|fork|path\.join|path\.resolve)\s*\(/;

function normalizePosix(filePath) {
    return String(filePath || '').replace(/\\/g, '/').replace(/^(?:\.\/)+/, '');
}

function stripJsTsExt(posixPath) {
    const ext = path.posix.extname(posixPath);
    return JS_TS_EXTENSIONS.has(ext) ? posixPath.slice(0, -ext.length) : posixPath;
}

function isCommentLine(lineText) {
    const trimmed = lineText.trim();
    return trimmed.startsWith('//') || trimmed.startsWith('*') || trimmed.startsWith('/*') || trimmed.startsWith('#');
}

function isManifestOrAutomationPath(callerPath) {
    const base = path.posix.basename(callerPath);
    if (MANIFEST_BASENAMES.has(base)) return true;
    const ext = path.posix.extname(callerPath).toLowerCase();
    if (ext === '.ps1' || ext === '.sh' || ext === '.yml' || ext === '.yaml') return true;
    return ext === '.json' && (callerPath.startsWith('scripts/') || callerPath.startsWith('.github/'));
}

const SCRIPT_EMITTED_DIRS = Object.freeze(['scripts/dist/', 'dist/cli/']);

/**
 * Checks each basename occurrence, excluding only complete paths to the compiled script.
 * Quoted paths concatenated with other tokens remain ambiguous.
 *
 * @param {string} lineText - Raw matched line text.
 * @param {string} deletedPath - Repo-relative POSIX path of the deleted TS/JS file.
 * @param {string} base - Basename of the deleted file.
 * @returns {boolean} True when any occurrence can still reference the deleted file.
 */
function hasLiveScriptBasename(lineText, deletedPath, base) {
    const first = lineText.indexOf(base);
    if (first < 0) return false;
    if (!base.endsWith('.js') || deletedPath !== `auto-refactor/scripts/${base}`) return true;

    const projectDir = 'auto-refactor/';
    for (let start = first; start >= 0; start = lineText.indexOf(base, start + base.length)) {
        const prefix = lineText.slice(0, start);
        const emittedDir = SCRIPT_EMITTED_DIRS.find((dir) => prefix.endsWith(dir));
        if (!emittedDir) return true;
        const before = prefix.slice(0, -emittedDir.length);
        const left = before.endsWith(projectDir) ? before.slice(0, -projectDir.length) : before;
        const right = lineText.slice(start + base.length);
        if (!/(?:^|[ \t\r\n]|(?:^|[ \t\r\n:=,(\[])['"])$/.test(left)) return true;
        if (!/^['"]?(?:$|[ \t\r\n,);\]}])/.test(right)) return true;
    }
    return false;
}

/**
 * Checks whether a single non-comment line holds a live import or invocation of a TS/JS file.
 *
 * @param {string} callerPath - Repo-relative POSIX path of the file containing the line.
 * @param {string} lineText - Raw matched line text.
 * @param {string} deletedPath - Repo-relative POSIX path of the deleted TS/JS file.
 * @returns {boolean} True when the line is a live reference to `deletedPath`.
 */
function lineReferencesJsTsFile(callerPath, lineText, deletedPath) {
    if (isCommentLine(lineText)) return false;
    const targetNoExt = stripJsTsExt(deletedPath);
    const targetDir = path.posix.basename(targetNoExt) === 'index' ? path.posix.dirname(deletedPath) : null;
    const callerDir = path.posix.dirname(callerPath);

    IMPORT_SPEC_RE.lastIndex = 0;
    let match;
    while ((match = IMPORT_SPEC_RE.exec(lineText)) !== null) {
        const spec = match[1];
        if (!spec.startsWith('.')) continue;
        const resolved = stripJsTsExt(path.posix.normalize(path.posix.join(callerDir, spec)));
        if (resolved === targetNoExt || (targetDir && resolved === targetDir)) return true;
    }
    return (isManifestOrAutomationPath(callerPath) || EXEC_REF_RE.test(lineText))
        && hasLiveScriptBasename(lineText, deletedPath, path.posix.basename(deletedPath));
}

/**
 * Checks whether a single non-comment line holds a live Rust crate or module reference.
 *
 * @param {string} callerPath - Repo-relative POSIX path of the file containing the line.
 * @param {string} lineText - Raw matched line text.
 * @param {string} deletedPath - Repo-relative POSIX path of the deleted Rust file.
 * @returns {boolean} True when the line references the deleted Rust crate or module.
 */
function lineReferencesRustFile(callerPath, lineText, deletedPath) {
    if (isCommentLine(lineText)) return false;
    const base = path.posix.basename(deletedPath);
    const stem = base.slice(0, -3);
    const crateMatch = /^(.*?crates\/([^/]+))\/src\//.exec(deletedPath);
    if (base === 'lib.rs' || base === 'main.rs') {
        if (path.posix.basename(callerPath) !== 'Cargo.toml' || !crateMatch) return false;
        const crateName = crateMatch[2];
        const escaped = crateName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        return new RegExp(`(?:["'](?:[^"']*\\/)?${escaped}["']|\\b${escaped}\\s*=)`).test(lineText);
    }
    if (path.posix.extname(callerPath) !== '.rs') return false;
    if (crateMatch && !callerPath.startsWith(`${crateMatch[1]}/`)) return false;
    const escapedStem = stem.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    return new RegExp(`\\bmod\\s+${escapedStem}\\b`).test(lineText) ||
        (lineText.includes('#[path') && lineText.includes(base));
}

function lineReferencesScriptFile(callerPath, lineText, deletedPath) {
    if (isCommentLine(lineText)) return false;
    const base = path.posix.basename(deletedPath);
    if (!lineText.includes(base)) return false;
    if (isManifestOrAutomationPath(callerPath)) return true;
    return /(?:source\s+|\.\s+|-File\s+|preload\s*\(|load\s*\(|import\s+|from\s+|spawn|exec)/.test(lineText);
}

function runCachedGrep(repoRoot, needle, pathspecs) {
    try {
        const out = execFileSync(
            'git',
            ['grep', '-n', '-F', '--cached', '-e', needle, '--', ...pathspecs],
            { cwd: repoRoot, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore'] },
        );
        return { ok: true, lines: out.split(/\r?\n/).filter(Boolean) };
    } catch (error) {
        if (error && error.status === 1) return { ok: true, lines: [] };
        return { ok: false, lines: [] };
    }
}

function resolveGrepPlan(deletedPath) {
    const ext = path.posix.extname(deletedPath).toLowerCase();
    const base = path.posix.basename(deletedPath);
    const stem = ext ? base.slice(0, -ext.length) : base;
    if (JS_TS_EXTENSIONS.has(ext)) {
        const needle = stem === 'index' ? path.posix.basename(path.posix.dirname(deletedPath)) : stem;
        return { needle, pathspecs: ['.', ...GREP_EXCLUDES], matcher: lineReferencesJsTsFile };
    }
    if (ext === '.rs') {
        const crateMatch = /^(.*?crates\/([^/]+))\/src\//.exec(deletedPath);
        if (base === 'lib.rs' || base === 'main.rs') {
            return crateMatch
                ? { needle: crateMatch[2], pathspecs: ['**/Cargo.toml', 'Cargo.toml'], matcher: lineReferencesRustFile }
                : null;
        }
        const scope = crateMatch ? [`${crateMatch[1]}/src`] : ['.'];
        return { needle: stem, pathspecs: [...scope, ...GREP_EXCLUDES], matcher: lineReferencesRustFile };
    }
    if (SHELL_SCRIPT_EXTENSIONS.has(ext)) {
        return { needle: base, pathspecs: ['.', ...GREP_EXCLUDES], matcher: lineReferencesScriptFile };
    }
    return null;
}

/**
 * Verifies whether `deletedPath` still has any live reference in the staged Git index.
 *
 * @param {string} rawPath - Repo-relative path of the staged deleted file.
 * @param {string} [repoRoot] - Git repository root directory.
 * @returns {boolean} True when a live reference exists or verification cannot prove safety.
 */
function hasLiveReferenceInIndex(rawPath, repoRoot = REPO_ROOT) {
    const deletedPath = normalizePosix(rawPath);
    const plan = resolveGrepPlan(deletedPath);
    if (!plan || !plan.needle) return true;
    const grepResult = runCachedGrep(repoRoot, plan.needle, plan.pathspecs);
    if (!grepResult.ok) return true;
    for (const rawLine of grepResult.lines) {
        const firstColon = rawLine.indexOf(':');
        const secondColon = firstColon === -1 ? -1 : rawLine.indexOf(':', firstColon + 1);
        if (secondColon === -1) continue;
        const callerPath = normalizePosix(rawLine.slice(0, firstColon));
        if (callerPath === deletedPath) continue;
        const lineText = rawLine.slice(secondColon + 1);
        if (plan.matcher(callerPath, lineText, deletedPath)) return true;
    }
    return false;
}

/**
 * Lists all whole-file deletions (`status === 'D'`) currently staged in the Git index.
 *
 * @param {string} [repoRoot] - Git repository root directory.
 * @returns {Set<string>} Normalized repo-relative paths of staged whole-file deletions.
 */
function listStagedDeletedPaths(repoRoot = REPO_ROOT) {
    try {
        const raw = execFileSync(
            'git',
            ['diff', '--cached', '--name-only', '--diff-filter=D', '-z'],
            { cwd: repoRoot, encoding: 'utf8', maxBuffer: 4 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore'] },
        );
        return new Set(raw.split('\0').filter(Boolean).map(normalizePosix));
    } catch {
        return new Set();
    }
}

/**
 * Resolves the set of staged whole-file deletions verified to have zero live references.
 *
 * @param {string} [repoRoot] - Git repository root directory.
 * @returns {Set<string>} Verified zero-reference whole-file retirement paths.
 */
function resolveVerifiedRetiredPaths(repoRoot = REPO_ROOT) {
    const deletedPaths = listStagedDeletedPaths(repoRoot);
    const verified = new Set();
    for (const filePath of deletedPaths) {
        const ext = path.posix.extname(filePath).toLowerCase();
        if (!CODE_EXTENSIONS.has(ext)) continue;
        if (!hasLiveReferenceInIndex(filePath, repoRoot)) verified.add(filePath);
    }
    return verified;
}

function countSubstantiveLinesFromHead(filePath, repoRoot) {
    try {
        const text = execFileSync('git', ['show', `HEAD:${filePath}`], {
            cwd: repoRoot, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024, stdio: ['ignore', 'pipe', 'ignore'],
        });
        const state = { inBlockComment: false, inDocComment: false };
        let substantive = 0;
        const lines = text.split(/\r?\n/);
        const limit = text.endsWith('\n') ? lines.length - 1 : lines.length;
        for (let idx = 0; idx < limit; idx++) {
            if (classifyLineWithState(lines[idx], state) === LINE_SUBSTANTIVE) substantive += 1;
        }
        return substantive;
    } catch {
        return 0;
    }
}

/**
 * Computes total verified zero-reference retired substantive ELOC for the current staged index.
 *
 * @param {string} [repoRoot] - Git repository root directory.
 * @returns {{ retiredPaths: Set<string>, retiredElocDel: number }} Verified paths and ELOC total.
 */
function measureStagedRetiredElocDel(repoRoot = REPO_ROOT) {
    const retiredPaths = resolveVerifiedRetiredPaths(repoRoot);
    let retiredElocDel = 0;
    for (const filePath of retiredPaths) {
        retiredElocDel += countSubstantiveLinesFromHead(filePath, repoRoot);
    }
    return { retiredPaths, retiredElocDel };
}

module.exports = Object.freeze({
    lineReferencesJsTsFile,
    lineReferencesRustFile,
    lineReferencesScriptFile,
    hasLiveReferenceInIndex,
    listStagedDeletedPaths,
    resolveVerifiedRetiredPaths,
    measureStagedRetiredElocDel,
});
