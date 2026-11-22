/**
 * Module: Verification Harness — Self-Refactor Self-Refactoring & Delta Measurement
 * File Path: scripts/validate-self-refactor.ts
 * Architecture Role: Verifies zero critical debt, net high-debt reduction, eight-pillar and
 *   ten-dimensional bounds, public API compatibility (`scan`, `scanAndRender`,
 *   `createPraxisDiffGovernanceService`), and Before/After/Delta accounting.
 * Dependencies & Triggers: Loads `dist/cli/run-self-audit`, `dist/api`, `resilient-fs-cleanup`,
 *   and `./lib/self-audit-assertions` + `./lib/self-refactor-assertions` from package `ROOT`.
 * Responsibilities:
 *   1. Reuse fresh valid canonical baseline or run isolated `runSelfAudit` into `os.tmpdir()`;
 *   2. Assert debt reduction, pillars/vectors, and Praxis diff governance facade compatibility;
 *   3. Clean sandbox artifacts in `finally` and print quantitative delta accounting.
 * Exit Semantics & Design Rationale: Exits 0 on pass and 1 on any regression or assertion breach;
 *   never overwrites repository baseline or trajectory ledgers.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import type * as ApiModule from '../dist/api';
import type * as RunSelfAuditModule from '../dist/cli/run-self-audit';
import { rmSyncWithRetry } from './lib/resilient-fs-cleanup';
import { resolveSelfAuditRoot, runValidatorEntry } from './lib/self-audit-assertions';
import {
    assertDebtReductionAndHotspots,
    assertQualityPillarsAndVectors,
    loadReusableBaseline,
    printDeltaAccountingLedger,
} from './lib/self-refactor-assertions';

const ROOT = resolveSelfAuditRoot(__dirname);
const loadDistModule = createRequire(__filename);

const { runSelfAudit, BASELINE_OUTPUT } = loadDistModule(
    path.join(ROOT, 'dist', 'cli', 'run-self-audit'),
) as typeof RunSelfAuditModule;
const { scan, createPraxisDiffGovernanceService, scanAndRender, ALL_QUALITY_DIMENSIONS } =
    loadDistModule(path.join(ROOT, 'dist', 'api')) as typeof ApiModule;

type PraxisReviewInput = Parameters<
    ReturnType<typeof createPraxisDiffGovernanceService>['reviewDiff']
>[0];

async function verifyPraxisFacadeCompatibility(): Promise<void> {
    console.log('\n6. Validating Public API & Praxis Governance Facade Compatibility...');
    assert.strictEqual(typeof scan, 'function', 'scan() API must be exported');
    assert.strictEqual(typeof scanAndRender, 'function', 'scanAndRender() API must be exported');
    assert.strictEqual(
        typeof createPraxisDiffGovernanceService,
        'function',
        'createPraxisDiffGovernanceService() must be exported',
    );
    const praxisService = createPraxisDiffGovernanceService();
    // Preserve legacy validate-self-refactor smoke input shape at runtime.
    const sampleDiff = {
        repositoryRoot: ROOT,
        targetBranch: 'main',
        sourceBranch: 'feat/test',
        changedFiles: [],
        author: 'agent-self-test',
        timestamp: new Date().toISOString(),
    } as unknown as PraxisReviewInput;
    const diffVerdict = await praxisService.reviewDiff(sampleDiff);
    assert.ok(diffVerdict?.verdict, 'Praxis reviewDiff must produce verdict');
    console.log(
        `✔ Praxis diff governance facade verified (Verdict: ${diffVerdict.verdict.status}).`,
    );
}

async function main(): Promise<void> {
    console.log('=== [Self-Refactor] Testing Self-Refactoring & Delta Measurement ===\n');
    const start = Date.now();
    const sandboxDir = fs.mkdtempSync(path.join(os.tmpdir(), 'self-refactor-audit-'));
    try {
        let report = loadReusableBaseline(BASELINE_OUTPUT, ALL_QUALITY_DIMENSIONS);
        let reused = false;
        if (report) {
            reused = true;
            console.log('1. Reusing Valid Self-Audit Baseline Report...');
        } else {
            console.log('1. Executing Full Self-Audit on Refactored Engine (sandboxed output)...');
            report = await runSelfAudit({
                rootDir: ROOT,
                baselineOutput: path.join(sandboxDir, 'self-audit-baseline.json'),
                aasOutput: path.join(sandboxDir, 'self-audit-baseline.aas.json'),
                trajectoryDir: path.join(sandboxDir, 'trajectory'),
            });
        }
        const elapsedSec = (Date.now() - start) / 1000;
        assert.ok(fs.existsSync(BASELINE_OUTPUT), 'Baseline output must exist');
        console.log(
            reused
                ? `✔ Reused valid baseline in ${elapsedSec.toFixed(2)}s over ${report.scope.filesScanned} files.`
                : `✔ Audit completed in ${elapsedSec.toFixed(2)}s over ${report.scope.filesScanned} files.`,
        );

        assertDebtReductionAndHotspots(report);
        assertQualityPillarsAndVectors(report, ALL_QUALITY_DIMENSIONS);
        await verifyPraxisFacadeCompatibility();
        printDeltaAccountingLedger(report);

        console.log('\n================================================================');
        console.log('🎉 ALL Self-Refactor SELF-REFACTORING & DELTA TESTS PASSED (6/6)!');
        console.log('================================================================');
    } finally {
        if (sandboxDir.includes('self-refactor-audit-')) {
            rmSyncWithRetry(sandboxDir, { recursive: true, force: true });
        }
    }
}

void runValidatorEntry('validate-self-refactor.js', main);
