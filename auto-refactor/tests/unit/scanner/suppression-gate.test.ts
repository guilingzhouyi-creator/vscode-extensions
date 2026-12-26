/**
 * Module: Unit Tests — Suppression Gate Verdict Contract
 * File Path: tests/unit/scanner/suppression-gate.test.ts
 * Architecture Role: Contract lock for `failOnSeverity` against declarative suppressions:
 *   a finding matched by a suppression remains visible and marked `isNew` in the report for
 *   auditing while being excluded from gate failure counting, whereas the same finding without
 *   a suppression fails the gate.
 * Dependencies & Triggers: Vitest suite; loads built runtime `dist/api` (`scan`,
 *   `scanAndRender`) and drives two isolated temporary projects differing only in suppression
 *   config.
 * Responsibilities:
 *   1. Freeze a baseline over a fixture with three magic numbers, grow the line to four;
 *   2. Assert the suppressed tree exits 0 with the new finding still visible and suppressed;
 *   3. Assert the unsuppressed control tree exits 1 under the same `failOnSeverity` threshold.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` directories verified against
 *   canonical temp root before cleanup in `afterAll`.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import type { ScanOptions } from '../../../src/api';

const requireFromHere = createRequire(import.meta.url);
const { scan, scanAndRender } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());
const SUPPRESS_PREFIX = 'ar-suppress-gate-';
const CONTROL_PREFIX = 'ar-control-gate-';
const createdDirs: Array<{ dir: string; prefix: string }> = [];

const BASE_CONFIG = {
    include: ['src/**/*.ts'],
    analyzers: { constants: { enabled: true, options: { magicNumberMin: 3 } } },
};

function makeSandboxDir(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(SANDBOX_ROOT, prefix));
    createdDirs.push({ dir, prefix });
    return dir;
}

function removeOwnedSandbox(targetDir: string, prefix: string): void {
    if (!targetDir || !fs.existsSync(targetDir)) return;
    const resolved = path.resolve(targetDir);
    if (
        resolved === path.parse(resolved).root ||
        path.dirname(resolved) !== SANDBOX_ROOT ||
        !path.basename(resolved).startsWith(prefix) ||
        fs.lstatSync(resolved).isSymbolicLink()
    ) {
        throw new Error(`Refusing unsafe cleanup outside temp root: ${resolved}`);
    }
    fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
}

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [name, content] of Object.entries(files)) {
        const abs = path.join(root, name);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, content, 'utf8');
    }
}

function optionsFor(root: string, extra: Partial<ScanOptions> = {}): ScanOptions {
    return {
        root,
        configFile: path.join(root, 'auto-refactor.config.json'),
        cache: false,
        daemon: 'off',
        workers: 1,
        respectGitignore: false,
        logLevel: 'silent',
        ...extra,
    };
}

async function checkGateExit(root: string, suppressed: boolean): Promise<number> {
    const baseline = path.join(root, 'gate-baseline.json');
    const out = path.join(root, 'gate-report.json');
    writeFiles(root, { 'src/a.ts': 'export const table = [11, 7, 500];\n' });
    await scan(optionsFor(root, { updateBaseline: baseline, baselineGranularity: 'id' }));
    writeFiles(root, { 'src/a.ts': 'export const table = [11, 7, 500, 999];\n' });

    const ratchetOptions: Partial<ScanOptions> = { baseline, baselineGranularity: 'id' };
    const report = await scan(optionsFor(root, ratchetOptions));
    const flagged = report.issues.filter((issue) => issue.isNew === true);

    expect(flagged.length).toBeGreaterThan(0);
    expect(flagged.every((issue) => Boolean(issue.suppression))).toBe(suppressed);

    return scanAndRender(
        optionsFor(root, {
            ...ratchetOptions,
            format: 'json',
            out,
            failOnSeverity: 'warning',
        }),
    );
}

describe('Suppression Gate Verdict Contract', () => {
    afterAll(() => {
        for (const entry of createdDirs) {
            removeOwnedSandbox(entry.dir, entry.prefix);
        }
    });

    it('keeps the gate green when new findings are suppressed while failing the unsuppressed control', async () => {
        const suppressRoot = makeSandboxDir(SUPPRESS_PREFIX);
        const controlRoot = makeSandboxDir(CONTROL_PREFIX);

        writeFiles(suppressRoot, {
            'auto-refactor.config.json': JSON.stringify(
                {
                    ...BASE_CONFIG,
                    suppressions: [
                        {
                            matchRule: 'magic-number',
                            reason: 'fixture: the review board accepted this literal set',
                        },
                    ],
                },
                null,
                2,
            ),
        });
        writeFiles(controlRoot, {
            'auto-refactor.config.json': JSON.stringify(BASE_CONFIG, null, 2),
        });

        expect(await checkGateExit(suppressRoot, true)).toBe(0);
        expect(await checkGateExit(controlRoot, false)).toBe(1);
    });
});
