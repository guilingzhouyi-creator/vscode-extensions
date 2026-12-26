/**
 * Module: Verification Helper — Self-Audit Baseline Assertions
 * File Path: scripts/lib/self-audit-assertions.ts
 * Architecture Role: Houses the eight structural, metric, eight-pillar, ten-dimension,
 *   elastic-debt, and on-disk AAS/baseline parity assertions for `validate-self-audit.ts`,
 *   plus package-root discovery and entry error formatting.
 * Dependencies & Triggers: Consumes `node:assert`, `node:fs`, `node:path`, `../../dist/api`,
 *   and `../../dist/cli/run-self-audit` type declarations.
 * Responsibilities:
 *   1. Resolve `auto-refactor/` package root from both `scripts/` and `scripts/dist/`;
 *   2. Provide fail-closed `runValidatorEntry` runner reporting suite name and stack;
 *   3. Validate schema, snapshot, scope, pillars, 10 dimensions, debt ledger, disk parity.
 * Exit Semantics & Design Rationale: Assertions throw on first contract breach so the runner
 *   exits 1 cleanly while leaving sandbox cleanup in caller `finally` blocks intact.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type * as ApiModule from '../../dist/api';
import type * as RunSelfAuditModule from '../../dist/cli/run-self-audit';

const EXPECTED_PILLARS: readonly string[] = [
    'architecture',
    'maintainability',
    'performance',
    'data',
    'testing',
    'reliability',
    'security',
    'extensibility',
];

const EXPECTED_TEN_DIMENSIONS: readonly string[] = [
    'architectureConsistency',
    'semanticPurity',
    'codeSecurity',
    'performanceEfficiency',
    'standardization',
    'modernity',
    'maintainability',
    'commentQuality',
    'duplication',
    'techDebtRisk',
];

const REPORT_REQUIRED_ROOT_KEYS: readonly string[] = [
    'snapshotId',
    'timestamp',
    'versions',
    'rulesDigest',
    'configDigest',
    'scope',
    'metrics',
    'eightPillars',
    'tenDimensions',
    'topHotspots',
    'technicalDebtLedger',
    'hierarchicalBreakdown',
    'trajectory',
];

type SelfAuditReport = RunSelfAuditModule.SelfAuditBaselineReport;

/**
 * Resolves `auto-refactor/` package root upward from `startDir`.
 *
 * @param startDir - Directory of executing module (`scripts/` or `scripts/dist/`).
 * @returns Absolute path to `auto-refactor/`.
 */
export function resolveSelfAuditRoot(startDir: string): string {
    let currentDir = startDir;
    for (let depth = 0; depth < 6; depth += 1) {
        if (fs.existsSync(path.join(currentDir, 'package.json'))) return currentDir;
        const parentDir = path.dirname(currentDir);
        if (parentDir === currentDir) break;
        currentDir = parentDir;
    }
    throw new Error(`Could not locate auto-refactor package root from ${startDir}`);
}

/**
 * Executes an async verification entrypoint and exits 1 with banner diagnostics on throw.
 *
 * @param suiteName - Suite label printed on failure.
 * @param entry - Verification body.
 */
export async function runValidatorEntry(
    suiteName: string,
    entry: () => Promise<void>,
): Promise<void> {
    try {
        await entry();
    } catch (error: unknown) {
        console.error(`✖ ${suiteName} failed`);
        console.error(error instanceof Error && error.stack ? error.stack : error);
        process.exit(1);
    }
}

/**
 * Validates canonical root keys and top-level containers of a self-audit report.
 *
 * @param report - Parsed baseline report object.
 */
export function validateReportSchema(report: SelfAuditReport): void {
    assert.ok(report && typeof report === 'object', 'Report must be a non-null object');
    for (const key of REPORT_REQUIRED_ROOT_KEYS) {
        assert.ok(key in report, `Report schema broken: missing required root property '${key}'`);
    }
    assert.ok(Array.isArray(report.topHotspots), 'topHotspots must be an array');
    assert.ok(report.topHotspots.length > 0, 'topHotspots must not be empty');
    assert.ok(report.technicalDebtLedger && typeof report.technicalDebtLedger === 'object');
    assert.ok(report.hierarchicalBreakdown && typeof report.hierarchicalBreakdown === 'object');
    assert.ok(Array.isArray(report.hierarchicalBreakdown.domains));
    assert.ok(report.trajectory && typeof report.trajectory === 'object');
}

/**
 * Validates immutable AuditSnapshot quintuple versions and SHA-256 digests.
 *
 * @param report - Self-audit report.
 */
