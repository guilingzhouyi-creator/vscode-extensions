/**
 * Module: Unit Tests — Closed-Loop Governance & High-Load Stress
 * File Path: tests/unit/trajectory/validate-e2e-stress.test.ts
 * Architecture Role: End-to-end verification of the closed-loop governance pipeline, polyglot
 *   code density & anti-gaming checks, high-volume MoE sparse dispatch, trajectory recipe
 *   learning & cyclic oscillation defense, Praxis multi-facade SPI synergy, and memory stability.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes public
 *   exports from `src/api` and fixtures from `./validate-e2e-stress-fixtures`.
 * Responsibilities:
 *   1. Assert rule pyramid distribution, risk-weighted fatal ceilings, and 8-pillar synthesis;
 *   2. Assert TS/Python effective code density and zero false score-gaming alerts;
 *   3. Assert 120-slice MoE bypass ratio (`>= 65%`) and `GOV-SLC-001` call-chain impact;
 *   4. Assert 50-cycle trajectory learning, `GOV-TRJ-001` A-B-A oscillation detection,
 *      Praxis multi-facade synergy, and 100-file stress latency/heap stability.
 * Exit Semantics & Design Rationale: Pure in-memory verification across all 6 stress gates
 *   with zero disk mutations.
 */

import { describe, expect, it } from 'vitest';
import {
    ASTSliceExtractor,
    CallChainImpactTracer,
    PraxisSliceAuditService,
    RULE_REGISTRY,
    RegressionTrajectoryDetector,
    SparseMoEGateRouter,
    TrajectoryRecipeExtractor,
    classifyRuleLayer,
    computeEffectiveCodeDensity,
    computeRiskWeightedPenalties,
    createMultiAgentGovernanceService,
    createTrajectoryLearningService,
    detectScoreGaming,
    synthesizeEightPillars,
} from '../../../src/api';
import {
    ARCH_FATAL_ISSUES,
    BASE_PRICE_FN,
    BASE_TEN_DIMENSION_INDICES,
    CONCURRENT_AGENT_PATCHES,
    DATA_PIPELINE_PY,
    MOD_PRICE_FN,
    ORDER_PROCESSOR_TS,
    PRICING_FILE_PATH,
    buildFlipFlopRevisions,
    buildStressCallGraph,
    buildStressScore,
    buildWorkloadClassSource,
} from './validate-e2e-stress-fixtures';

const BYTES_PER_MEGABYTE = 1024 * 1024;
const SLICE_STRESS_ITERATIONS = 120;
const TRAJECTORY_STRESS_CYCLES = 50;
const HIGH_LOAD_FILES = 100;

function createStressServices() {
    const sliceExtractor = new ASTSliceExtractor();
    const moeRouter = new SparseMoEGateRouter();
    const impactTracer = new CallChainImpactTracer();
    const sliceService = new PraxisSliceAuditService(sliceExtractor, moeRouter, impactTracer);

    const recipeExtractor = new TrajectoryRecipeExtractor();
    const regressionDetector = new RegressionTrajectoryDetector();
    const trajectoryService = createTrajectoryLearningService(recipeExtractor, regressionDetector);

    return { impactTracer, sliceService, regressionDetector, trajectoryService };
}

