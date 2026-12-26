/**
 * Module: Unit Tests — Test Runner Harness Sandbox Isolation & Exit Probes
 * File Path: tests/unit/governance/validate-test-runner-harness.test.ts
 * Architecture Role: Self-test suite verifying `scripts/common/test-runner-harness.ts` sandbox
 *   directory isolation, fixture persistence, teardown guarantee, and child-process exit-1 failure
 *   semantics across the compiled CommonJS output `scripts/dist/common/test-runner-harness.js`.
 * Dependencies & Triggers: Vitest unit suite; imports TS helpers from
 *   `scripts/common/test-runner-harness.ts`, `resolvePackageRoot` from `scripts/common/runner-process.ts`,
 *   and `rmSyncWithRetry` from `scripts/lib/resilient-fs-cleanup.ts`.
 * Responsibilities:
 *   1. Assert sandbox temp dir creation, fixture deployment, and guaranteed teardown.
 *   2. Assert fail-fast `TypeError` on missing `run` callback and no-op safety for empty cleanups.
 *   3. Spawn compiled `scripts/dist/common/test-runner-harness.js` in isolated child processes to
 *      prove `runEntry`, `reportFailure`, and `cleanup-throws` preservation of root errors.
 * Exit Semantics & Design Rationale: Spawns real child processes under `os.tmpdir()` and cleans
 *   temporary probe scripts via `rmSyncWithRetry` in `finally` blocks.
 */

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { resolvePackageRoot } from '../../../scripts/common/runner-process';
import {
    cleanupTempDir,
    createTempTestDir,
    runValidationSuite,
    type ValidationSuiteOptions,
} from '../../../scripts/common/test-runner-harness';
import { rmSyncWithRetry } from '../../../scripts/lib/resilient-fs-cleanup';

interface ExitProbeCase {
    readonly name: string;
    readonly call: string;
    readonly expectToken?: string;
    readonly rejectToken?: string;
}

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = resolvePackageRoot(HERE_DIR);
const COMPILED_HARNESS = path.join(
    AUTO_ROOT,
    'scripts',
    'dist',
    'common',
    'test-runner-harness.js',
);
const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());

describe('Test Runner Harness Isolation & Exit Contracts', () => {
    it('creates isolated sandbox tempDir, writes initial/extra fixtures, and cleans up after run', async () => {
        let recordedSandboxDir = '';

        await runValidationSuite({
            name: 'test-runner-harness-isolation',
            fixtures: {
                'test-file.txt': 'hello sandbox',
                'nested/file.txt': ['line 1', 'line 2'],
            },
            run: ({ tempDir, deploy }) => {
                recordedSandboxDir = tempDir;
                expect(tempDir.startsWith(os.tmpdir())).toBe(true);
                expect(fs.existsSync(path.join(tempDir, 'test-file.txt'))).toBe(true);
                expect(fs.readFileSync(path.join(tempDir, 'test-file.txt'), 'utf8')).toBe(
                    'hello sandbox',
                );
                expect(fs.readFileSync(path.join(tempDir, 'nested/file.txt'), 'utf8')).toBe(
                    'line 1\nline 2',
                );

                deploy({ 'added/extra.txt': 'late fixture' });
                expect(fs.readFileSync(path.join(tempDir, 'added/extra.txt'), 'utf8')).toBe(
                    'late fixture',
                );
            },
        });

        expect(recordedSandboxDir.length).toBeGreaterThan(0);
        expect(fs.existsSync(recordedSandboxDir)).toBe(false);
    });

    it('cleans up even when suite throws, handles empty paths safely, and rejects invalid run callback', async () => {
        let leakedDir = '';
        await expect(
            runValidationSuite({
                name: 'test-runner-harness-throw',
                fixtures: { 'probe.txt': 'content' },
                run: ({ tempDir }) => {
                    leakedDir = tempDir;
                    throw new Error('intentional suite assertion failure');
                },
            }),
        ).rejects.toThrow('intentional suite assertion failure');
        expect(fs.existsSync(leakedDir)).toBe(false);

        cleanupTempDir(undefined);
        cleanupTempDir('');
        cleanupTempDir(path.join(SANDBOX_ROOT, `missing-${process.pid}-${Date.now()}`));

        const directDir = createTempTestDir('ar/harness:unit');
        expect(fs.existsSync(directDir)).toBe(true);
        cleanupTempDir(directDir);
        expect(fs.existsSync(directDir)).toBe(false);

        const malformed = {
            name: 'bad',
            run: 'not-a-function',
        } as unknown as ValidationSuiteOptions;
        await expect(runValidationSuite(malformed)).rejects.toThrow(TypeError);
    });

    it('terminates child processes with exit 1, suite name, cleanup, and primary failure preserved', () => {
        expect(fs.existsSync(COMPILED_HARNESS)).toBe(true);
        const normalizedHarnessPath = COMPILED_HARNESS.replace(/\\/g, '\\\\');

        const exitProbes: readonly ExitProbeCase[] = [
            {
                name: 'probe-runEntry',
                call: "runEntry('probe-runEntry', async () => { throw new Error('probe'); })",
                expectToken: 'probe',
            },
            {
                name: 'probe-reportFailure',
                call: "reportFailure('probe-reportFailure', () => console.log('cleanup-ran'))(new Error('probe'))",
                expectToken: 'cleanup-ran',
            },
            {
                name: 'probe-cleanup-throws',
                call: "reportFailure('probe-cleanup-throws', () => { throw new Error('teardown'); })(new Error('probe'))",
                expectToken: 'probe',
                rejectToken: 'teardown',
            },
        ];

        for (const probe of exitProbes) {
            const probePath = path.join(
                SANDBOX_ROOT,
                `${probe.name}-${process.pid}-${Date.now()}.cjs`,
            );
            try {
                fs.writeFileSync(
                    probePath,
                    [
                        "'use strict';",
                        `const { runEntry, reportFailure } = require('${normalizedHarnessPath}');`,
                        `${probe.call};`,
                    ].join('\n'),
                    'utf8',
                );
                const outcome = spawnSync(process.execPath, [probePath], { encoding: 'utf8' });
                expect(outcome.status, probe.name).toBe(1);
                const seen = `${outcome.stdout}${outcome.stderr}`;
                expect(seen).toContain(probe.name);
                if (probe.expectToken) {
                    expect(seen).toContain(probe.expectToken);
                }
                if (probe.rejectToken) {
                    expect(seen).not.toContain(probe.rejectToken);
                }
            } finally {
                rmSyncWithRetry(probePath, { recursive: false, force: true });
            }
        }
    });
});
