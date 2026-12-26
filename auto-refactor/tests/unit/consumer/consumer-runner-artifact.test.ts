/**
 * Module: Integration Test — Shipped Consumer Runner Template
 * File Path: tests/unit/consumer/consumer-runner-artifact.test.ts
 * Architecture Role: Exercises the standalone ESM template through its public CLI.
 * Dependencies & Triggers: Vitest after `npm run build`; spawns the copied template against dist.
 * Responsibilities: Verify scan output, report-only, engine arguments, baseline ratchet, and exits.
 * Exit Semantics & Design Rationale: Isolated fixtures exercise the file distributed to consumers.
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { expect, test } from 'vitest';

const ENGINE_ROOT = path.resolve(__dirname, '..', '..', '..');
const ENGINE_CLI = path.join(ENGINE_ROOT, 'dist', 'index.js');
const RUNNER_ARTIFACT = path.join(ENGINE_ROOT, 'templates', 'consumer', 'run.mjs');
const CONFIG_FILE = path.join('.auto-refactor', 'config.json');
const BASELINE_FILE = path.join('.auto-refactor', 'baseline.json');
const REPORT_FILE = 'report.json';
const CLI_TIMEOUT_MS = 15_000;
const TEST_TIMEOUT_MS = 60_000;
const SCAN_ARGS = ['--fail-on-severity', 'warning', '--out', REPORT_FILE];
const CONFIG = {
    include: ['**/*.py'],
    analyzers: {
        constants: { enabled: false },
        'large-file': { enabled: false },
        complexity: { enabled: false },
        hygiene: { enabled: true },
        simplify: { enabled: true },
        'python-modern': { enabled: true },
    },
};

/** Run an isolated consumer project with a copy of the shipped template. */
async function withConsumerProject(
    verify: (projectDir: string, runnerPath: string) => void,
): Promise<void> {
    const projectDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-consumer-artifact-'));
    try {
        const runnerPath = path.join(projectDir, '.auto-refactor', 'run.mjs');
        fs.mkdirSync(path.dirname(runnerPath), { recursive: true });
        fs.copyFileSync(RUNNER_ARTIFACT, runnerPath);
        fs.writeFileSync(path.join(projectDir, CONFIG_FILE), JSON.stringify(CONFIG));
        fs.writeFileSync(path.join(projectDir, 'probe.py'), 'def empty_impl():\n    pass\n');
        verify(projectDir, runnerPath);
    } finally {
        await fs.promises.rm(projectDir, { recursive: true, force: true, maxRetries: 6 });
    }
}

/** Execute the standalone CLI with an explicit engine and isolated process environment. */
function invokeRunner(projectDir: string, runnerPath: string, args: readonly string[]) {
    const env = { ...process.env };
    delete env.AUTO_REFACTOR_ENGINE;
    const outcome = spawnSync(process.execPath, [runnerPath, '--engine', ENGINE_ROOT, ...args], {
        cwd: projectDir,
        env,
        encoding: 'utf8',
        timeout: CLI_TIMEOUT_MS,
    });
    if (outcome.error) throw outcome.error;
    return outcome;
}

test.skipIf(!fs.existsSync(ENGINE_CLI))(
    'shipped runner writes a report, honors report-only, and forwards engine arguments',
    async () => {
        await withConsumerProject((projectDir, runnerPath) => {
            const blocked = invokeRunner(projectDir, runnerPath, SCAN_ARGS);
            expect(blocked.status, blocked.stderr).toBe(1);
            expect(fs.existsSync(path.join(projectDir, REPORT_FILE))).toBe(true);
            expect(blocked.stdout).toContain('ratchetNew=');

            const reportOnly = invokeRunner(projectDir, runnerPath, [
                ...SCAN_ARGS,
                '--report-only',
            ]);
            expect(reportOnly.status, reportOnly.stderr).toBe(0);

            const excluded = invokeRunner(projectDir, runnerPath, [
                ...SCAN_ARGS,
                '--report-only',
                '--engine-arg=--exclude',
                '--engine-arg=probe.py',
            ]);
            expect(excluded.status, excluded.stderr).toBe(0);
            const report: unknown = JSON.parse(
                fs.readFileSync(path.join(projectDir, REPORT_FILE), 'utf8'),
            );
            expect(report).toMatchObject({ summary: { filesScanned: 0 } });
        });
    },
    TEST_TIMEOUT_MS,
);

