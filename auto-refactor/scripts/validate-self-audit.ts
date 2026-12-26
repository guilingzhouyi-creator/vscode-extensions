/**
 * Module: Verification Harness — Self-Audit System Self-Audit Baseline
 * File Path: scripts/validate-self-audit.ts
 * Architecture Role: Executes an isolated full-repo `runSelfAudit` sandbox run and verifies all
 *   eight schema, disk-parity, snapshot, latency, eight-pillar, ten-dimension, and elastic-debt
 *   invariants against the compiled CLI entrypoint.
 * Dependencies & Triggers: Loads `dist/cli/run-self-audit`, `dist/api`, `resilient-fs-cleanup`,
 *   and `./lib/self-audit-assertions` from package `ROOT`; invoked via `scripts/dist/`.
 * Responsibilities:
 *   1. Resolve package `ROOT` cleanly across source and compiled `scripts/dist/` depths;
 *   2. Run `runSelfAudit` into an isolated `os.tmpdir()` directory with guaranteed teardown;
 *   3. Invoke the 8 validation stages and exit non-zero on any failure.
 * Exit Semantics & Design Rationale: Exits 0 when all 8 stages pass and 1 on any assertion failure;
 *   never mutates repository `reports/` or `.refactor-trajectory/`.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import type * as ApiModule from '../dist/api';
import type * as RunSelfAuditModule from '../dist/cli/run-self-audit';
import { rmSyncWithRetry } from './lib/resilient-fs-cleanup';
import {
    resolveSelfAuditRoot,
    runValidatorEntry,
    validateDebtLedger,
    validateEightPillars,
    validatePersistedReportsParity,
    validateReportSchema,
    validateScopeAndLatency,
    validateSnapshotMetadata,
    validateTenDimensions,
} from './lib/self-audit-assertions';

const ROOT = resolveSelfAuditRoot(__dirname);
const loadDistModule = createRequire(__filename);

const { runSelfAudit, BASELINE_OUTPUT } = loadDistModule(
    path.join(ROOT, 'dist', 'cli', 'run-self-audit'),
) as typeof RunSelfAuditModule;
const { evaluateElasticDebtBudget } = loadDistModule(
    path.join(ROOT, 'dist', 'api'),
) as typeof ApiModule;

async function main(): Promise<void> {
    console.log('=== [Self-Audit] Testing System Self-Audit Engine (Reviewer -> Reviewer) ===\n');
    const start = Date.now();
    const sandboxDir = fs.mkdtempSync(path.join(os.tmpdir(), 'self-audit-test-'));
    const sandboxBaseline = path.join(sandboxDir, 'self-audit-baseline.json');
    const sandboxAas = path.join(sandboxDir, 'self-audit-baseline.aas.json');
    const sandboxTrajectory = path.join(sandboxDir, 'trajectory');

    try {
        console.log('1. Executing Full Self-Audit via Immutable Sandbox (Isolated Output)...');
        const report = await runSelfAudit({
            rootDir: ROOT,
            baselineOutput: sandboxBaseline,
            aasOutput: sandboxAas,
            trajectoryDir: sandboxTrajectory,
            persist: true,
        });
        const elapsedSec = (Date.now() - start) / 1000;

        validateReportSchema(report);
        validatePersistedReportsParity(report, sandboxBaseline, sandboxAas);
        validateSnapshotMetadata(report);
        validateScopeAndLatency(report, elapsedSec);
        validateEightPillars(report);
        validateTenDimensions(report);
        validateDebtLedger(report, evaluateElasticDebtBudget, BASELINE_OUTPUT);

        console.log('\n================================================================');
        console.log('🎉 ALL Self-Audit SYSTEM SELF-AUDIT TESTS PASSED (8/8)!');
        console.log('================================================================');
    } finally {
        if (sandboxDir.includes('self-audit-test-')) {
            rmSyncWithRetry(sandboxDir, { recursive: true, force: true });
        }
    }
}

void runValidatorEntry('validate-self-audit.js', main);
