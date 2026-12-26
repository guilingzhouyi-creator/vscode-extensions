/**
 * Module: Unit Tests — Gate System & Hooks Architecture Parity
 * File Path: tests/unit/quality/gate-system.test.ts
 * Architecture Role: Dogfooding verification suite for the workspace gate system
 *   (.githooks/, scripts/ps1/, scripts/sh/, scripts/common/).
 * Dependencies & Triggers: Vitest unit suite; consumes `ShellLintAnalyzer` and inspects live
 *   workspace gate scripts and `scripts/common/gate-step-registry.json`.
 * Responsibilities:
 *   1. Assert 0 ShellLint issues across all gate scripts and git hooks;
 *   2. Assert EOL contract (CRLF for `.ps1`, LF for `.sh`/`.js`/hooks);
 *   3. Assert Git hooks routing robustness (`bash` fallback, zero `exec sh`);
 *   4. Assert `audit-all` multi-project parity (`workspace-timing`, `auto-refactor`, `WebGames`, `fractal-git`);
 *   5. Assert every registry-declared gate entry references every registered step and required token
 *      in both PowerShell and Bash implementations.
 * Exit Semantics & Design Rationale: Read-only verification over live workspace scripts.
 */

import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { ShellLintAnalyzer } from '../../../src/analyzers/shell-lint';
import type { AnalyzerContext } from '../../../src/core/types';

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '../../..');
const ROOT_DIR = path.resolve(AUTO_REFACTOR_ROOT, '..');
const STEP_REGISTRY_PATH = path.join(ROOT_DIR, 'scripts/common/gate-step-registry.json');

const CRLF_REGEX = /\r\n/;
const CR_REGEX = /\r/;
const FORBIDDEN_EXEC_SH = /exec sh /;
const REQUIRED_EXEC_BASH = /(?:exec\s+)?bash\s+/;
const AUDIT_ALL_REGEX =
    /(?:workspace-timing|auto-refactor|WebGames|fractal-git|audit_runner\.py|audit_config\.py)/g;
const STEP_REFERENCE_RE = /\b[A-Z][A-Z0-9]*(?:-[A-Z0-9]+)+\b/g;

const REQUIRED_PROJECT_TOKENS: Readonly<Record<string, readonly string[]>> = {
    'pre-commit': ['workspace-timing', 'auto-refactor', 'WebGames', 'fractal-git'],
    'commit-msg': [
        'workspace-timing',
        'auto-refactor',
        'WebGames',
        'fractal-git',
        'validate-commit-msg',
    ],
    'pre-push': [
        'workspace-timing',
        'auto-refactor',
        'WebGames',
        'fractal-git',
        'validate-commit-msg',
    ],
    'audit-all': [
        'workspace-timing',
        'auto-refactor',
        'WebGames',
        'fractal-git',
        'audit_runner.py',
    ],
    'audit-taxis': ['fractal-git', 'cargo'],
};

interface GateRegistryEntry {
    readonly scripts?: Readonly<Record<string, string>>;
    readonly steps?: ReadonlyArray<{ readonly id: string }>;
}

interface GateStepRegistry {
    readonly entries?: Readonly<Record<string, GateRegistryEntry>>;
}

function collectFiles(dir: string, targetSet: ReadonlySet<string>): string[] {
    const results: string[] = [];
    if (!fs.existsSync(dir)) return results;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            results.push(...collectFiles(fullPath, targetSet));
        } else if (targetSet.has(path.extname(entry.name))) {
            results.push(fullPath);
        }
    }
    return results;
}

