/**
 * Module: Unit Test Helpers — Zero Empty Files & ARCH-ABS-001 Guard
 * File Path: tests/unit/governance/no-empty-scripts-helper.ts
 * Architecture Role: Provides directory traversal, binary/size filtering, physical zero-byte
 *     detection, whitespace-only detection, and vacuous forwarding trampoline (`ARCH-ABS-001`)
 *     checks for `tests/unit/governance/no-empty-scripts.test.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `os`, and `path`.
 * Responsibilities: Mirror every directory exclusion, extension exemption, and regex invariant of
 *     the workspace zero-empty-files guard cleanly in TypeScript.
 * Exit Semantics & Design Rationale: Pure filesystem audit helpers with path-jailed `os.tmpdir()`
 *     sandbox cleanup.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

/** Finding emitted when a workspace file is physically empty, whitespace-only, or vacuous. */
export interface EmptyFileFinding {
    path: string;
    reason: string;
    size: number;
}

/** Directories skipped during workspace empty-file traversal. */
export const IGNORED_DIRECTORY_NAMES: ReadonlySet<string> = new Set([
    'node_modules',
    '.git',
    'dist',
    'out',
    'target',
    '.godot',
    '.cargo-lock',
    '.mypy_cache',
    '.dsh-plugin-download',
    '.workbuddy',
    '.commandcode',
    '.auto-refactor-cache',
    '.audit-logs',
    'archive',
    '.corpus',
    '.rust-corpus',
    '.equivalence-corpus',
    '.equivalence-rust-corpus',
    '.bench-corpus',
    '.vscode-test',
    'coverage',
    '.taxis',
    'tmp',
]);

/** Binary file extensions excluded from UTF-8 whitespace and trampoline parsing. */
export const BINARY_FILE_EXTENSIONS: ReadonlySet<string> = new Set([
    '.png',
    '.jpg',
    '.jpeg',
    '.gif',
    '.ico',
    '.webp',
    '.ogg',
    '.mp3',
    '.wav',
    '.wasm',
    '.zip',
    '.gz',
    '.tar',
    '.vsix',
    '.bin',
    '.dat',
]);

/** Upper file-size bound above which non-empty files skip UTF-8 text scanning (64 KiB). */
export const MAX_CHECK_FILE_SIZE_BYTES = 64 * 1024;

const LOCAL_DECLARATION_RE =
    /(?:^|\s)(?:function|class|interface|type|const|let|var|enum|def|struct|fn)\s+[a-zA-Z0-9_$]+/;
const RELATIVE_REEXPORT_RE =
    /^(?:export\s+\*\s+from|export\s*\{[^}]*\}\s*from|module\.exports\s*=)\s*['"](\.\/[^'"]+)['"]/;

/**
 * Determine whether `fullPath` belongs to tests or fixtures exempt from `ARCH-ABS-001`.
 *
 * @param fullPath - File path to normalize and classify.
 * @returns `true` if path is inside test/fixture trees or carries a `.test.ts`/`.spec.ts` suffix.
 */
export function isExemptTestPath(fullPath: string): boolean {
    const normalized = fullPath.replace(/\\/g, '/');
    return (
        normalized.includes('/tests/') ||
        normalized.includes('/test/') ||
        normalized.includes('/fixtures/') ||
        normalized.endsWith('.test.ts') ||
        normalized.endsWith('.spec.ts')
    );
}

/**
 * Detect vacuous 1..3-line `.ts`/`.js` files that merely re-export a single relative module.
 *
 * @param fullPath - Path to the candidate file.
 * @param content - UTF-8 source text of the candidate file.
 * @returns The sole relative re-export target if vacuous, otherwise `null`.
 */
