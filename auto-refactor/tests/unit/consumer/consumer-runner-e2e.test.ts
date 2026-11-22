/**
 * Module: Unit & E2E Test — Consumer Runner Orchestration & Standalone ESM Parity
 * File Path: tests/unit/consumer/consumer-runner-e2e.test.ts
 * Architecture Role: Verifies `runConsumerRunner` scan orchestration, fail-closed validation,
 *   standalone ESM artifact compilation, and end-to-end execution against `dist/index.js`.
 * Dependencies & Triggers: Vitest (`npm run test:unit`); imports `templates/consumer/run.mts`,
 *   transpiles to a disposable `.mjs` via `typescript`, and spawns Node against `dist/index.js`.
 * Responsibilities:
 *   1. Assert fail-closed validation (missing root/config/engine, bad flags, threshold parity);
 *   2. Assert `scan` CLI argument assembly, baseline updates, `--report-only`, and `--quiet`;
 *   3. Assert standalone `.mjs` compilation (shebang, built-in-only imports) and
 *      real-engine parity.
 * Exit Semantics & Design Rationale: Cleans every disposable `os.tmpdir()` directory in `finally`
 *   and avoids touching the tracked `templates/consumer/run.mjs` artifact during unit runs.
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import ts from 'typescript';
import { expect, test } from 'vitest';
import type { RunnerIo } from '../../../templates/consumer/run.mts' with {
    'resolution-mode': 'import',
};

type EngineSpawnResult = ReturnType<NonNullable<RunnerIo['spawnEngine']>>;

// @lazy ESM .mts target requires dynamic import() from CommonJS-mode test files under Node16
const loadRunner = () => import('../../../templates/consumer/run.mts');

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '..', '..', '..');
const SOURCE_RUNNER_PATH = path.join(AUTO_REFACTOR_ROOT, 'templates', 'consumer', 'run.mts');
const ENGINE_DIST_CLI = path.join(AUTO_REFACTOR_ROOT, 'dist', 'index.js');

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [relPath, content] of Object.entries(files)) {
        const absPath = path.join(root, relPath);
        fs.mkdirSync(path.dirname(absPath), { recursive: true });
        fs.writeFileSync(absPath, content, 'utf8');
    }
}

function createFakeEngine(engineDir: string): void {
    writeFiles(engineDir, {
        'package.json': JSON.stringify({ name: 'auto-refactor', version: '0.4.0' }),
        'dist/index.js': '#!/usr/bin/env node\n',
    });
}

function createCapturedIo(overrides: Omit<RunnerIo, 'stdout' | 'stderr'> = {}): {
    readonly io: RunnerIo;
    readonly outLines: string[];
    readonly errLines: string[];
} {
    const outLines: string[] = [];
    const errLines: string[] = [];
    return {
        io: {
            ...overrides,
            stdout: (chunk: string) => outLines.push(chunk),
            stderr: (chunk: string) => errLines.push(chunk),
        },
        outLines,
        errLines,
    };
}

function compileRunnerModule(targetDir: string): string {
    const sourceText = fs.readFileSync(SOURCE_RUNNER_PATH, 'utf8');
    const output = ts.transpileModule(sourceText, {
        compilerOptions: {
            target: ts.ScriptTarget.ES2022,
            module: ts.ModuleKind.Node16,
            moduleResolution: ts.ModuleResolutionKind.Node16,
            strict: true,
        },
        fileName: 'run.mts',
        reportDiagnostics: true,
    });
    expect(output.diagnostics ?? []).toEqual([]);
    fs.mkdirSync(targetDir, { recursive: true });
    const outPath = path.join(targetDir, 'run.mjs');
    fs.writeFileSync(outPath, output.outputText, 'utf8');
    return outPath;
}

function runCompiledRunner(
    compiledRunner: string,
    projectDir: string,
    args: readonly string[],
): ReturnType<typeof spawnSync> {
    return spawnSync(
        process.execPath,
        [compiledRunner, '--engine', AUTO_REFACTOR_ROOT, '--root', projectDir, ...args],
        { encoding: 'utf8' },
    );
}

test('runConsumerRunner rejects invalid args, missing config, and divergent thresholds', async () => {
    const { EXIT_USAGE_ERROR, runConsumerRunner } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-orch-err-'));
    try {
        const capture = createCapturedIo();
        expect(await runConsumerRunner(['--root'], capture.io)).toBe(EXIT_USAGE_ERROR);
        expect(
            await runConsumerRunner(['--root', path.join(sandboxRoot, 'missing')], capture.io),
        ).toBe(EXIT_USAGE_ERROR);
        expect(await runConsumerRunner(['--root', sandboxRoot], capture.io)).toBe(EXIT_USAGE_ERROR);

        writeFiles(sandboxRoot, {
            '.auto-refactor/config.json': JSON.stringify({
                thresholds: { magicNumberMin: 3 },
                analyzers: { constants: { options: { magicNumberMin: 9 } } },
            }),
        });
        expect(
            await runConsumerRunner(['--root', sandboxRoot, '--format', 'xml'], capture.io),
        ).toBe(EXIT_USAGE_ERROR);
        expect(
            await runConsumerRunner(
                ['--root', sandboxRoot, '--baseline-granularity', 'file'],
                capture.io,
            ),
        ).toBe(EXIT_USAGE_ERROR);
        expect(
            await runConsumerRunner(
                ['--root', sandboxRoot, '--fail-on-severity', 'fatal'],
                capture.io,
            ),
        ).toBe(EXIT_USAGE_ERROR);
        expect(
            await runConsumerRunner(
                ['--root', sandboxRoot, '--check-threshold-parity'],
                capture.io,
            ),
        ).toBe(EXIT_USAGE_ERROR);
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test('runConsumerRunner handles missing engine opt-in and spawn failures', async () => {
    const { EXIT_PASS, EXIT_USAGE_ERROR, runConsumerRunner } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-orch-eng-'));
    try {
        writeFiles(sandboxRoot, { '.auto-refactor/config.json': '{}' });
        const missingDir = path.join(sandboxRoot, 'absent-engine');

        const blocked = createCapturedIo();
        expect(
            await runConsumerRunner(['--root', sandboxRoot, '--engine', missingDir], blocked.io),
        ).toBe(EXIT_USAGE_ERROR);

        const skipped = createCapturedIo();
        expect(
            await runConsumerRunner(
                ['--root', sandboxRoot, '--engine', missingDir, '--allow-missing-engine'],
                skipped.io,
            ),
        ).toBe(EXIT_PASS);
        expect(skipped.outLines.join('')).toContain('--allow-missing-engine');

        const engineDir = path.join(sandboxRoot, 'engine');
        createFakeEngine(engineDir);
        const spawnErrIo = createCapturedIo({
            spawnEngine: (): EngineSpawnResult => ({ status: null, error: new Error('ENOENT') }),
        });
        expect(
            await runConsumerRunner(['--root', sandboxRoot, '--engine', engineDir], spawnErrIo.io),
        ).toBe(EXIT_USAGE_ERROR);
        expect(spawnErrIo.errLines.join('')).toContain('failed to spawn engine: ENOENT');
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test('runConsumerRunner assembles scan args and prints JSON summary', async () => {
    const { EXIT_PASS, runConsumerRunner } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-orch-scan-'));
    try {
        const engineDir = path.join(sandboxRoot, 'engine');
        createFakeEngine(engineDir);
        writeFiles(sandboxRoot, {
            '.auto-refactor/config.json': '{}',
            '.auto-refactor/baseline.json': '{"groups":[]}',
        });
        const recordedCalls: Array<readonly string[]> = [];
        const outFile = path.join(sandboxRoot, '.auto-refactor', 'report.json');
        const runnerIo = createCapturedIo({
            spawnEngine: (_execPath: string, args: readonly string[]): EngineSpawnResult => {
                recordedCalls.push(args);
                fs.writeFileSync(
                    outFile,
                    JSON.stringify({ summary: { filesScanned: 2, issuesTotal: 0 } }),
                );
                return { status: 0 };
            },
        });

        const scanExit = await runConsumerRunner(
            [
                '--root',
                path.basename(sandboxRoot),
                '--engine',
                engineDir,
                '--engine-arg=--workers=2',
            ],
            { ...runnerIo.io, cwd: path.dirname(sandboxRoot) },
        );
        expect(scanExit).toBe(EXIT_PASS);
        expect(recordedCalls[0]).toContain('--baseline');
        expect(recordedCalls[0]).toContain('--fail-on-severity');
        expect(recordedCalls[0]).toContain('--workers=2');
        expect(runnerIo.outLines.join('')).toContain('files=2 issues=0');
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test('runConsumerRunner updates baseline, honors --quiet, and ignores bad JSON reports', async () => {
    const { EXIT_PASS, runConsumerRunner } = await loadRunner();
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-orch-update-'));
    try {
        const engineDir = path.join(sandboxRoot, 'engine');
        createFakeEngine(engineDir);
        writeFiles(sandboxRoot, { '.auto-refactor/config.json': '{}' });
        const recordedCalls: Array<readonly string[]> = [];
        const outFile = path.join(sandboxRoot, '.auto-refactor', 'report.json');
        const updateIo = createCapturedIo({
            spawnEngine: (_execPath: string, args: readonly string[]): EngineSpawnResult => {
                recordedCalls.push(args);
                fs.writeFileSync(outFile, '{malformed');
                return { status: 0 };
            },
        });

        const updateExit = await runConsumerRunner(
            ['--root', sandboxRoot, '--engine', engineDir, '--update-baseline', '--quiet'],
            updateIo.io,
        );
        expect(updateExit).toBe(EXIT_PASS);
        expect(recordedCalls[0]).toContain('--update-baseline');
        expect(recordedCalls[0]).not.toContain('--fail-on-severity');
        expect(updateIo.outLines.join('')).toContain('baseline written:');
        expect(updateIo.outLines.join('')).not.toContain('report:');
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test('compiled standalone ESM artifact has a shebang and imports only Node built-ins', () => {
    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-e2e-compiled-'));
    try {
        const compiledRunner = compileRunnerModule(path.join(sandboxRoot, 'artifact'));
        const emitted = fs.readFileSync(compiledRunner, 'utf8');
        expect(emitted.startsWith('#!/usr/bin/env node\n')).toBe(true);
        const importTargets = Array.from(
            emitted.matchAll(/^\s*import\s+[^'"]*['"]([^'"]+)['"]/gm),
            (match) => match[1],
        );
        expect(importTargets.length).toBeGreaterThan(0);
        for (const target of importTargets) {
            expect(target.startsWith('node:')).toBe(true);
        }
    } finally {
        fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
});

test.skipIf(!fs.existsSync(ENGINE_DIST_CLI))(
    'compiled standalone runner enforces --coupling-gate against real dist engine',
    async () => {
        const { EXIT_BLOCKING, EXIT_PASS } = await loadRunner();
        const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-e2e-cg-'));
        try {
            const compiledRunner = compileRunnerModule(path.join(sandboxRoot, 'artifact'));
            const projectDir = path.join(sandboxRoot, 'consumer-project');
            const oldFile = path.join(projectDir, 'old.ts');
            const newFile = path.join(projectDir, 'new.ts');
            const cleanFile = path.join(projectDir, 'clean.ts');

            const oldLines = ["import { A } from 'pkg-a';"];
            for (let i = 0; i < 12; i++) oldLines.push(`const keep${i} = ${i};`);
            writeFiles(projectDir, {
                'old.ts': oldLines.join('\n'),
                'new.ts': [
                    "import { A } from 'pkg-a';",
                    "import { B } from 'pkg-b';",
                    "import { C } from 'pkg-c';",
                    'export const nextVal = 1;',
                ].join('\n'),
                'clean.ts': "import { A } from 'pkg-a';\nexport const okVal = 1;\n",
            });

            const failed = runCompiledRunner(compiledRunner, projectDir, [
                '--coupling-gate',
                '--compare-before',
                oldFile,
                '--compare-after',
                newFile,
            ]);
            expect(failed.status).toBe(EXIT_BLOCKING);
            expect(String(failed.stderr)).toContain('coupling-gate FAILED');

            const passed = runCompiledRunner(compiledRunner, projectDir, [
                '--coupling-gate',
                '--compare-before',
                oldFile,
                '--compare-after',
                cleanFile,
            ]);
            expect(passed.status).toBe(EXIT_PASS);
            expect(String(passed.stdout)).toContain('coupling-gate PASSED');
        } finally {
            fs.rmSync(sandboxRoot, { recursive: true, force: true });
        }
    },
);
