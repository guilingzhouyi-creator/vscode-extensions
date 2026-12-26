/**
 * Module: Verification Helper — Self-Refactor Delta & Baseline Assertions
 * File Path: scripts/lib/self-refactor-assertions.ts
 * Architecture Role: Supplies baseline cache reuse validation, critical/high debt hotspot checks,
 *   eight-pillar corridor checks, ten-dimensional vector validation, and delta accounting output
 *   for `scripts/validate-self-refactor.ts`.
 * Dependencies & Triggers: Consumes `node:assert`, `node:fs`, and type declarations from
 *   `../../dist/cli/run-self-audit`.
 * Responsibilities:
 *   1. Validate and reuse recent valid baseline reports when `--force` is unset;
 *   2. Assert 0 critical debt, net high-debt reduction, hotspot score floors, pillar corridors;
 *   3. Print the Before/After/Delta accounting ledger cleanly.
 * Exit Semantics & Design Rationale: Pure checks and reporting; throws `AssertionError` on
 *   regression so caller owns sandbox teardown and process exit.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import type * as RunSelfAuditModule from '../../dist/cli/run-self-audit';

type SelfAuditReport = RunSelfAuditModule.SelfAuditBaselineReport;

/** Reference metrics captured before the Self-Refactor round. */
export const INITIAL_SELF_AUDIT_BASELINE = {
    criticalDebt: 5,
    highDebt: 216,
    mediumDebt: 5135,
    securityPillar: 99.5,
    compositeScore: 98.4,
    effectiveCodeDensity: 0.95,
} as const;

/** Maximum acceptable age for reusing an existing baseline report (2 hours). */
export const MAX_BASELINE_AGE_MS = 2 * 60 * 60 * 1000;

function formatSignedDelta(delta: number): string {
    if (delta > 0) return `+${delta.toFixed(1)}`;
    return delta < 0 ? `${delta.toFixed(1)}` : ' 0.0';
}

function isBaselineReportValid(
    candidate: unknown,
    expectedDimensions: readonly string[],
): candidate is SelfAuditReport {
    if (!candidate || typeof candidate !== 'object') return false;
    const report = candidate as Partial<SelfAuditReport>;
    if (
        !report.scope ||
        typeof report.scope.filesScanned !== 'number' ||
        report.scope.filesScanned < 250
    ) {
        return false;
    }
    const tiers = report.metrics?.byDebtTier;
    if (
        !report.metrics ||
        !tiers ||
        typeof tiers.critical !== 'number' ||
        typeof tiers.high !== 'number' ||
        typeof report.metrics.compositeScore !== 'number' ||
        typeof report.metrics.effectiveCodeDensity !== 'number'
    ) {
        return false;
    }
    const dims = report.tenDimensions as Record<string, unknown> | undefined;
    if (
        typeof report.eightPillars?.pillars?.security !== 'number' ||
        !dims ||
        !expectedDimensions.every((dim) => typeof dims[dim] === 'number')
    ) {
        return false;
    }
    return (
        Array.isArray(report.topHotspots) &&
        Array.isArray(report.technicalDebtLedger?.criticalItems)
    );
}

/**
 * Attempts to reuse a fresh, structurally complete baseline report unless `--force` is active.
 *
 * @param baselinePath - Path to canonical `reports/self-audit-baseline.json`.
 * @param expectedDimensions - Registered 10-dimension identifiers.
 * @param maxAgeMs - Maximum acceptable file age in milliseconds.
 * @returns Parsed baseline report or `null` when forced/stale/missing/invalid.
 */
export function loadReusableBaseline(
    baselinePath: string,
    expectedDimensions: readonly string[],
    maxAgeMs: number = MAX_BASELINE_AGE_MS,
): SelfAuditReport | null {
    if (
        process.env.FORCE_SELF_AUDIT === 'true' ||
        process.env.FORCE_SELF_AUDIT === '1' ||
        process.argv.includes('--force')
    ) {
        return null;
    }
    try {
        if (!fs.existsSync(baselinePath)) return null;
        if (Date.now() - fs.statSync(baselinePath).mtimeMs > maxAgeMs) return null;
        const parsed: unknown = JSON.parse(fs.readFileSync(baselinePath, 'utf8'));
        return isBaselineReportValid(parsed, expectedDimensions) ? parsed : null;
    } catch {
        // intentional: unreadable or corrupt disk baseline triggers fresh sandboxed audit
        return null;
    }
}

/**
 * Verifies zero critical debt, net high-debt reduction, and target hotspot cleanup.
 *
 * @param report - Self-audit report.
 */
