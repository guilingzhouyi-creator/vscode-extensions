/**
 * Module: Unit Tests — Trajectory Recipe Extraction & Praxis Facade
 * File Path: tests/unit/trajectory/trajectory-recipe-extraction.test.ts
 * Architecture Role: Verifies synthesis of all 12 Bad-to-Good refactoring recipe categories,
 *     precondition matching over learned recipes, and the Praxis trajectory learning facade.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `TrajectoryRecipeExtractor`, `RegressionTrajectoryDetector`, and
 *     `createTrajectoryLearningService`.
 * Responsibilities:
 *     1. Parameterized verification of CASE-01..CASE-12 recipe categories, IDs, and ops;
 *     2. Precondition matching for `object-pool-lifecycle` and `shim-elimination` (CASE-14);
 *     3. Praxis facade `learnFromTrajectory` verdict and 100-cycle latency smoke (CASE-16).
 * Exit Semantics & Design Rationale: Pure in-memory fixture-driven verification.
 */

import { describe, expect, it } from 'vitest';
import { createTrajectoryLearningService } from '../../../src/core/praxis/trajectory-learning-service';
import { TrajectoryRecipeExtractor } from '../../../src/core/trajectory/recipe-extractor';
import { RegressionTrajectoryDetector } from '../../../src/core/trajectory/regression-trajectory-detector';
import { RECIPE_EXTRACTION_CASES } from './trajectory-learning-fixtures';
import {
    CANDIDATE_POOL_CODE,
    CANDIDATE_SHIM_CODE,
    FLIP_FLOP_REVISIONS,
} from './trajectory-regression-fixtures';

describe('TrajectoryRecipeExtractor 12-pattern synthesis', () => {
    const extractor = new TrajectoryRecipeExtractor();

    it.each(RECIPE_EXTRACTION_CASES)(
        'synthesizes $label',
        ({ category, recipePrefix, expectedOps, input }) => {
            const recipe = extractor.extractRecipeFromTrajectory(input);
            expect(recipe).toBeDefined();
            expect(recipe?.category).toBe(category);
            expect(recipe?.recipeId.startsWith(recipePrefix)).toBe(true);
            expect(
                recipe?.operations
                    .map((operation) => operation.opKind)
                    .slice(0, expectedOps.length),
            ).toEqual(expectedOps);
        },
    );
});

describe('Praxis trajectory learning matching and facade SLA', () => {
    it('matches preconditions across registered recipes and completes Praxis verdicts quickly', async () => {
        const extractor = new TrajectoryRecipeExtractor();
        const detector = new RegressionTrajectoryDetector();
        const service = createTrajectoryLearningService(extractor, detector);

        for (const caseSpec of RECIPE_EXTRACTION_CASES) {
            const extracted = extractor.extractRecipeFromTrajectory(caseSpec.input);
            if (extracted) {
                service.registerRecipe(extracted);
            }
        }

        const poolMatches = service.matchRecipes(CANDIDATE_POOL_CODE, 'gdscript');
        expect(poolMatches.some((match) => match.category === 'object-pool-lifecycle')).toBe(true);

        const shimMatches = service.matchRecipes(CANDIDATE_SHIM_CODE, 'gdscript');
        expect(shimMatches.some((match) => match.category === 'shim-elimination')).toBe(true);

        const poolCase = RECIPE_EXTRACTION_CASES[3];
        const verdict = await service.learnFromTrajectory({ ...poolCase.input, churnRatio: 0.4 });
        expect(verdict.hasBadToGoodImprovement).toBe(true);
        expect(verdict.qualityDelta).toBeGreaterThan(0);
        expect(verdict.qualityVelocity).toBeGreaterThan(0);
        expect(verdict.generalizationIndex).toBeNull();
        expect(verdict.measurements.generalizationIndex.status).toBe('unmeasured');
        expect(verdict.extractedRecipe).toBeDefined();

        const startMs = Date.now();
        for (let iter = 0; iter < 100; iter += 1) {
            service.matchRecipes(CANDIDATE_POOL_CODE, 'gdscript');
            service.matchRecipes(CANDIDATE_SHIM_CODE, 'gdscript');
            detector.detectRegressions('src/test.ts', FLIP_FLOP_REVISIONS);
        }
        const avgMs = (Date.now() - startMs) / 100;
        expect(avgMs).toBeLessThan(15.0);
    });
});
