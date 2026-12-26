#!/usr/bin/env node
/**
 * Module: Verification Harness — Multidimensional Self-Audit Guard
 * File Path: scripts/validate-self-multidimensional-audit.ts
 * Architecture Role: Orchestrates the 6-gate multidimensional self-audit across `src/` source
 *   health, layer decoupling, adaptive scoring invariants, and trajectory fidelity.
 * Dependencies & Triggers: Executed by `test-parallel` in the self-audit lane; imports split
 *   case evaluators from `./lib/self-audit-*` and `resolvePackageRoot`.
 * Responsibilities:
 *   1. Collect all `src/` TypeScript source files once and dispatch CASE-01 through CASE-06.
 *   2. Report exact failure counts and exit 1 on any gate regression, 0 when all 6 pass.
 * Exit Semantics & Design Rationale: Thin orchestrator keeping heavy case logic inside
 *   `scripts/lib/` so every file stays compact and within slice ELOC budgets.
 */

import * as path from 'node:path';
import { resolvePackageRoot } from './common/runner-process';
import {
    auditAstDensity,
    auditBoundaryInteroperability,
    auditProfileScoringPrecision,
} from './lib/self-audit-structural-cases';
import { auditTenDimensionalFidelity } from './lib/self-audit-trajectory-case';
import {
    auditFileVolumeBudget,
    auditShannonEntropy,
    collectTsSourceFiles,
} from './lib/self-audit-volume-cases';

function runAudit(): void {
    console.log('=== auto-refactor Multidimensional Self-Audit Guard ===\n');
    const rootDir = resolvePackageRoot(__dirname);
    const allFiles = collectTsSourceFiles(path.join(rootDir, 'src'));
    console.log(`Auditing ${allFiles.length} TypeScript source files in src/...\n`);

    const results = [
        auditFileVolumeBudget(rootDir, allFiles),
        auditShannonEntropy(rootDir, allFiles),
        auditAstDensity(rootDir, allFiles),
        auditBoundaryInteroperability(rootDir, allFiles),
        auditProfileScoringPrecision(rootDir),
        auditTenDimensionalFidelity(rootDir),
    ];

    const failedCount = results.filter((passed) => !passed).length;
    if (failedCount > 0) {
        console.error(`❌ Multidimensional self-audit FAILED with ${failedCount} failed gate(s).`);
        process.exit(1);
    }

    console.log('=======================================================');
    console.log(' ALL 6 MULTIDIMENSIONAL SELF-AUDIT GATES PASSED (100%)');
    console.log('=======================================================');
}

runAudit();