function collectPresentTokens(content: string, requiredTokens: readonly string[]): Set<string> {
    if (requiredTokens.length === 0) return new Set();
    const alternation = requiredTokens
        .map((token) => token.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
        .join('|');
    const tokenRe = new RegExp(`(?<![A-Za-z0-9_-])(${alternation})(?![A-Za-z0-9_-])`, 'g');
    return new Set(content.match(tokenRe) ?? []);
}

describe('Gate System & Hooks Architecture Parity', () => {
    const githooksDir = path.join(ROOT_DIR, '.githooks');
    const hookFiles = fs
        .readdirSync(githooksDir)
        .filter((file) => !file.endsWith('.sample'))
        .map((file) => path.join(githooksDir, file));
    const psFiles = collectFiles(path.join(ROOT_DIR, 'scripts/ps1'), new Set(['.ps1']));
    const shFiles = collectFiles(path.join(ROOT_DIR, 'scripts/sh'), new Set(['.sh']));
    const jsFiles = collectFiles(path.join(ROOT_DIR, 'scripts/common'), new Set(['.js']));

    it('reports zero ShellLint issues across all hooks, PowerShell, and Bash gate scripts', () => {
        const analyzer = new ShellLintAnalyzer();
        const violations: string[] = [];
        for (const filePath of [...hookFiles, ...psFiles, ...shFiles]) {
            const content = fs.readFileSync(filePath, 'utf8');
            const ctx: AnalyzerContext = {
                filePath,
                content,
                options: {},
                config: {} as AnalyzerContext['config'],
                root: undefined as unknown as AnalyzerContext['root'],
                adapter: undefined as unknown as AnalyzerContext['adapter'],
            };
            const issues = analyzer.analyze(null, ctx);
            if (issues.length > 0) {
                const relPath = path.relative(ROOT_DIR, filePath).replace(/\\/g, '/');
                violations.push(`${relPath}: ${issues.map((issue) => issue.rule).join(', ')}`);
            }
        }
        expect(violations).toEqual([]);
    });

    it('enforces CRLF on .ps1 scripts and LF on .sh, .js, and git hook files', () => {
        for (const psFile of psFiles) {
            expect(CRLF_REGEX.test(fs.readFileSync(psFile, 'utf8'))).toBe(true);
        }
        for (const lfFile of [...shFiles, ...hookFiles, ...jsFiles]) {
            expect(CR_REGEX.test(fs.readFileSync(lfFile, 'utf8'))).toBe(false);
        }
    });

    it('routes git hook fallbacks to bash without downgrading to POSIX sh', () => {
        for (const hookFile of hookFiles) {
            const content = fs.readFileSync(hookFile, 'utf8');
            expect(FORBIDDEN_EXEC_SH.test(content)).toBe(false);
            if (content.includes('scripts/sh') || content.includes('scripts/ps1')) {
                expect(REQUIRED_EXEC_BASH.test(content)).toBe(true);
            }
        }
    });

    it('maintains multi-project parity in audit-all.ps1 and audit-all.sh', () => {
        const auditPs = path.join(ROOT_DIR, 'scripts/ps1/audit-all.ps1');
        const auditSh = path.join(ROOT_DIR, 'scripts/sh/audit-all.sh');
        expect(fs.existsSync(auditPs)).toBe(true);
        expect(fs.existsSync(auditSh)).toBe(true);

        for (const scriptPath of [auditPs, auditSh]) {
            const tokens = new Set(
                fs.readFileSync(scriptPath, 'utf8').match(AUDIT_ALL_REGEX) ?? [],
            );
            expect(tokens.has('workspace-timing')).toBe(true);
            expect(tokens.has('auto-refactor')).toBe(true);
            expect(tokens.has('WebGames')).toBe(true);
            expect(tokens.has('fractal-git')).toBe(true);
            expect(tokens.has('audit_runner.py') || tokens.has('audit_config.py')).toBe(true);
        }
    });

    it('verifies every gate-step-registry entry across both PowerShell and Bash scripts', () => {
        expect(fs.existsSync(STEP_REGISTRY_PATH)).toBe(true);
        const registry = JSON.parse(
            fs.readFileSync(STEP_REGISTRY_PATH, 'utf8'),
        ) as GateStepRegistry;
        const entries = Object.entries(registry.entries ?? {});
        expect(entries.length).toBeGreaterThan(0);

        for (const [entryId, entry] of entries) {
            const steps = entry.steps ?? [];
            expect(steps.length).toBeGreaterThan(0);

            const scriptPairs = Object.entries(entry.scripts ?? {}).map(
                ([kind, relative]) => [kind, path.join(ROOT_DIR, relative)] as const,
            );
            expect(scriptPairs.length).toBeGreaterThan(0);

            const requiredTokens = REQUIRED_PROJECT_TOKENS[entryId] ?? [];
            for (const [, filePath] of scriptPairs) {
                expect(fs.existsSync(filePath)).toBe(true);
                const content = fs.readFileSync(filePath, 'utf8');
                const referenced = new Set(content.match(STEP_REFERENCE_RE) ?? []);
                for (const step of steps) {
                    expect(referenced.has(step.id)).toBe(true);
                }
                const presentTokens = collectPresentTokens(content, requiredTokens);
                for (const token of requiredTokens) {
                    expect(presentTokens.has(token)).toBe(true);
                }
            }
        }
    });
});
