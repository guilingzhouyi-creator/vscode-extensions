/**
 * Module: Verification Helper — Ten-Dimensional Trajectory & Score Fidelity Guard
 * File Path: scripts/lib/self-audit-trajectory-case.ts
 * Architecture Role: Implements CASE-06 validating `.refactor-trajectory/active-runs.ndjson`
 *   and `reports/self-audit-baseline.json` 10-dimensional consistency for
 *   `scripts/validate-self-multidimensional-audit.ts`.
 * Dependencies & Triggers: Uses Node `fs` and `path`; reads trajectory NDJSON and baseline JSON.
 * Responsibilities:
 *   1. Assert 10-dimensional score vector completeness and reactive dimension interval [4, 10].
 *   2. Verify cross-artifact vector consistency and composite parity within <= 0.05 tolerance.
 * Exit Semantics & Design Rationale: Returns false with diagnostic stderr on drift; exits are
 *   delegated to the runner entrypoint.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

interface TrajectoryRunEntry {
    readonly score?: {
        readonly vec?: unknown;
        readonly aft?: unknown;
    };
}

interface BaselineReportSnapshot {
    readonly tenDimensions?: unknown;
    readonly metrics?: {
        readonly compositeScore?: unknown;
    };
}

type ValidationVerdict =
    | { readonly valid: true; readonly reactiveCount: number }
    | { readonly valid: false; readonly reason: string };

const REQUIRED_TEN_DIMENSIONS = [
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
] as const;

const MIN_REACTIVE_DIMENSIONS = 4;
const MAX_REACTIVE_DIMENSIONS = 10;
const VECTOR_PARITY_TOLERANCE = 0.05;
const FLOAT_EPSILON = 1e-6;

function isValidDimensionScore(value: unknown): value is number {
    return typeof value === 'number' && !Number.isNaN(value) && value >= 0 && value <= 100;
}

function isReactiveCountValid(count: number): boolean {
    return count >= MIN_REACTIVE_DIMENSIONS && count <= MAX_REACTIVE_DIMENSIONS;
}

function validateTrajectoryVector(vec: unknown): ValidationVerdict {
    if (!Array.isArray(vec) || vec.length !== REQUIRED_TEN_DIMENSIONS.length) {
        return {
            valid: false,
            reason: `score.vec must be an array of length ${REQUIRED_TEN_DIMENSIONS.length}`,
        };
    }

    let reactiveCount = 0;
    for (let idx = 0; idx < vec.length; idx += 1) {
        const value: unknown = vec[idx];
        if (!isValidDimensionScore(value)) {
            return {
                valid: false,
                reason: `Dimension index ${idx} has invalid score: ${String(value)}`,
            };
        }
        if (value < 100.0) {
            reactiveCount += 1;
        }
    }

    if (!isReactiveCountValid(reactiveCount)) {
        return {
            valid: false,
            reason: `Reactive dimension count (${reactiveCount}) outside credible interval [${MIN_REACTIVE_DIMENSIONS}, ${MAX_REACTIVE_DIMENSIONS}] (eliminating fake 100 illusions)`,
        };
    }
    return { valid: true, reactiveCount };
}

function validateBaselineTenDimensions(
    tenDimsRaw: unknown,
):
    | { readonly valid: true; readonly tenDims: Record<string, number> }
    | { readonly valid: false; readonly reason: string } {
    if (!tenDimsRaw || typeof tenDimsRaw !== 'object' || Array.isArray(tenDimsRaw)) {
        return { valid: false, reason: 'Baseline report missing tenDimensions object' };
    }
    const tenDimsRecord = tenDimsRaw as Record<string, unknown>;
    const keys = Object.keys(tenDimsRecord);
    if (keys.length !== REQUIRED_TEN_DIMENSIONS.length) {
        return {
            valid: false,
            reason: `tenDimensions key count mismatch: expected ${REQUIRED_TEN_DIMENSIONS.length}, got ${keys.length}`,
        };
    }

    const verifiedDims: Record<string, number> = {};
    let reactiveCount = 0;
    for (const dim of REQUIRED_TEN_DIMENSIONS) {
        const val = tenDimsRecord[dim];
        if (!isValidDimensionScore(val)) {
            return {
                valid: false,
                reason: `Dimension '${dim}' missing or invalid score: ${String(val)}`,
            };
        }
        verifiedDims[dim] = val;
        if (val < 100.0) {
            reactiveCount += 1;
        }
    }

    if (!isReactiveCountValid(reactiveCount)) {
        return {
            valid: false,
            reason: `Baseline reactive dimension count (${reactiveCount}) outside credible interval [${MIN_REACTIVE_DIMENSIONS}, ${MAX_REACTIVE_DIMENSIONS}]`,
        };
    }
    return { valid: true, tenDims: verifiedDims };
}

function validateVectorConsistency(
    baselineDimensions: Readonly<Record<string, number>>,
    trajectoryVec: readonly number[],
): string | null {
    for (let idx = 0; idx < REQUIRED_TEN_DIMENSIONS.length; idx += 1) {
        const dim = REQUIRED_TEN_DIMENSIONS[idx];
        const baseScore = baselineDimensions[dim];
        const trajScore = trajectoryVec[idx];
        if (Math.abs(baseScore - trajScore) > VECTOR_PARITY_TOLERANCE + FLOAT_EPSILON) {
            return `Dimension '${dim}' mismatch: baseline=${baseScore}, trajectory=${trajScore}`;
        }
    }
    return null;
}

function checkCompositeParity(
    latestRun: TrajectoryRunEntry,
    baseline: BaselineReportSnapshot,
): boolean {
    const aft = latestRun.score?.aft;
    const composite = baseline.metrics?.compositeScore;
    if (typeof aft !== 'number' || typeof composite !== 'number') {
        return true;
    }
    return Math.abs(aft - composite) <= VECTOR_PARITY_TOLERANCE;
}

/**
 * Verifies 10-dimensional vector consistency between `.refactor-trajectory` and
 * `reports/self-audit-baseline.json` (CASE-06).
 *
 * @param rootDir - Package root directory containing trajectory and report artifacts.
 * @returns True when both artifacts exist, contain valid vectors, and match within tolerance.
 */
