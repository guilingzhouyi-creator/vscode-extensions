/**
 * Module: Verification Helper — Self-Audit AST Density, Boundary & Profile Cases
 * File Path: scripts/lib/self-audit-structural-cases.ts
 * Architecture Role: Implements CASE-03 (AST/ELOC syntax density), CASE-04 (Boundary
 *   Interoperability Factor across `src/core/`), and CASE-05 (profile scoring weight mass and
 *   domain bias asymmetry) for `scripts/validate-self-multidimensional-audit.ts`.
 * Dependencies & Triggers: Uses `oxc-parser` (lazy via `createRequire` with `typescript` fallback)
 *   and compiled `dist/core/scoring/*` modules; imported by the self-audit runner.
 * Responsibilities:
 *   1. Validate AST node density bounds across all `src/` files.
 *   2. Guarantee zero reverse `cli`/`api` imports inside `src/core/`.
 *   3. Verify profile weight mass preservation and frontend/backend asymmetry invariants.
 * Exit Semantics & Design Rationale: Returns booleans for each gate instead of exiting early so
 *   all diagnostics surface in one pass.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import * as ts from 'typescript';
import type * as ArchetypeTunerModule from '../../dist/core/scoring/archetype-weight-tuner';
import type * as QualityScorerModule from '../../dist/core/scoring/qualityScorer';
import type * as ScoringTypesModule from '../../dist/core/scoring/scoringTypes';
import type {
    QualityDimension,
    QualityReviewProfile,
    QualityWeights,
} from '../../dist/core/scoring/scoringTypes';
import { countEffectiveLoc } from './self-audit-volume-cases';

interface OutlierDensityEntry {
    readonly relPath: string;
    readonly density: number;
    readonly effectiveLoc: number;
    readonly nodeCount: number;
}

interface BoundaryViolation {
    readonly relPath: string;
    readonly target: string;
}

interface OxcParserLike {
    parseSync: (filePath: string, content: string) => { program?: unknown };
}

const loadDynamicModule = createRequire(__filename);
const FORBIDDEN_BOUNDARY_TARGETS = new Set(['../cli', '../../cli', '../../api', '../api', './api']);
const FORBIDDEN_CLI_REGEX = /\/cli(?:\/|$)/;
const IMPORT_TARGET_RE = /(?:import|export)\s+(?:type\s+)?(?:[\s\S]*?from\s+)?['"]([^'"]+)['"]/g;
const MIN_EFFECTIVE_LOC_FOR_DENSITY = 3;
const MIN_FILE_AST_DENSITY = 0.5;
const MAX_FILE_AST_DENSITY = 40.0;
const MIN_MEAN_AST_DENSITY = 1.0;
const MAX_MEAN_AST_DENSITY = 20.0;
const CORRIDOR_MIN_SCORE = 99.0;
const CORRIDOR_MAX_SCORE = 100.0;
const MASS_TOLERANCE = 0.001;

function countAstObjectNodes(rootNode: unknown): number {
    let count = 0;
    const walk = (node: unknown): void => {
        if (!node || typeof node !== 'object') return;
        count += 1;
        for (const [key, value] of Object.entries(node)) {
            if (key === 'parent') continue;
            if (Array.isArray(value)) {
                for (const item of value) {
                    if (item && typeof item === 'object') walk(item);
                }
            } else if (value && typeof value === 'object') {
                walk(value);
            }
        }
    };
    walk(rootNode);
    return count;
}

function countTsAstNodes(filePath: string, content: string): number {
    const sourceFile = ts.createSourceFile(filePath, content, ts.ScriptTarget.Latest, true);
    let nodeCount = 0;
    const visit = (node: ts.Node): void => {
        nodeCount += 1;
        ts.forEachChild(node, visit);
    };
    visit(sourceFile);
    return nodeCount;
}

function countAstNodes(filePath: string, content: string): number {
    try {
        const oxc = loadDynamicModule('oxc-parser') as OxcParserLike;
        const parsed = oxc.parseSync(filePath, content);
        if (parsed?.program) {
            return countAstObjectNodes(parsed.program);
        }
        return countTsAstNodes(filePath, content);
    } catch {
        return countTsAstNodes(filePath, content);
    }
}

/**
 * Validates AST node-to-effective-LOC syntax density across `src/` files (CASE-03).
 *
 * @param rootDir - Package root directory.
 * @param allFiles - Absolute paths of `.ts` files to inspect.
 * @returns True when per-file and mean AST syntax densities lie within budget.
 */