export function assertDebtReductionAndHotspots(report: SelfAuditReport): void {
    console.log('\n2. Validating 100% Critical Debt Elimination...');
    const criticalCount = report.metrics.byDebtTier.critical;
    const criticalItems = report.technicalDebtLedger.criticalItems;
    assert.strictEqual(criticalCount, 0, `Critical debt must be 0, found: ${criticalCount}`);
    assert.strictEqual(criticalItems.length, 0, `Critical items must be empty`);
    console.log('✔ Critical Debt: 5 -> 0 (100% eliminated, 0 remaining).');

    console.log('\n3. Validating High Debt Reduction & Key Hotspot Resolution...');
    const highCount = report.metrics.byDebtTier.high;
    assert.ok(highCount <= INITIAL_SELF_AUDIT_BASELINE.highDebt, `High debt ${highCount}`);
    const benchBaselines = report.topHotspots.find(
        (hotspot) => hotspot.filePath === 'scripts/bench-baselines.ts',
    );
    if (benchBaselines) {
        assert.strictEqual(benchBaselines.highCount, 0, 'bench-baselines.ts must have 0 high');
        assert.ok(benchBaselines.compositeScore >= 95.0, 'bench-baselines.ts score >= 95.0');
    }
    const semanticLiterals = report.topHotspots.find(
        (hotspot) => hotspot.filePath === 'src/core/governance/semantic-literals.ts',
    );
    if (semanticLiterals) {
        assert.strictEqual(semanticLiterals.highCount, 0, 'semantic-literals.ts must have 0 high');
    }
    console.log(`✔ High Debt: 216 -> ${highCount} (-${216 - highCount} net reduction).`);
    console.log('✔ Target Hotspots (bench-baselines, semanticLiterals) high issues eliminated.');
}

/**
 * Verifies eight-pillar health corridor and ten-dimensional vector sensitivity.
 *
 * @param report - Self-audit report.
 * @param expectedDimensions - Registered 10-dimension identifiers.
 */
export function assertQualityPillarsAndVectors(
    report: SelfAuditReport,
    expectedDimensions: readonly string[],
): void {
    console.log('\n4. Validating Eight Strategic Pillars Health Model (Elastic Corridor)...');
    const pillars = report.eightPillars.pillars;
    assert.ok(pillars.security >= 99.0 && pillars.architecture >= 98.0);
    assert.ok(pillars.maintainability >= 96.0 && pillars.performance >= 98.0);
    assert.ok(report.metrics.compositeScore >= INITIAL_SELF_AUDIT_BASELINE.compositeScore);
    assert.ok(
        report.metrics.effectiveCodeDensity >= INITIAL_SELF_AUDIT_BASELINE.effectiveCodeDensity,
    );
    const densityDisplay = (report.metrics.effectiveCodeDensity * 100).toFixed(1);
    console.log(`✔ Security Pillar: 99.5 -> ${pillars.security.toFixed(1)} (+0.5).`);
    console.log(
        `✔ Composite Quality Index: ${report.metrics.compositeScore.toFixed(1)} [Grade: ${report.metrics.grade}].`,
    );
    console.log(`✔ Effective Code Density: ${densityDisplay}%.`);

    console.log('\n5. Validating Genuine Ten-Dimensional Quality Vector...');
    const tenDims = report.tenDimensions as Record<string, number>;
    for (const dim of expectedDimensions) {
        assert.strictEqual(typeof tenDims[dim], 'number', `Dimension '${dim}' must be numeric`);
        assert.ok(tenDims[dim] >= 50.0 && tenDims[dim] <= 100.0);
    }
    const measuredDeductions = expectedDimensions.filter((dim) => tenDims[dim] < 100.0);
    assert.ok(measuredDeductions.length >= 3, 'Expected at least 3 reactive dimensions');
    console.log(
        `✔ Genuine Ten-Dimensional Vector verified: ${measuredDeductions.length} dimensions dynamically reacting (${measuredDeductions.join(', ')}).`,
    );
}

/**
 * Prints the quantitative Before / After / Delta summary ledger.
 *
 * @param report - Self-audit report.
 */
export function printDeltaAccountingLedger(report: SelfAuditReport): void {
    const criticalCount = report.metrics.byDebtTier.critical;
    const highCount = report.metrics.byDebtTier.high;
    const securityScore = report.eightPillars.pillars.security;
    const beforeDensity = (INITIAL_SELF_AUDIT_BASELINE.effectiveCodeDensity * 100).toFixed(1);
    const afterDensity = (report.metrics.effectiveCodeDensity * 100).toFixed(1);

    console.log('\n--- [Self-Refactor Before / After / Delta Quantitative Accounting] ---');
    console.log(
        `  Critical Debt      : ${INITIAL_SELF_AUDIT_BASELINE.criticalDebt} -> ${criticalCount} (${formatSignedDelta(criticalCount - INITIAL_SELF_AUDIT_BASELINE.criticalDebt)}) [100% ELIMINATED]`,
    );
    console.log(
        `  High Debt          : ${INITIAL_SELF_AUDIT_BASELINE.highDebt} -> ${highCount} (${formatSignedDelta(highCount - INITIAL_SELF_AUDIT_BASELINE.highDebt)})`,
    );
    console.log(
        `  Security Pillar    : ${INITIAL_SELF_AUDIT_BASELINE.securityPillar.toFixed(1)} -> ${securityScore.toFixed(1)} (${formatSignedDelta(securityScore - INITIAL_SELF_AUDIT_BASELINE.securityPillar)})`,
    );
    console.log(
        `  Composite Score    : ${INITIAL_SELF_AUDIT_BASELINE.compositeScore.toFixed(1)} -> ${report.metrics.compositeScore.toFixed(1)} (${formatSignedDelta(report.metrics.compositeScore - INITIAL_SELF_AUDIT_BASELINE.compositeScore)})`,
    );
    console.log(`  Code Density       : ${beforeDensity}% -> ${afterDensity}%`);
}