export function auditTenDimensionalFidelity(rootDir: string): boolean {
    console.log('[CASE-06] Ten-Dimensional Trajectory & Score Fidelity Guard');
    const trajectoryFile = path.join(rootDir, '.refactor-trajectory', 'active-runs.ndjson');
    if (!fs.existsSync(trajectoryFile)) {
        console.error(`  ✖ BLOCK  Trajectory file not found at ${trajectoryFile}`);
        return false;
    }

    const lines = fs.readFileSync(trajectoryFile, 'utf8').trim().split('\n').filter(Boolean);
    if (lines.length === 0) {
        console.error('  ✖ BLOCK  Trajectory file is empty');
        return false;
    }

    const latestRun = JSON.parse(lines[lines.length - 1]) as TrajectoryRunEntry;
    const vecResult = validateTrajectoryVector(latestRun.score?.vec);
    if (!vecResult.valid) {
        console.error(`  ✖ BLOCK  ${vecResult.reason}`);
        return false;
    }

    const baselineFile = path.join(rootDir, 'reports', 'self-audit-baseline.json');
    if (!fs.existsSync(baselineFile)) {
        console.error(`  ✖ BLOCK  Baseline report not found at ${baselineFile}`);
        return false;
    }

    const baseline = JSON.parse(fs.readFileSync(baselineFile, 'utf8')) as BaselineReportSnapshot;
    const baselineResult = validateBaselineTenDimensions(baseline.tenDimensions);
    if (!baselineResult.valid) {
        console.error(`  ✖ BLOCK  ${baselineResult.reason}`);
        return false;
    }

    const typedVec = latestRun.score?.vec as number[];
    const consistencyError = validateVectorConsistency(baselineResult.tenDims, typedVec);
    if (consistencyError) {
        console.error(`  ✖ BLOCK  ${consistencyError}`);
        return false;
    }

    if (!checkCompositeParity(latestRun, baseline)) {
        console.error(
            `  ✖ BLOCK  Composite score mismatch: baseline=${String(baseline.metrics?.compositeScore)}, trajectory=${String(latestRun.score?.aft)}`,
        );
        return false;
    }

    console.log(
        `  ✔  10-dimensional vector confirmed (10 dims complete, ${vecResult.reactiveCount} reactive dimensions in [${MIN_REACTIVE_DIMENSIONS}, ${MAX_REACTIVE_DIMENSIONS}], baseline vector consistent: [${typedVec.join(', ')}])\n`,
    );
    return true;
}
