/**
 * Module: Unit Test — Diff Daemon Incremental Round-Trip (D7)
 * File Path: tests/unit/diff/diff-daemon-roundtrip.test.ts
 * Architecture Role: Verifies live background daemon warm incremental diff execution matches
 *   the cold `scan()` oracle and reports `daemonUsed=true` and `diffIncremental >= 1`.
 * Dependencies & Triggers: Consumes vitest, `./diff-equivalence-helpers`, and `dist/index.js`;
 *   executed via `vitest run` or `npm run validate-diff`.
 * Responsibilities: Start an isolated daemon under `os.tmpdir()` with isolated
 *   `AUTO_REFACTOR_REGISTRY_DIR`, warm L2 cache, edit `src/big.ts`, assert cold parity and
 *   incremental stats, and stop the daemon cleanly in `finally`.
 * Exit Semantics & Design Rationale: Unconditionally terminates the spawned daemon and
 *   restores environment overrides even if assertions fail.
 */

import { spawnSync } from 'child_process';
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { describe, expect, it } from 'vitest';
import {
    CLI_ENTRY,
    CONFIG_NAME,
    FILE_BIG,
    buildBigBaselineContent,
    diffApi,
    applyIncrementalEnv,
    makeScanOptions,
    normalizeReport,
    removeOwnedDir,
    setEnvVar,
    setupCorpusWorkspace,
    stopCorpusDaemon,
} from './diff-equivalence-helpers';

const { scan, scanDiff } = diffApi;

async function runDaemonIncrementalRoundtrip() {
    const baseContent = buildBigBaselineContent();
    const osBase = fs.realpathSync(os.tmpdir());
    const scratchDir = fs.mkdtempSync(path.join(osBase, 'ar-diff-d7-'));
    const corpusDir = setupCorpusWorkspace('ar-diff-d7-corpus-', baseContent);
    const cacheDir = path.join(scratchDir, 'cache');
    const registryDir = path.join(scratchDir, 'registry');
    fs.mkdirSync(registryDir, { recursive: true });

    const prevRegistry = process.env.AUTO_REFACTOR_REGISTRY_DIR;
    process.env.AUTO_REFACTOR_REGISTRY_DIR = registryDir;
    const restoreIncremental = applyIncrementalEnv();

    try {
        const startResult = spawnSync(
            process.execPath,
            [CLI_ENTRY, 'daemon', 'start', '--root', corpusDir],
            { stdio: 'ignore' },
        );

        const daemonOptions = {
            root: corpusDir,
            configFile: path.join(corpusDir, CONFIG_NAME),
            format: 'json' as const,
            logLevel: 'silent' as const,
            daemon: 'on' as const,
            cache: true,
            cacheDir,
        };
        await scanDiff([], daemonOptions);

        const editedContent = baseContent.replaceAll(
            '  const LIMIT0 = 100;',
            '  const LIMIT0 = 999;',
        );
        fs.writeFileSync(path.join(corpusDir, FILE_BIG), editedContent, 'utf8');

        const coldReport = await scan(makeScanOptions(corpusDir));
        const diffResult = await scanDiff(
            [
                {
                    kind: 'full',
                    filePath: FILE_BIG,
                    oldContent: baseContent,
                    newContent: editedContent,
                },
            ],
            daemonOptions,
        );
        return { startStatus: startResult.status, coldReport, diffResult };
    } finally {
        stopCorpusDaemon(corpusDir);
        setEnvVar('AUTO_REFACTOR_REGISTRY_DIR', prevRegistry);
        restoreIncremental();
        removeOwnedDir(corpusDir, 'ar-diff-d7-corpus-');
        removeOwnedDir(scratchDir, 'ar-diff-d7-');
    }
}

describe('Diff Daemon Incremental Round-Trip (D7)', () => {
    it('D7: serves warm incremental diff from isolated daemon matching cold oracle', async () => {
        const outcome = await runDaemonIncrementalRoundtrip();
        expect(outcome.startStatus).toBe(0);
        expect(normalizeReport(outcome.diffResult.report)).toBe(
            normalizeReport(outcome.coldReport),
        );
        expect(outcome.diffResult.stats.daemonUsed).toBe(true);
        expect(outcome.diffResult.stats.diffIncremental).toBeGreaterThanOrEqual(1);
        expect(outcome.diffResult.stats.diffFull).toBe(0);
    });
});