export function auditAstDensity(rootDir: string, allFiles: readonly string[]): boolean {
    console.log('[CASE-03] AST / LOC Syntax Density Guard');
    let totalDensity = 0;
    let densityAudited = 0;
    const outlierDensityFiles: OutlierDensityEntry[] = [];

    for (const filePath of allFiles) {
        const content = fs.readFileSync(filePath, 'utf8');
        const effectiveLoc = countEffectiveLoc(content);
        if (effectiveLoc < MIN_EFFECTIVE_LOC_FOR_DENSITY) continue;

        const nodeCount = countAstNodes(filePath, content);
        const density = nodeCount / effectiveLoc;
        totalDensity += density;
        densityAudited += 1;

        if (density < MIN_FILE_AST_DENSITY || density > MAX_FILE_AST_DENSITY) {
            outlierDensityFiles.push({
                relPath: path.relative(rootDir, filePath).replace(/\\/g, '/'),
                density,
                effectiveLoc,
                nodeCount,
            });
        }
    }

    const meanDensity = densityAudited > 0 ? totalDensity / densityAudited : 0;
    console.log(
        `  Mean AST syntax density: ${meanDensity.toFixed(2)} nodes/effective LOC across ${densityAudited} files`,
    );

    if (
        outlierDensityFiles.length > 0 ||
        meanDensity < MIN_MEAN_AST_DENSITY ||
        meanDensity > MAX_MEAN_AST_DENSITY
    ) {
        console.error(
            `  ✖ BLOCK  AST density outliers detected: ${outlierDensityFiles.length}, mean: ${meanDensity}`,
        );
        for (const item of outlierDensityFiles) {
            console.error(
                `     - ${item.relPath}: ${item.density.toFixed(2)} nodes/LOC (${item.nodeCount} nodes, ${item.effectiveLoc} LOC)`,
            );
        }
        return false;
    }
    console.log(
        `  ✔  AST syntax density verified (mean ${meanDensity.toFixed(2)} nodes/LOC in [${MIN_MEAN_AST_DENSITY.toFixed(1)}, ${MAX_MEAN_AST_DENSITY.toFixed(1)}])\n`,
    );
    return true;
}

/**
 * Verifies unidirectional decoupling inside `src/core/` with zero reverse imports (CASE-04).
 *
 * @param rootDir - Package root directory.
 * @param allFiles - Absolute paths of `.ts` files to inspect.
 * @returns True when Boundary Interoperability Factor equals 100%.
 */
export function auditBoundaryInteroperability(
    rootDir: string,
    allFiles: readonly string[],
): boolean {
    console.log('[CASE-04] Boundary Interoperability Guard (BIF)');
    const coreFiles = allFiles.filter((filePath) =>
        filePath.includes(`${path.sep}core${path.sep}`),
    );
    const boundaryViolations: BoundaryViolation[] = [];

    for (const filePath of coreFiles) {
        const content = fs.readFileSync(filePath, 'utf8');
        const relPath = path.relative(rootDir, filePath).replace(/\\/g, '/');
        IMPORT_TARGET_RE.lastIndex = 0;
        let match: RegExpExecArray | null = IMPORT_TARGET_RE.exec(content);
        while (match !== null) {
            const target = match[1] ?? '';
            if (FORBIDDEN_BOUNDARY_TARGETS.has(target) || FORBIDDEN_CLI_REGEX.test(target)) {
                boundaryViolations.push({ relPath, target });
            }
            match = IMPORT_TARGET_RE.exec(content);
        }
    }

    const bif =
        coreFiles.length > 0
            ? ((coreFiles.length - boundaryViolations.length) / coreFiles.length) * 100
            : 100;
    console.log(
        `  Boundary Interoperability Factor (BIF): ${bif.toFixed(1)}% (${coreFiles.length} core files audited)`,
    );

    if (boundaryViolations.length > 0) {
        console.error('  ✖ BLOCK  Reverse layer coupling detected from core:');
        for (const violation of boundaryViolations) {
            console.error(`     - ${violation.relPath} imports '${violation.target}'`);
        }
        return false;
    }
    console.log('  ✔  Boundary Interoperability clean (BIF = 100.0%, 0 reverse dependencies)\n');
    return true;
}