test.skipIf(!fs.existsSync(ENGINE_CLI))(
    'shipped runner freezes a grouped baseline and blocks a new violation',
    async () => {
        await withConsumerProject((projectDir, runnerPath) => {
            const freeze = invokeRunner(projectDir, runnerPath, [
                '--update-baseline',
                '--baseline',
                BASELINE_FILE,
            ]);
            expect(freeze.status, freeze.stderr).toBe(0);
            const baseline: unknown = JSON.parse(
                fs.readFileSync(path.join(projectDir, BASELINE_FILE), 'utf8'),
            );
            expect(baseline).toMatchObject({
                granularity: 'grouped',
                groups: expect.arrayContaining([expect.anything()]),
            });

            const ratcheted = invokeRunner(projectDir, runnerPath, SCAN_ARGS);
            expect(ratcheted.status, ratcheted.stderr).toBe(0);
            expect(ratcheted.stdout).toContain('ratchetNew=0');

            fs.writeFileSync(
                path.join(projectDir, 'regression.py'),
                'def other_empty():\n    pass\n',
            );
            const regression = invokeRunner(projectDir, runnerPath, SCAN_ARGS);
            expect(regression.status, regression.stderr).toBe(1);
        });
    },
    TEST_TIMEOUT_MS,
);

test.skipIf(!fs.existsSync(ENGINE_CLI))(
    'shipped runner enforces missing engine, threshold parity, and missing config exits',
    async () => {
        await withConsumerProject((projectDir, runnerPath) => {
            const missingEngineArgs = ['--engine', path.join(projectDir, 'missing-engine')];
            expect(invokeRunner(projectDir, runnerPath, missingEngineArgs).status).toBe(2);
            const allowed = invokeRunner(projectDir, runnerPath, [
                ...missingEngineArgs,
                '--allow-missing-engine',
            ]);
            expect(allowed.status, allowed.stderr).toBe(0);

            fs.writeFileSync(
                path.join(projectDir, CONFIG_FILE),
                JSON.stringify({
                    ...CONFIG,
                    thresholds: { magicNumberMin: 3 },
                    analyzers: {
                        ...CONFIG.analyzers,
                        constants: { enabled: true, options: { magicNumberMin: 7 } },
                    },
                }),
            );
            const divergent = invokeRunner(projectDir, runnerPath, ['--check-threshold-parity']);
            expect(divergent.status).toBe(2);
            expect(divergent.stderr).toContain('magicNumberMin');
            const noConfig = invokeRunner(projectDir, runnerPath, ['--config', 'missing.json']);
            expect(noConfig.status).toBe(2);
        });
    },
    TEST_TIMEOUT_MS,
);

test.skipIf(!fs.existsSync(ENGINE_CLI))(
    'shipped runner enforces --coupling-gate exit codes and rationale',
    async () => {
        await withConsumerProject((projectDir, runnerPath) => {
            const oldFile = path.join(projectDir, 'old-impl.ts');
            const newFile = path.join(projectDir, 'new-impl.ts');
            const cleanFile = path.join(projectDir, 'clean-impl.ts');
            const oldLines = ["import { A } from 'pkg-a';", "import { B } from 'pkg-b';"];
            for (let i = 0; i < 520; i++) oldLines.push(`const v${i} = ${i};`);
            fs.writeFileSync(oldFile, oldLines.join('\n'));
            fs.writeFileSync(
                newFile,
                `${['pkg-a', 'pkg-b', 'pkg-c', 'pkg-d', 'pkg-e', 'pkg-f'].map((p, i) => `import { M${i} } from '${p}';`).join('\n')}\nexport function run(): void {}\n`,
            );
            fs.writeFileSync(
                cleanFile,
                "import { A } from 'pkg-a';\nexport function run(): void {}\n",
            );
            const failOut = invokeRunner(projectDir, runnerPath, [
                '--coupling-gate',
                '--compare-before',
                oldFile,
                '--compare-after',
                newFile,
            ]);
            expect(failOut.status).toBe(1);
            expect(failOut.stderr).toContain('coupling-gate FAILED');
            expect(failOut.stderr).toContain('Anti-pattern rejected');
            const passOut = invokeRunner(projectDir, runnerPath, [
                '--coupling-gate',
                '--compare-before',
                oldFile,
                '--compare-after',
                cleanFile,
            ]);
            expect(passOut.status, passOut.stderr).toBe(0);
            expect(passOut.stdout).toContain('coupling-gate PASSED');
        });
    },
    TEST_TIMEOUT_MS,
);
