/**
 * Module: Unit Tests — Tri-Plane Software Governance Cross-Project Audit
 * File Path: tests/unit/governance/triplane-cross-project.test.ts
 * Architecture Role: Verifies live cross-project static scanning, dynamic telemetry scoring,
 *     adaptive fusion weighting, cross-plane resonance, change-quality immunity, feedback
 *     adaptive gradient evolution, scale elasticity, and ledger persistence invariants.
 * Dependencies & Triggers: Vitest unit suite; consumes `src/api`, `src/core/scoring`,
 *     `src/core/dynamic`, and `./triplane-cross-project-fixtures`.
 * Responsibilities:
 *     1. Scan live `auto-refactor`, `workspace-timing`, and `WebGames` subtrees and verify
 *        static/dynamic/unified scores, cross-plane risk resonance, and approved ChangeScore;
 *     2. Verify `FeedbackAdaptiveSupervisor` outcome evolution weights and sandboxed snapshot
 *        save/load roundtrip fidelity under `os.tmpdir()`;
 *     3. Verify S1 scale elasticity & 3-tier debt isolation (`classifyDebtTier` & `QualityScorer`);
 *     4. Verify S2 Bayesian dynamic smoothing & topological caller-callee cascading;
 *     5. Verify S3 refactoring idiom immunity against G-03 and +5.0 bonus.
 * Exit Semantics & Design Rationale: Deterministic assertions with isolated `os.tmpdir()` snapshot
 *     writes so the repository working tree remains clean.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import type { GovernanceLedgerSnapshot } from '../../../src/core/praxis/feedback-adaptive-supervisor';

const requireFromHere = createRequire(import.meta.url);
const {
    FeedbackAdaptiveSupervisor,
    FeedbackIncidentLedger,
    QualityScorer,
    classifyDebtTier,
    computeDynamicHotspotRisk,
    computeDynamicQualityScore,
    computeDynamicQualityVector,
    computeStaticIssueRisk,
    computeStaticQualityScore,
    computeUnifiedQualityScore,
    evaluateChangeQuality,
    evaluateDynamicCompleteness,
    fuseCascadedRisks,
    fuseIssueRisks,
    resolveAdaptiveFusionWeights,
    scan,
    synthesizeStaticQualityVector,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { resolveHistoricalQualityScore } = requireFromHere(
    '../../../dist/core/scoring/rolling-sampling-governor',
) as typeof import('../../../src/core/scoring/rolling-sampling-governor');
import {
    FIXED_TELEMETRY_TIMESTAMP_MS,
    TRIPLANE_PROJECTS,
    buildLargeFileMetric,
    buildProjectSampleIssue,
    buildProjectTelemetry,
    buildSampleIssue,
    cleanupScratchSandboxDirs,
    createScratchSandboxDir,
    type TriPlaneProjectSpec,
} from './triplane-cross-project-fixtures';

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_REFACTOR_ROOT = path.resolve(HERE_DIR, '../../..');
const createdSandboxDirs: string[] = [];

afterAll(() => {
    cleanupScratchSandboxDirs(createdSandboxDirs);
});

async function scanProjectIndices(spec: TriPlaneProjectSpec) {
    const projectRoot = path.resolve(AUTO_REFACTOR_ROOT, spec.relativeRoot);
    const report = await scan({
        root: projectRoot,
        include: spec.includeGlobs,
        parser: 'oxc',
        cache: false,
        logLevel: 'silent',
    });
    expect(
        report.qualityScore,
        `Physical scan of ${spec.id} must yield qualityScore`,
    ).toBeDefined();
    expect(
        report.summary.filesScanned,
        `Physical scan of ${spec.id} must discover files`,
    ).toBeGreaterThan(0);
    return report.qualityScore!.indices;
}

describe('Tri-Plane cross-project software governance engine', () => {
    it(
        'evaluates static, dynamic, fused, resonance, and change-quality metrics across all three workspace projects',
        { timeout: 30_000 },
        async () => {
            const projectIndices = await Promise.all(
                TRIPLANE_PROJECTS.map((projectSpec) => scanProjectIndices(projectSpec)),
            );

            TRIPLANE_PROJECTS.forEach((projectSpec, index) => {
                const indices = projectIndices[index];
                const staticVector = synthesizeStaticQualityVector(indices);
                const staticScore = computeStaticQualityScore(staticVector);

                const telemetry = buildProjectTelemetry(projectSpec.id);
                const dynamicVector = computeDynamicQualityVector(telemetry);
                const dynamicScore = computeDynamicQualityScore(dynamicVector);

                const weights = resolveAdaptiveFusionWeights(projectSpec.profile, true, true);
                const observedHistory =
                    resolveHistoricalQualityScore({ root: AUTO_REFACTOR_ROOT }) ?? staticScore;
                const unified = computeUnifiedQualityScore(
                    staticVector,
                    dynamicVector,
                    observedHistory,
                    projectSpec.profile,
                );

                expect(staticScore).toBeGreaterThanOrEqual(0);
                expect(staticScore).toBeLessThanOrEqual(100);
                expect(dynamicScore).toBeGreaterThanOrEqual(0);
                expect(dynamicScore).toBeLessThanOrEqual(100);
                expect(unified.totalScore).toBeGreaterThanOrEqual(0);
                expect(unified.totalScore).toBeLessThanOrEqual(100);
                expect(weights.Ws + weights.Wd + weights.Wf).toBeCloseTo(1.0, 2);

                const sampleIssue = buildProjectSampleIssue(projectSpec.id);
                const sampleStaticRisk = computeStaticIssueRisk(sampleIssue, {
                    ruleProbability: 0.85,
                    semanticConfidence: 0.9,
                    impactScope: 'file',
                });
                const sampleDynamicRisk = computeDynamicHotspotRisk(projectSpec.id, {
                    invocationsPerHour: 180_000,
                    behavioralScope: 3.5,
                    resourceConsumption: 6.0,
                    businessSensitivity: 4.0,
                });
                const fusedRisk = fuseIssueRisks(sampleStaticRisk, sampleDynamicRisk, 1.0, {
                    alpha: 1.0,
                    beta: 1.0,
                    gamma: 1.0,
                });
                expect(fusedRisk.fusedScore).toBeGreaterThan(0);

                const changeEval = evaluateChangeQuality({
                    filePath: projectSpec.sampleChangePath,
                    beforeContent: 'function legacyProcess() {\n  return 1;\n}',
                    afterContent: 'function legacyProcess(): number {\n  return 1;\n}',
                    beforeScore: 80.0,
                    afterScore: 92.5,
                });
                expect(changeEval.verdict).toBe('approved');
                expect(
                    changeEval.changeScore,
                    'Refactoring change must yield positive net benefit',
                ).toBeGreaterThan(0);
            });
        },
    );

    it('evolves tri-plane weights via FeedbackAdaptiveSupervisor gradient descent and persists/restores ledger snapshots [S4]', () => {
        const ledger = new FeedbackIncidentLedger();
        const initialWeights = { Ws: 0.5, Wd: 0.35, Wf: 0.15 };
        const supervisor = new FeedbackAdaptiveSupervisor(ledger, initialWeights, 0.02);

        const stepOne = supervisor.evolveFromOutcome({
            predictedScore: 92.0,
            actualOutcomeScore: 25.0,
            attributionPlane: 'dynamic',
            reason: 'Heavy concurrent load uncovered deadlock',
        });
        expect(stepOne.stepIndex).toBe(1);

        const updatedWeights = supervisor.getWeights();
        expect(updatedWeights.Wd, 'Dynamic weight must increase').toBeGreaterThan(
            initialWeights.Wd,
        );
        expect(updatedWeights.Ws, 'Static weight must adjust downwards').toBeLessThan(
            initialWeights.Ws,
        );

        const sandboxDir = createScratchSandboxDir(createdSandboxDirs, 'ar-triplane-ledger-');
        const snapshotPath = path.join(sandboxDir, '.praxis', 'governance-weights.json');
        supervisor.saveLedgerSnapshot(snapshotPath, 'core_framework');
        expect(fs.existsSync(snapshotPath), 'Snapshot file must exist on disk').toBe(true);

        const snapshotContent = JSON.parse(
            fs.readFileSync(snapshotPath, 'utf-8'),
        ) as GovernanceLedgerSnapshot;
        expect(snapshotContent.version).toBe('1.0');
        expect(snapshotContent.projectProfile).toBe('core_framework');
        expect(snapshotContent.learnedWeights.Ws).toBeGreaterThan(0);

        const restoredSupervisor = new FeedbackAdaptiveSupervisor();
        const loaded = restoredSupervisor.loadLedgerSnapshot(snapshotPath);
        expect(loaded, 'Snapshot must load successfully').toBe(true);
        expect(restoredSupervisor.getWeights()).toEqual(supervisor.getWeights());
    });

    it('enforces scale elasticity and 3-tier debt isolation [S1]', () => {
        const tierThreeIssue = buildSampleIssue({
            id: 'tier3-lit-01',
            rule: 'LIT-001',
            analyzer: 'literalAnalyzer',
            severity: 'warning',
            message: 'Magic string literal "status"',
            file: 'large-core.ts',
            line: 1,
        });
        const tierTwoIssue = buildSampleIssue({
            id: 'tier2-cpx-01',
            rule: 'CPX-001',
            analyzer: 'complexityAnalyzer',
            severity: 'warning',
            message: 'Function cyclomatic complexity is 18',
            file: 'large-core.ts',
            line: 1,
        });
        const tierOneIssue = buildSampleIssue({
            id: 'tier1-sec-01',
            rule: 'SEC-001',
            analyzer: 'securityAnalyzer',
            severity: 'error',
            message: 'Hardcoded secret detected',
            file: 'large-core.ts',
            line: 1,
        });

        expect(classifyDebtTier(tierThreeIssue), 'Literals must be Tier 3').toBe(3);
        expect(classifyDebtTier(tierTwoIssue), 'Complexity must be Tier 2').toBe(2);
        expect(classifyDebtTier(tierOneIssue), 'Security error must be Tier 1').toBe(1);

        const scorer = new QualityScorer();
        const metric = buildLargeFileMetric();
        const twentySmells = Array.from({ length: 20 }, (_, idx) =>
            buildSampleIssue({
                id: `smell-${idx}`,
                rule: 'LIT-001',
                analyzer: 'literalAnalyzer',
                severity: 'warning',
                message: `Literal ${idx}`,
                file: 'large-core.ts',
                line: idx * 10 + 1,
            }),
        );

        const cleanBreakdown = scorer.evaluateFile('large-core.ts', [], metric);
        const smellBreakdown = scorer.evaluateFile('large-core.ts', twentySmells, metric);
        expect(
            smellBreakdown.indices.techDebtRisk,
            'Tier 3 smells must be 100% isolated from techDebtRisk',
        ).toBe(cleanBreakdown.indices.techDebtRisk);
        expect(
            smellBreakdown.indices.techDebtRisk,
            'Epistemic ceiling must keep techDebtRisk strictly below 100',
        ).toBeLessThan(100);
        expect(
            smellBreakdown.indices.standardization,
            'Elastic log dampening must prevent drop to 0',
        ).toBeGreaterThan(70);
    });

    it('performs Bayesian dynamic smoothing and topological caller-callee cascading [S2]', () => {
        const partialTelemetry = {
            timestamp: FIXED_TELEMETRY_TIMESTAMP_MS,
            latency: { p99Ms: 12.0, budgetMs: 16.67 },
            execution: { lineCoveragePct: 92.0, branchCoveragePct: 88.0 },
        };
        const completeness = evaluateDynamicCompleteness(partialTelemetry);
        expect(completeness.completeness, 'Observed 2 of 5 axes must be 0.4').toBe(0.4);
        expect(completeness.observedAxes).toEqual(['L', 'E']);

        const smoothedVector = computeDynamicQualityVector(partialTelemetry, 95.0);
        expect(smoothedVector.T, 'Unobserved T axis must inherit prior score').toBe(95.0);
        expect(smoothedVector.M, 'Unobserved M axis must inherit prior score').toBe(95.0);
        expect(smoothedVector.C, 'Unobserved C axis must inherit prior score').toBe(95.0);
        expect(smoothedVector.E, 'Execution score with coverage must be smoothed').toBeGreaterThan(
            75.0,
        );

        const leafStaticRisk = computeStaticIssueRisk(
            buildSampleIssue({
                id: 'leaf-prf-01',
                rule: 'PRF-ALG-001',
                analyzer: 'performanceAnalyzer',
                severity: 'warning',
                message: 'Quadratic loop in math routine',
                file: 'src/core/math/solver.ts',
                line: 42,
            }),
            { ruleProbability: 0.9, semanticConfidence: 0.9, impactScope: 'cross_domain' },
        );
        const dispatcherCaller = {
            callerSymbol: 'TaskDispatcher.dispatchLoop',
            dynamicRisk: computeDynamicHotspotRisk({
                invocationsPerHour: 360_000,
                behavioralScope: 4.5,
                resourceConsumption: 9.0,
                businessSensitivity: 4.5,
            }),
            couplingWeight: 0.85,
        };

        const cascaded = fuseCascadedRisks(leafStaticRisk, undefined, [dispatcherCaller]);
        expect(
            cascaded.upstreamCascadedDynamicRisk,
            'Caller dynamic pressure must cascade into callee',
        ).toBeGreaterThan(3.0);
        expect(
            cascaded.fusedScore,
            'Topological cascading must amplify callee risk score',
        ).toBeGreaterThan(leafStaticRisk.normalizedRisk);
        expect(cascaded.isDualConfirmed).toBe(true);
    });

    it('grants approved refactoring idiom immunity against G-03 and +5.0 bonus [S3]', () => {
        const approvedEval = evaluateChangeQuality({
            filePath: 'src/core/complexEngine.ts',
            beforeContent: 'function processOrder() {\n  return 1;\n}',
            afterContent:
                'function processOrder() {\n  validate();\n  calculate();\n  return 1;\n}\n' +
                'function validate() {}\nfunction calculate() {}',
            beforeScore: 70.0,
            afterScore: 82.0,
            approvedPattern: {
                pattern: 'extract_function',
                originalSymbol: 'processOrder',
                deltaCC: -6,
                maxSubParamCount: 2,
                isNarrowScope: true,
            },
        });
        expect(approvedEval.isApprovedRefactoring).toBe(true);
        expect(approvedEval.refactoringBonus).toBe(5.0);
        expect(approvedEval.verdict).toBe('approved');
        expect(
            approvedEval.changeScore,
            'Approved refactoring score must include bonus',
        ).toBeGreaterThanOrEqual(17.0);
    });
});
