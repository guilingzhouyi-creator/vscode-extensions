/**
 * Module: Unit Test — Redundancy Gate CLI Runner & Parity Verification
 * File Path: tests/unit/cli/self-gate-redundancy.test.ts
 * Architecture Role: End-to-end tests for `self-gate-redundancy.ts` covering CLI flag parsing,
 *   isolated synthetic workspace blocking/passing cases, and live parity with the legacy
 *   `scripts/validate-redundancy-governance.js` gate script.
 * Dependencies & Triggers: Vitest; imports `parseRedundancyGateArgs`, `runRedundancyGate`, and
 *   `runRedundancyGateCommand` from src/cli/self-gate-redundancy; verifies fixed gate contract
 *   against isolated synthetic workspaces and the live auto-refactor repository.
 * Responsibilities:
 *   1. Assert `--root` parsing and exit code 2 on missing `--root` value;
 *   2. Assert exit code 1 and exact BLOCK diagnostics for all failure scenarios;
 *   3. Assert exit code 0 and fixed downstream gate contract output on auto-refactor workspace.
 * Exit Semantics & Design Rationale: Cleans up all temporary test directories in `finally` blocks.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
    parseRedundancyGateArgs,
    REDUNDANCY_EXIT_BLOCK,
    REDUNDANCY_EXIT_PASS,
    REDUNDANCY_EXIT_USAGE_ERROR,
    runRedundancyGate,
    runRedundancyGateCommand,
} from '../../../src/cli/self-gate-redundancy';
import { BUILTIN_ANALYZERS } from '../../../src/core/constants/rule-codes';
import {
    ALL_ANALYZERS_MASK,
    ANALYZER_NAME_TO_BIT,
} from '../../../src/core/constants/analyzer-bitmask';

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '../../..');

afterEach(() => {
    vi.restoreAllMocks();
});

async function createSyntheticWorkspace(options?: {
    readonly omitDist?: boolean;
    readonly analyzerList?: readonly string[];
    readonly mask?: number;
    readonly triageSource?: string;
    readonly extraFiles?: ReadonlyArray<{ readonly rel: string; readonly content: string }>;
}): Promise<string> {
    const sandboxDir = await fs.promises.mkdtemp(path.join(os.tmpdir(), 'ar-redundancy-gate-'));
    await fs.promises.mkdir(path.join(sandboxDir, 'src', 'core', 'router'), { recursive: true });
    await fs.promises.mkdir(path.join(sandboxDir, 'src', 'analyzers'), { recursive: true });

    await fs.promises.writeFile(
        path.join(sandboxDir, 'src', 'core', 'router', 'prefix-triage-index.ts'),
        options?.triageSource ?? 'export const TRIAGE_OK = true;\n',
        'utf8',
    );
    await fs.promises.writeFile(
        path.join(sandboxDir, 'src', 'analyzers', 'sample-analyzer.ts'),
        'export const SAMPLE_ANALYZER = true;\n',
        'utf8',
    );

    if (options?.extraFiles) {
        for (const extra of options.extraFiles) {
            const full = path.join(sandboxDir, extra.rel);
            await fs.promises.mkdir(path.dirname(full), { recursive: true });
            await fs.promises.writeFile(full, extra.content, 'utf8');
        }
    }

    if (!options?.omitDist) {
        const distConstants = path.join(sandboxDir, 'dist', 'core', 'constants');
        await fs.promises.mkdir(distConstants, { recursive: true });
        const analyzers = options?.analyzerList ?? BUILTIN_ANALYZERS;
        const mask = options?.mask ?? ALL_ANALYZERS_MASK;

        await fs.promises.writeFile(
            path.join(distConstants, 'rule-codes.js'),
            `module.exports = { BUILTIN_ANALYZERS: ${JSON.stringify(analyzers)} };\n`,
            'utf8',
        );
        await fs.promises.writeFile(
            path.join(distConstants, 'analyzer-bitmask.js'),
            [
                `const BUILTIN = ${JSON.stringify(analyzers)};`,
                `const MAP = ${JSON.stringify(ANALYZER_NAME_TO_BIT)};`,
                'module.exports = {',
                `  ALL_ANALYZERS_MASK: ${mask >>> 0},`,
                '  ANALYZER_NAME_TO_BIT: MAP,',
                '  analyzerMaskToNames: (m) => BUILTIN.filter((_, i) => (m & (1 << i)) !== 0),',
                '};',
            ].join('\n'),
            'utf8',
        );
    }

    return sandboxDir;
}

async function runIsolatedGate(
    options?: Parameters<typeof createSyntheticWorkspace>[0],
    maxDuplicatePairs?: number,
): Promise<{ readonly code: number; readonly out: string[]; readonly err: string[] }> {
    const sandboxDir = await createSyntheticWorkspace(options);
    try {
        const out: string[] = [];
        const err: string[] = [];
        const code = await runRedundancyGate({
            root: sandboxDir,
            maxDuplicatePairs,
            stdout: (line) => out.push(line),
            stderr: (line) => err.push(line),
        });
        return { code, out, err };
    } finally {
        await fs.promises.rm(sandboxDir, { recursive: true, force: true });
    }
}

describe('self-gate-redundancy CLI runner', () => {
    it('parses --root flags and returns exit code 2 on missing --root value', async () => {
        expect(parseRedundancyGateArgs(['--root', '.'], '/fallback')).toEqual({
            root: path.resolve('.'),
        });
        expect(parseRedundancyGateArgs(['--root=/tmp/demo'], '/fallback')).toEqual({
            root: path.resolve('/tmp/demo'),
        });
        expect(parseRedundancyGateArgs(['--root'], '/fallback').errorMessage).toBe(
            'missing value for --root',
        );

        const stderrSpy = vi.spyOn(process.stderr, 'write').mockImplementation(() => true);
        expect(await runRedundancyGateCommand(['--root'])).toBe(REDUNDANCY_EXIT_USAGE_ERROR);
        expect(await runRedundancyGateCommand(['--root='])).toBe(REDUNDANCY_EXIT_USAGE_ERROR);
        expect(stderrSpy).toHaveBeenCalled();
    });

    it('passes on a clean synthetic workspace and prints all 4 pass lines', async () => {
        const result = await runIsolatedGate();

        expect(result.code).toBe(REDUNDANCY_EXIT_PASS);
        expect(result.err).toEqual([]);
        const joined = result.out.join('\n');
        expect(joined).toContain('✔ Vacuous Trampoline Audit:');
        expect(joined).toContain('✔ Analyzer Bitmask SSOT Closure:');
        expect(joined).toContain('✔ Code Clone Control:');
        expect(joined).toContain('✔ Analyzer Issue SSOT Closure: All 1 analyzer modules');
        expect(joined).toContain('🎉 ALL REDUNDANCY & TRAMPOLINE GOVERNANCE CHECKS PASSED!');
    });

    it('blocks when dist constants are missing', async () => {
        const result = await runIsolatedGate({ omitDist: true });

        expect(result.code).toBe(REDUNDANCY_EXIT_BLOCK);
        expect(result.err).toContain(
            '✖ BLOCK Unable to load dist constants. Run npm run build first.',
        );
    });

    it('blocks on trampoline modules, bitmask drift, clone budget breach, and raw analyzer issues', async () => {
        const trampolineRes = await runIsolatedGate({
            extraFiles: [{ rel: 'src/core/bad-barrel.ts', content: "export * from './other';\n" }],
        });
        expect(trampolineRes.code).toBe(REDUNDANCY_EXIT_BLOCK);
        expect(trampolineRes.err[0]).toBe(
            '✖ BLOCK Vacuous trampoline modules detected (violates ARCH-ABS-001):',
        );
        expect(trampolineRes.err[1]).toBe('  - src/core/bad-barrel.ts (1 code lines)');

        const bitRes = await runIsolatedGate({ triageSource: 'const BIT_DRIFT = 1 << 2;\n' });
        expect(bitRes.code).toBe(REDUNDANCY_EXIT_BLOCK);
        expect(bitRes.err[0]).toContain('prefix-triage-index.ts must NOT declare private BIT_*');

        const cloneLines = Array.from(
            { length: 10 },
            (_, idx) => `const clonedToken_${idx} = normalizeGovernanceEntry(${idx}, 'alpha');`,
        ).join('\n');
        const cloneRes = await runIsolatedGate(
            {
                extraFiles: [
                    { rel: 'src/core/dup-a.ts', content: cloneLines },
                    { rel: 'src/core/dup-b.ts', content: cloneLines },
                ],
            },
            0,
        );
        expect(cloneRes.code).toBe(REDUNDANCY_EXIT_BLOCK);
        expect(cloneRes.err[0]).toContain(
            '✖ BLOCK Excessive cross-file duplicate code blocks detected',
        );
        expect(cloneRes.err[1]).toContain('Clone: src/core/dup-a.ts:1 <=> src/core/dup-b.ts:1');

        const rawIssueRes = await runIsolatedGate({
            extraFiles: [
                {
                    rel: 'src/analyzers/bad-analyzer.ts',
                    content: 'export const x = { id: `bad:${rule}` };\n',
                },
            ],
        });
        expect(rawIssueRes.code).toBe(REDUNDANCY_EXIT_BLOCK);
        expect(rawIssueRes.err[0]).toBe(
            '✖ BLOCK Unapproved raw issue boilerplate detected in analyzers (must converge to createLineIssue):',
        );
        expect(rawIssueRes.err[1]).toContain('src/analyzers/bad-analyzer.ts');
    });

    it('passes on live auto-refactor workspace with exact downstream gate contract lines', async () => {
        const tsOut: string[] = [];
        const tsErr: string[] = [];
        const exitCode = await runRedundancyGate({
            root: AUTO_REFACTOR_ROOT,
            stdout: (line) => tsOut.push(line),
            stderr: (line) => tsErr.push(line),
        });

        expect(exitCode).toBe(REDUNDANCY_EXIT_PASS);
        expect(tsErr).toEqual([]);
        expect(tsOut).toEqual([
            '=== [Redundancy Governance] Auditing Vacuous Trampolines & Code Clones ===\n',
            '✔ Vacuous Trampoline Audit: 0 vacuous trampolines found across 500+ source files.',
            '✔ Analyzer Bitmask SSOT Closure: 32 analyzers 100% synchronized with 32-bit topology.',
            expect.stringMatching(
                /^✔ Code Clone Control: Monitored \d+ unique code chunks; duplication strictly ratcheted \(\d+\/210 allowed structural mirrors\)\.$/,
            ),
            expect.stringMatching(
                /^✔ Analyzer Issue SSOT Closure: All \d+ analyzer modules strictly converge to createLineIssue\.$/,
            ),
            '\n================================================================',
            '🎉 ALL REDUNDANCY & TRAMPOLINE GOVERNANCE CHECKS PASSED!',
            '================================================================',
        ]);
    });
});