function computeProfileWeightMass(
    weights: QualityWeights,
    dimensions: readonly QualityDimension[],
): number {
    let mass = 0;
    for (const dimension of dimensions) {
        mass += weights[dimension] || 1.0;
    }
    return mass;
}

function verifyProfileMassAndCorridor(
    tuner: ArchetypeTunerModule.ArchetypeWeightTuner,
    profile: QualityReviewProfile,
    baseMass: number,
    dimensions: readonly QualityDimension[],
    QualityScorerCtor: typeof QualityScorerModule.QualityScorer,
): boolean {
    const tunedWeights = tuner.tuneWeights(profile);
    const tunedMass = computeProfileWeightMass(tunedWeights, dimensions);

    if (Math.abs(tunedMass - baseMass) > MASS_TOLERANCE) {
        console.error(
            `  ✖ BLOCK  Profile '${profile}' violated mass preservation: base=${baseMass}, tuned=${tunedMass}`,
        );
        return false;
    }

    const scorer = new QualityScorerCtor(undefined, profile);
    const cleanEval = scorer.evaluateFile('dummy.ts', [], null);
    if (
        Number.isNaN(cleanEval.compositeScore) ||
        cleanEval.compositeScore < CORRIDOR_MIN_SCORE ||
        cleanEval.compositeScore > CORRIDOR_MAX_SCORE
    ) {
        console.error(
            `  ✖ BLOCK  Profile '${profile}' clean score was not in high-trust corridor [99.0, 100.0]: ${cleanEval.compositeScore}`,
        );
        return false;
    }
    return true;
}

/**
 * Verifies profile weight mass preservation and frontend/backend bias asymmetry (CASE-05).
 *
 * @param rootDir - Package root directory containing compiled `dist/`.
 * @returns True when weight mass invariance and domain asymmetry hold.
 */
export function auditProfileScoringPrecision(rootDir: string): boolean {
    console.log('[CASE-05] Profile Scoring Precision & Bias Asymmetry Guard');
    const { ArchetypeWeightTuner } = loadDynamicModule(
        path.join(rootDir, 'dist', 'core', 'scoring', 'archetype-weight-tuner'),
    ) as typeof ArchetypeTunerModule;
    const { QualityScorer } = loadDynamicModule(
        path.join(rootDir, 'dist', 'core', 'scoring', 'qualityScorer'),
    ) as typeof QualityScorerModule;
    const { DEFAULT_QUALITY_WEIGHTS, ALL_QUALITY_DIMENSIONS } = loadDynamicModule(
        path.join(rootDir, 'dist', 'core', 'scoring', 'scoringTypes'),
    ) as typeof ScoringTypesModule;

    const tuner = new ArchetypeWeightTuner();
    const profiles: readonly QualityReviewProfile[] = ['frontend', 'backend', 'composite'];
    const baseMass = computeProfileWeightMass(DEFAULT_QUALITY_WEIGHTS, ALL_QUALITY_DIMENSIONS);

    for (const profile of profiles) {
        if (
            !verifyProfileMassAndCorridor(
                tuner,
                profile,
                baseMass,
                ALL_QUALITY_DIMENSIONS,
                QualityScorer,
            )
        ) {
            return false;
        }
    }

    const frontendWeights = tuner.tuneWeights('frontend');
    const backendWeights = tuner.tuneWeights('backend');
    if (frontendWeights.standardization <= backendWeights.standardization) {
        console.error('  ✖ BLOCK  Frontend standardization bias not greater than backend');
        return false;
    }
    if (backendWeights.performanceEfficiency <= frontendWeights.performanceEfficiency) {
        console.error('  ✖ BLOCK  Backend performanceEfficiency bias not greater than frontend');
        return false;
    }

    console.log(
        '  ✔  Profile weight mass invariant preserved (Δ < 0.001) and domain bias asymmetry confirmed\n',
    );
    return true;
}