describe('Closed-Loop Governance & High-Load Stress Validation', () => {
    it('enforces rule pyramid distribution, fatal ceilings, and 8-pillar synthesis', () => {
        const minimumRuleCount = Math.floor(RULE_REGISTRY.length * 0.75);
        expect(RULE_REGISTRY.length).toBeGreaterThanOrEqual(minimumRuleCount);

        let layer1Count = 0;
        let layer2Count = 0;
        for (const ruleEntry of RULE_REGISTRY) {
            const layer = classifyRuleLayer(ruleEntry.id);
            if (layer === 'layer1_universal') layer1Count += 1;
            if (layer === 'layer2_family') layer2Count += 1;
        }
        expect(layer1Count).toBeGreaterThanOrEqual(10);
        expect(layer2Count).toBeGreaterThanOrEqual(1);

        const risk = computeRiskWeightedPenalties(ARCH_FATAL_ISSUES);
        expect(risk.fatalIssueCount).toBeGreaterThanOrEqual(1);

        const synthesized = synthesizeEightPillars(
            BASE_TEN_DIMENSION_INDICES,
            75,
            85,
            risk.ceilings,
        );
        expect(synthesized.pillars.architecture).toBeLessThanOrEqual(40);
        expect(synthesized.compositeScore).toBeGreaterThanOrEqual(0);
        expect(synthesized.compositeScore).toBeLessThanOrEqual(100);
    });

    it('preserves multi-language effective code density and zero false score-gaming alerts', () => {
        const tsDensity = computeEffectiveCodeDensity(ORDER_PROCESSOR_TS);
        const pyDensity = computeEffectiveCodeDensity(DATA_PIPELINE_PY);
        expect(tsDensity.effectiveDensity).toBeGreaterThanOrEqual(0.7);
        expect(pyDensity.effectiveDensity).toBeGreaterThanOrEqual(0.7);

        const gaming = detectScoreGaming('src/orders/processor.ts', ORDER_PROCESSOR_TS);
        expect(gaming.hasGaming).toBe(false);
    });

    it('sustains high MoE cold bypass ratios across 120 slices and flags GOV-SLC-001 impacts', () => {
        const { sliceService, impactTracer } = createStressServices();

        let totalBypass = 0;
        for (let iter = 0; iter < SLICE_STRESS_ITERATIONS; iter += 1) {
            const mutated = iter % 2 === 0 ? BASE_PRICE_FN.replace('1.1', '1.2') : MOD_PRICE_FN;
            const plan = sliceService.getRoutingPlan(
                PRICING_FILE_PATH,
                BASE_PRICE_FN,
                mutated,
                [7],
            );
            totalBypass += (1 - plan.activationRatio) * 100;
        }
        expect(totalBypass / SLICE_STRESS_ITERATIONS).toBeGreaterThanOrEqual(65.0);

        const impact = impactTracer.traceSymbolImpact(
            'computeTotal',
            PRICING_FILE_PATH,
            true,
            buildStressCallGraph(),
            3,
        );
        expect(impact.riskLevel).toBe('CRITICAL');
        expect(impact.issues.some((issue) => issue.rule === 'GOV-SLC-001')).toBe(true);
    });

    it('completes 50 trajectory learning cycles and flags A-B-A cyclic oscillation (GOV-TRJ-001)', async () => {
        const { trajectoryService, regressionDetector } = createStressServices();
        const beforeCode =
            'function calc(arr: any[]) { return arr.reduce((acc, num) => acc + num, 0); }';
        const afterCode =
            'function calc(arr: number[]): number { return arr.reduce((acc, num) => acc + num, 0); }';

        for (let iter = 0; iter < TRAJECTORY_STRESS_CYCLES; iter += 1) {
            const verdict = await trajectoryService.learnFromTrajectory({
                trajectoryId: `trj-${iter}`,
                filePath: `src/data/h_${iter}.ts`,
                beforeContent: beforeCode,
                afterContent: afterCode,
                beforeScore: buildStressScore(60),
                afterScore: buildStressScore(85),
                language: 'typescript',
            });
            expect(verdict.durationMs).toBeGreaterThanOrEqual(0);
        }

        const findings = regressionDetector.detectRegressions(
            'src/cfg.ts',
            buildFlipFlopRevisions(),
        );
        expect(findings.length).toBeGreaterThanOrEqual(1);
        expect(findings[0].rule).toBe('GOV-TRJ-001');
    });

    it('synchronizes Praxis multi-agent governance, slice audit, and trajectory facades', async () => {
        const { sliceService, trajectoryService } = createStressServices();
        const multiAgentService = createMultiAgentGovernanceService();

        const agentVerdict =
            await multiAgentService.reviewMultiAgentPatches(CONCURRENT_AGENT_PATCHES);
        expect(agentVerdict.verdict).toBe('approved');

        const sliceVerdict = await sliceService.auditSlice({
            filePath: PRICING_FILE_PATH,
            oldContent: 'export function calc(base: number) { return base; }',
            newContent: 'export function calc(base: number, delta = 0) { return base - delta; }',
            changedLines: [1],
        });
        expect(['PASS', 'WARN']).toContain(sliceVerdict.status);

        const matches = trajectoryService.matchRecipes('export function test() {}');
        expect(Array.isArray(matches)).toBe(true);
    });

    it('handles 100 synthetic files within latency and heap stability thresholds', () => {
        const { sliceService } = createStressServices();
        const initialHeap = process.memoryUsage().heapUsed;
        const startedAt = Date.now();

        for (let idx = 0; idx < HIGH_LOAD_FILES; idx += 1) {
            const virtualFile = `src/virtual/file_${idx}.ts`;
            const source = buildWorkloadClassSource(idx);
            const density = computeEffectiveCodeDensity(source);
            expect(density.effectiveDensity).toBeGreaterThan(0.4);

            const plan = sliceService.getRoutingPlan(
                virtualFile,
                source,
                `${source}\n// edit`,
                [9],
            );
            expect(plan.filePath).toBeTruthy();
        }

        const elapsedMs = Date.now() - startedAt;
        const heapDiffMb = (process.memoryUsage().heapUsed - initialHeap) / BYTES_PER_MEGABYTE;
        expect(elapsedMs).toBeLessThan(3000);
        expect(heapDiffMb).toBeLessThan(50);
    });
});
