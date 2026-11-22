/**
 * Module: Unit Test — Consumer Runner CLI Helpers & Coupling Gate
 * File Path: tests/unit/consumer/consumer-runner-cli.test.ts
 * Architecture Role: Unit tests for `parseArgs`, `findEngineCli`, `thresholdDivergences`,
 *   `summarize`, and `runCouplingGate` exported by `templates/consumer/run.mts`.
 * Dependencies & Triggers: Vitest (`npm run test:unit`); imports `templates/consumer/run.mts`.
 * Responsibilities:
 *   1. Verify CLI flag parsing (`--flag value`, `--flag=value`, `--engine-arg`,
 *      `--update-baseline`);
 *   2. Verify engine lookup precedence (`--engine` -> `AUTO_REFACTOR_ENGINE` -> ancestor walk);
 *   3. Verify threshold parity checks, JSON summary rendering, and `--coupling-gate` verdicts.
 * Exit Semantics & Design Rationale: Cleans every disposable `os.tmpdir()` workspace in `finally`
 *   and isolates process I/O via `RunnerIo` sinks.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { expect, test } from 'vitest';
import type { RunnerIo } from '../../../templates/consumer/run.mts' with {
    'resolution-mode': 'import',
};

// @lazy ESM .mts target requires dynamic import() from CommonJS-mode test files under Node16
const loadRunner = () => import('../../../templates/consumer/run.mts');

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [relPath, content] of Object.entries(files)) {
        const absPath = path.join(root, relPath);
        fs.mkdirSync(path.dirname(absPath), { recursive: true });
        fs.writeFileSync(absPath, content, 'utf8');
    }
}

function createFakeEngine(engineDir: string, apiSource?: string): string {
    const cliPath = path.join(engineDir, 'dist', 'index.js');
    writeFiles(engineDir, {
        'package.json': JSON.stringify({ name: 'auto-refactor', version: '0.4.0' }),
        'dist/index.js': '#!/usr/bin/env node\n',
        ...(apiSource !== undefined ? { 'dist/api.js': apiSource } : {}),
    });
    return cliPath;
}

function createCapturedIo(): {
    readonly io: RunnerIo;
    readonly outLines: string[];
    readonly errLines: string[];
} {
    const outLines: string[] = [];
    const errLines: string[] = [];
    return {
        io: {
            stdout: (chunk: string) => outLines.push(chunk),
            stderr: (chunk: string) => errLines.push(chunk),
        },
        outLines,
        errLines,
    };
}

test('parseArgs handles value flags, equals syntax, --engine-arg, and --update-baseline', async () => {
    const { parseArgs } = await loadRunner();
    const parsed = parseArgs([
        '--root',
        '/repo',
        '--config=/repo/ar.json',
        '--format=sarif',
        '--fail-on-severity',
        'error',
        '--engine-arg',
        '--exclude',
        '--engine-arg=dist',
        '--report-only',
        '--quiet',
        'extra-positional',
    ]);
    expect(parsed.root).toBe('/repo');
    expect(parsed.config).toBe('/repo/ar.json');
    expect(parsed.format).toBe('sarif');
    expect(parsed['fail-on-severity']).toBe('error');
    expect(parsed['engine-arg']).toEqual(['--exclude', 'dist']);
    expect(parsed['report-only']).toBe(true);
    expect(parsed.quiet).toBe(true);
    expect(parsed._).toEqual(['extra-positional']);

    expect(parseArgs(['--update-baseline'])['update-baseline']).toBe(true);
    expect(parseArgs(['--update-baseline', '--quiet'])['update-baseline']).toBe(true);
    expect(parseArgs(['--update-baseline', 'base.json'])['update-baseline']).toBe('base.json');
    expect(parseArgs(['--update-baseline=custom.json'])['update-baseline']).toBe('custom.json');
    expect(parseArgs(['--update-baseline='])['update-baseline']).toBe(true);
    expect(() => parseArgs(['--root'])).toThrow('missing value for --root');
    expect(() => parseArgs(['--engine-arg'])).toThrow('missing value for --engine-arg');
});

test('findEngineCli follows explicit -> env -> ancestor precedence and skips invalid candidates', async () => {
    const { findEngineCli } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-find-engine-'));
    try {
        const explicitCli = createFakeEngine(path.join(sandboxRoot, 'explicit-engine'));
        const envCli = createFakeEngine(path.join(sandboxRoot, 'env-engine'));
        const ancestorCli = createFakeEngine(path.join(sandboxRoot, 'auto-refactor'));
        const nestedProject = path.join(sandboxRoot, 'apps', 'sub', 'pkg');
        fs.mkdirSync(nestedProject, { recursive: true });
        writeFiles(sandboxRoot, {
            'wrong-name/package.json': JSON.stringify({ name: 'other-pkg' }),
            'wrong-name/dist/index.js': '// noop\n',
            'bad-json/package.json': '{ invalid',
            'bad-json/dist/index.js': '// noop\n',
        });

        expect(
            findEngineCli(path.join(sandboxRoot, 'explicit-engine'), nestedProject, {
                AUTO_REFACTOR_ENGINE: path.join(sandboxRoot, 'env-engine'),
            }),
        ).toBe(explicitCli);
        expect(
            findEngineCli(undefined, nestedProject, {
                AUTO_REFACTOR_ENGINE: path.join(sandboxRoot, 'env-engine'),
            }),
        ).toBe(envCli);
        expect(findEngineCli(undefined, nestedProject, {})).toBe(ancestorCli);

        const isolatedRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-find-miss-'));
        try {
            writeFiles(isolatedRoot, {
                'wrong-name/package.json': JSON.stringify({ name: 'other-pkg' }),
                'wrong-name/dist/index.js': '// noop\n',
                'bad-json/package.json': '{ invalid',
                'bad-json/dist/index.js': '// noop\n',
            });
            const deepDir = path.join(isolatedRoot, 'a', 'b', 'c', 'd', 'e', 'f', 'g');
            fs.mkdirSync(deepDir, { recursive: true });
            expect(
                findEngineCli(path.join(isolatedRoot, 'wrong-name'), isolatedRoot, {}),
            ).toBeNull();
            expect(findEngineCli(path.join(isolatedRoot, 'bad-json'), isolatedRoot, {})).toBeNull();
            expect(findEngineCli(undefined, deepDir, {})).toBeNull();
        } finally {
            fs.rmSync(isolatedRoot, { recursive: true, force: true });
        }
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test('thresholdDivergences catches global vs analyzer mismatches and summarize renders counts', async () => {
    const { summarize, thresholdDivergences } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-threshold-'));
    try {
        const alignedPath = path.join(sandboxRoot, 'aligned.json');
        const divergentPath = path.join(sandboxRoot, 'divergent.json');
        fs.writeFileSync(
            alignedPath,
            JSON.stringify({
                thresholds: { magicNumberMin: 3 },
                analyzers: { constants: { options: { magicNumberMin: 3 } } },
            }),
        );
        fs.writeFileSync(
            divergentPath,
            JSON.stringify({
                thresholds: { magicNumberMin: 3 },
                analyzers: { constants: { options: { magicNumberMin: 7 } } },
            }),
        );

        expect(thresholdDivergences(alignedPath)).toEqual([]);
        expect(thresholdDivergences(divergentPath)).toEqual([
            'magicNumberMin: thresholds=3 vs constants.options=7',
        ]);
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }

    expect(
        summarize({
            summary: {
                filesScanned: 12,
                issuesTotal: 4,
                bySeverity: { error: 1, warning: 2, info: 1 },
                suppressedCount: 1,
                disabledAnalyzers: ['rust-modern'],
                warnings: ['partial cache'],
            },
            issues: [
                { isNew: true },
                { isNew: true, suppression: { reason: 'ok' } },
                { isNew: false },
            ],
        }),
    ).toEqual([
        'files=12 issues=4 [error=1, warning=2, info=1] suppressed=1 ratchetNew=1',
        'skipped (disabled) analyzers: rust-modern',
        'note: partial cache',
    ]);
    expect(summarize({})).toEqual([
        'files=? issues=? [error=?, warning=?, info=?] suppressed=0 ratchetNew=0',
    ]);
});

test('runCouplingGate rejects missing files or missing engine api export', async () => {
    const { EXIT_USAGE_ERROR, runCouplingGate } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-cg-err-'));
    try {
        const engineCli = createFakeEngine(path.join(sandboxRoot, 'engine-no-api'));
        const beforeFile = path.join(sandboxRoot, 'before.ts');
        const afterFile = path.join(sandboxRoot, 'after.ts');
        fs.writeFileSync(beforeFile, 'export const oldVal = 1;\n');

        const missingBefore = createCapturedIo();
        expect(
            await runCouplingGate(
                { engineCli, beforeFile: path.join(sandboxRoot, 'nope.ts'), afterFile },
                missingBefore.io,
            ),
        ).toBe(EXIT_USAGE_ERROR);
        expect(missingBefore.errLines.join('')).toContain('compare-before file not found');

        const missingAfter = createCapturedIo();
        expect(await runCouplingGate({ engineCli, beforeFile, afterFile }, missingAfter.io)).toBe(
            EXIT_USAGE_ERROR,
        );
        expect(missingAfter.errLines.join('')).toContain('compare-after file not found');

        fs.writeFileSync(afterFile, 'export const newVal = 2;\n');
        const missingApi = createCapturedIo();
        expect(await runCouplingGate({ engineCli, beforeFile, afterFile }, missingApi.io)).toBe(
            EXIT_USAGE_ERROR,
        );
        expect(missingApi.errLines.join('')).toContain('missing computeIncrementalMetrics');
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test('runConsumerRunner --coupling-gate runs without config and maps PASSED/FAILED verdicts', async () => {
    const { EXIT_BLOCKING, EXIT_PASS, EXIT_USAGE_ERROR, runConsumerRunner } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-cg-ok-'));
    try {
        const engineDir = path.join(sandboxRoot, 'mock-engine');
        createFakeEngine(
            engineDir,
            [
                'export function computeIncrementalMetrics(oldText, newText, opts) {',
                '  if (opts?.maxCouplingDelta === 0) {',
                '    return { verdict: "FAILED", effectiveLocDelta: -5, couplingDelta: 3, rejectionRationale: "coupling spiked" };',
                '  }',
                '  return { verdict: "PASSED", effectiveLocDelta: -2, couplingDelta: 0 };',
                '}',
            ].join('\n'),
        );
        writeFiles(sandboxRoot, { 'before.ts': 'const x = 1;\n', 'after.ts': 'const x = 2;\n' });

        const baseArgs = [
            '--root',
            sandboxRoot,
            '--engine',
            engineDir,
            '--coupling-gate',
            '--compare-before',
            'before.ts',
            '--compare-after',
            'after.ts',
        ];
        const passCapture = createCapturedIo();
        expect(await runConsumerRunner(baseArgs, passCapture.io)).toBe(EXIT_PASS);
        expect(passCapture.outLines.join('')).toContain(
            'coupling-gate PASSED: locDelta=-2, couplingDelta=0',
        );

        const failCapture = createCapturedIo();
        expect(
            await runConsumerRunner([...baseArgs, '--max-coupling-delta', '0'], failCapture.io),
        ).toBe(EXIT_BLOCKING);
        expect(failCapture.errLines.join('')).toContain('coupling-gate FAILED: coupling spiked');

        const missingArgs = createCapturedIo();
        expect(
            await runConsumerRunner(['--root', sandboxRoot, '--coupling-gate'], missingArgs.io),
        ).toBe(EXIT_USAGE_ERROR);
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});