export function detectVacuousTrampoline(fullPath: string, content: string): string | null {
    if (!fullPath.endsWith('.ts') && !fullPath.endsWith('.js')) {
        return null;
    }
    if (isExemptTestPath(fullPath)) {
        return null;
    }

    const stripped = content.replace(/\/\*[\s\S]*?\*\/|\/\/.*/g, '').trim();
    const codeLines = stripped
        .split('\n')
        .map((lineText) => lineText.trim())
        .filter(Boolean);

    if (codeLines.length === 0 || codeLines.length > 3) {
        return null;
    }

    const hasLocalDecl = codeLines.some(
        (lineText) =>
            LOCAL_DECLARATION_RE.test(lineText) &&
            !lineText.startsWith('export {') &&
            !lineText.startsWith('export *'),
    );
    if (hasLocalDecl) {
        return null;
    }

    const reexportTargets = new Set<string>();
    for (const lineText of codeLines) {
        const matched = lineText.match(RELATIVE_REEXPORT_RE);
        if (matched) {
            reexportTargets.add(matched[1]);
        }
    }

    if (reexportTargets.size !== 1) {
        return null;
    }
    return [...reexportTargets][0];
}

/**
 * Inspect a single physical file for 0-byte, whitespace-only, or vacuous trampoline violations.
 *
 * @param fullPath - File path to stat and inspect.
 * @param findings - Mutable array receiving detected violations.
 */
export function inspectFileForEmptiness(fullPath: string, findings: EmptyFileFinding[]): void {
    const stat = fs.statSync(fullPath);
    if (stat.size === 0) {
        findings.push({ path: fullPath, reason: 'Physical 0-byte file', size: 0 });
        return;
    }
    const ext = path.extname(fullPath).toLowerCase();
    if (BINARY_FILE_EXTENSIONS.has(ext) || stat.size > MAX_CHECK_FILE_SIZE_BYTES) {
        return;
    }

    const content = fs.readFileSync(fullPath, 'utf8');
    if (content.trim().length === 0) {
        findings.push({
            path: fullPath,
            reason: 'Whitespace-only empty file',
            size: stat.size,
        });
        return;
    }

    const trampolineTarget = detectVacuousTrampoline(fullPath, content);
    if (trampolineTarget) {
        findings.push({
            path: fullPath,
            reason:
                `Vacuous forwarding trampoline (ARCH-ABS-001): file only re-exports ` +
                `single target '${trampolineTarget}' without local orchestration or substance`,
            size: stat.size,
        });
    }
}

/**
 * Recursively walk `dirPath` while honoring `IGNORED_DIRECTORY_NAMES` and collect findings.
 *
 * @param dirPath - Root directory to traverse.
 * @param findings - Accumulator for collected violations.
 * @returns Collected `EmptyFileFinding` array.
 */
export function scanDirectoryForEmptyFiles(
    dirPath: string,
    findings: EmptyFileFinding[] = [],
): EmptyFileFinding[] {
    const dirEntries = fs.readdirSync(dirPath, { withFileTypes: true });
    for (const dirEntry of dirEntries) {
        if (IGNORED_DIRECTORY_NAMES.has(dirEntry.name)) {
            continue;
        }
        const fullPath = path.join(dirPath, dirEntry.name);
        if (dirEntry.isDirectory()) {
            scanDirectoryForEmptyFiles(fullPath, findings);
        } else if (dirEntry.isFile()) {
            inspectFileForEmptiness(fullPath, findings);
        }
    }
    return findings;
}

/**
 * Create a unique `os.tmpdir()` root directory registered for cleanup.
 *
 * @param registry - Mutable list of directories removed in `afterAll`.
 * @returns Absolute path to the scratch workspace root.
 */
export function createEmptyGuardSandbox(registry: string[]): string {
    const sandboxDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-empty-guard-'));
    registry.push(sandboxDir);
    return sandboxDir;
}

/**
 * Safely delete `os.tmpdir()` scratch directories after suite execution.
 *
 * @param registry - List of directories created by `createEmptyGuardSandbox`.
 */
export function cleanupEmptyGuardSandboxes(registry: readonly string[]): void {
    const scratchRoot = path.resolve(os.tmpdir());
    for (const dirPath of registry) {
        const resolved = path.resolve(dirPath);
        if (resolved.startsWith(scratchRoot)) {
            fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    }
}