export function validateSnapshotMetadata(report: SelfAuditReport): void {
    console.log('4. Validating Immutable Snapshot Metadata...');
    assert.ok(report.snapshotId && report.snapshotId.startsWith('snapshot-'));
    assert.strictEqual(report.versions.engineVersion, '0.4.0');
    assert.strictEqual(report.versions.ruleVersion, '2026.09-v1');
    assert.strictEqual(report.versions.configVersion, 'cfg-v1.0');
    assert.strictEqual(report.versions.languageAdapterVersion, 'adapters-v1.0');
    assert.strictEqual(report.versions.scoringVersion, 'scoring-v1.0');
    assert.strictEqual(typeof report.rulesDigest, 'string');
    assert.strictEqual(report.rulesDigest.length, 64);
    assert.strictEqual(typeof report.configDigest, 'string');
    assert.strictEqual(report.configDigest.length, 64);
    console.log('✔ AuditSnapshot quintuple (E, R, C, L, S) matches immutable sandbox contract.');
}

/**
 * Validates file scan coverage and 30-second execution envelope.
 *
 * @param report - Self-audit report.
 * @param elapsedSec - Elapsed wall time in seconds.
 */
export function validateScopeAndLatency(report: SelfAuditReport, elapsedSec: number): void {
    console.log('5. Validating Audit Scope & Performance Thresholds...');
    assert.ok(
        report.scope.filesScanned >= 250,
        `Must scan >= 250 files: ${report.scope.filesScanned}`,
    );
    assert.ok(elapsedSec <= 30.0, `Self-audit must complete within 30s: ${elapsedSec}s`);
    console.log(
        `✔ Scanned ${report.scope.filesScanned} files in ${elapsedSec.toFixed(2)}s (<= 30s).`,
    );
}

/**
 * Validates the eight strategic pillars, composite score (>= 95), and effective code density.
 *
 * @param report - Self-audit report.
 */
export function validateEightPillars(report: SelfAuditReport): void {
    console.log('6. Validating Eight Strategic Pillars Health Model...');
    const pillarsMap = report.eightPillars.pillars as Record<string, number>;
    const weightsMap = report.eightPillars.weights as Record<string, number>;
    let weightSum = 0;
    for (const pillar of EXPECTED_PILLARS) {
        const pillarScore = pillarsMap[pillar];
        assert.ok(
            typeof pillarScore === 'number' &&
                !Number.isNaN(pillarScore) &&
                pillarScore >= 0 &&
                pillarScore <= 100,
        );
        const weight = weightsMap[pillar];
        assert.ok(typeof weight === 'number' && weight > 0);
        weightSum += weight;
    }
    assert.ok(Math.abs(weightSum - 1.0) < 0.001, `Pillar weights sum must be 1.0: ${weightSum}`);
    assert.ok(report.metrics.compositeScore >= 95, `Score: ${report.metrics.compositeScore}`);
    assert.strictEqual(report.eightPillars.compositeScore, report.metrics.compositeScore);
    assert.ok(['A+', 'A'].includes(report.metrics.grade));
    assert.ok(
        report.metrics.effectiveCodeDensity >= 0.9 && report.metrics.effectiveCodeDensity <= 1,
    );
    const dts = report.metrics.densityTensorSummary;
    if (dts) {
        assert.ok(typeof dts.compositeDensity === 'number' && typeof dts.averageTspr === 'number');
        assert.ok(
            typeof dts.averagePor === 'number' && typeof dts.averageColumnDensity === 'number',
        );
        if (typeof dts.averageSpatialDensity === 'number') {
            assert.ok(dts.averageSpatialDensity >= 0 && dts.averageSpatialDensity <= 1);
        }
    }
    const densityDisplay = (report.metrics.effectiveCodeDensity * 100).toFixed(1);
    console.log(
        `✔ Eight-pillar scores valid (Composite: ${report.metrics.compositeScore}, Density: ${densityDisplay}%).`,
    );
}

/**
 * Validates the ten-dimensional quality vector integration and dynamic sensitivity.
 *
 * @param report - Self-audit report.
 */
export function validateTenDimensions(report: SelfAuditReport): void {
    console.log('7. Validating Ten-Dimensional Scoring Subsystem Integration...');
    assert.ok(report.tenDimensions && typeof report.tenDimensions === 'object');
    const dims = report.tenDimensions as Record<string, number>;
    assert.strictEqual(Object.keys(dims).length, EXPECTED_TEN_DIMENSIONS.length);
    for (const dim of EXPECTED_TEN_DIMENSIONS) {
        const score = dims[dim];
        assert.ok(typeof score === 'number' && !Number.isNaN(score) && score >= 0 && score <= 100);
    }
    const reactiveDims = EXPECTED_TEN_DIMENSIONS.filter((dim) => dims[dim] < 100.0);
    assert.ok(reactiveDims.length >= 4, `Expected >= 4 reactive dims, got ${reactiveDims.length}`);
    console.log(
        `✔ Ten-dimensional metrics valid (${reactiveDims.length} reactive dimensions: ${reactiveDims.join(', ')}).`,
    );
}

/**
 * Validates debt tier summation and dynamic elastic debt budget compliance.
 *
 * @param report - Self-audit report.
 * @param evaluateElasticDebtBudget - Engine debt budget evaluator.
 * @param canonicalBaselinePath - Optional disk baseline path for delta evaluation.
 */
export function validateDebtLedger(
    report: SelfAuditReport,
    evaluateElasticDebtBudget: typeof ApiModule.evaluateElasticDebtBudget,
    canonicalBaselinePath: string,
): void {
    console.log('8. Validating Technical Debt Ledger Tiering...');
    const tiers = report.metrics.byDebtTier;
    let baselineDebt: Partial<typeof tiers> | undefined;
    if (fs.existsSync(canonicalBaselinePath)) {
        try {
            const parsed = JSON.parse(fs.readFileSync(canonicalBaselinePath, 'utf8')) as {
                metrics?: { byDebtTier?: Partial<typeof tiers> };
            };
            baselineDebt = parsed.metrics?.byDebtTier;
        } catch {
            // intentional: fallback to cumulative evaluation when baseline cannot be parsed
            baselineDebt = undefined;
        }
    }
    const evaluation = evaluateElasticDebtBudget(tiers, {
        totalFiles: report.scope.filesScanned,
        compositeScore: report.metrics.compositeScore,
        baselineDebt,
        cumulative: !baselineDebt,
    });
    assert.ok(evaluation.isWithinBudget, 'Technical debt exceeded dynamic elastic budget');
    assert.ok(
        evaluation.verdict === 'PERMITTED_ZERO_DEBT' || evaluation.verdict === 'PERMITTED_ELASTIC',
    );
    const targetCritical = baselineDebt ? evaluation.deltaDebt.critical : tiers.critical;
    const targetHigh = baselineDebt ? evaluation.deltaDebt.high : tiers.high;
    assert.ok(targetCritical <= evaluation.dynamicLimits.critical);
    assert.ok(targetHigh <= evaluation.dynamicLimits.high);
    assert.strictEqual(
        tiers.critical + tiers.high + tiers.medium + tiers.low,
        report.metrics.totalIssues,
    );
    assert.ok(report.topHotspots.length > 0);
    console.log(
        `✔ Debt ledger categorized (elastic budget active: verdict=${evaluation.verdict}): Critical=${tiers.critical}/${evaluation.dynamicLimits.critical}, High=${tiers.high}/${evaluation.dynamicLimits.high}, Med=${tiers.medium}, Low=${tiers.low}.`,
    );
}

/**
 * Validates persisted baseline JSON and AAS v1.0 sidecar parity on disk.
 *
 * @param report - In-memory report produced by `runSelfAudit`.
 * @param baselinePath - Temporary baseline JSON path.
 * @param aasPath - Temporary AAS v1.0 JSON path.
 */
export function validatePersistedReportsParity(
    report: SelfAuditReport,
    baselinePath: string,
    aasPath: string,
): void {
    console.log('2. Validating Baseline Report File on Disk & Schema Parity...');
    assert.ok(fs.existsSync(baselinePath), `${baselinePath} must exist`);
    const fileContent = fs.readFileSync(baselinePath, 'utf8');
    const parsed = JSON.parse(fileContent) as SelfAuditReport;
    validateReportSchema(parsed);
    assert.strictEqual(parsed.snapshotId, report.snapshotId);
    assert.strictEqual(parsed.metrics.compositeScore, report.metrics.compositeScore);
    assert.strictEqual(parsed.metrics.effectiveCodeDensity, report.metrics.effectiveCodeDensity);
    assert.strictEqual(parsed.eightPillars.compositeScore, report.eightPillars.compositeScore);
    assert.strictEqual(parsed.metrics.totalIssues, report.metrics.totalIssues);
    assert.deepStrictEqual(parsed.eightPillars.pillars, report.eightPillars.pillars);
    assert.deepStrictEqual(parsed.tenDimensions, report.tenDimensions);
    const sizeKb = (fileContent.length / 1024).toFixed(1);
    console.log(`✔ Baseline report verified on disk (${sizeKb} KB) with 100% schema parity.`);

    console.log('3. Validating AAS v1.0 Agent-Native Report Emission...');
    assert.ok(fs.existsSync(aasPath), `${aasPath} must be emitted by the producer`);
    const aasDoc = JSON.parse(fs.readFileSync(aasPath, 'utf8')) as {
        schema: string;
        tool: string;
        verdict: string;
        health: { score: number; grade: string; counts: { files: number } };
        files: unknown;
        topology: unknown;
    };
    assert.strictEqual(aasDoc.schema, 'aas-v1');
    assert.strictEqual(aasDoc.tool, 'auto-refactor');
    assert.strictEqual(aasDoc.health.score, report.metrics.compositeScore);
    assert.strictEqual(aasDoc.health.grade, report.metrics.grade);
    assert.strictEqual(aasDoc.health.counts.files, report.scope.filesScanned);
    assert.ok(typeof aasDoc.files === 'object' && aasDoc.files !== null);
    assert.ok(typeof aasDoc.topology === 'object' && aasDoc.topology !== null);
    console.log(`✔ AAS v1.0 Agent-Native report verified (verdict ${aasDoc.verdict}).`);
}
