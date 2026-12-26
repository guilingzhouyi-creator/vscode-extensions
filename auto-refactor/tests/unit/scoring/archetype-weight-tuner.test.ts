/**
 * Module: Unit Test — Archetype-Aware Adaptive Weight Tuner Validation
 * File Path: tests/unit/scoring/archetype-weight-tuner.test.ts
 * Architecture Role: Verifies dynamic weight tuning according to project archetype
 *   (systems_runtime, game, library, stdlib, web, cli, demo), total weight mass
 *   conservation invariance, and QualityScorer dynamic composite scoring adaptation.
 * Dependencies & Triggers: Consumes vitest, ArchetypeWeightTuner, QualityScorer,
 *   and scoringTypes; executed via `vitest run` or `test-parallel`.
 * Responsibilities:
 *   1. Verify archetype-specific weight biases across registered project archetypes;
 *   2. Verify mathematical total weight mass conservation (|sum(W_tuned) - sum(W_base)| < 0.05);
 *   3. Verify graceful fallback on unknown or undefined archetype;
 *   4. Verify QualityScorer archetype injection and divergent composite scores.
 * Exit Semantics & Design Rationale: Pure in-memory scoring math tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { ArchetypeWeightTuner } from '../../../src/core/scoring/archetype-weight-tuner';
import { QualityScorer } from '../../../src/core/scoring/qualityScorer';
import {
    ALL_QUALITY_DIMENSIONS,
    DEFAULT_QUALITY_WEIGHTS,
} from '../../../src/core/scoring/scoringTypes';
import type { Issue, ProjectArchetype, ScanConfig } from '../../../src/core/types';

describe('Archetype-Aware Adaptive Weight Tuner', () => {
    it('applies domain-specific weight biases across systems, game, library, web, and demo', () => {
        const tuner = new ArchetypeWeightTuner();

        const sysWeights = tuner.tuneWeights('systems_runtime');
        expect(sysWeights.performanceEfficiency).toBeGreaterThan(sysWeights.commentQuality);
        expect(sysWeights.performanceEfficiency).toBeGreaterThan(
            DEFAULT_QUALITY_WEIGHTS.performanceEfficiency,
        );

        const gameWeights = tuner.tuneWeights('game');
        const gamePerfRatio =
            gameWeights.performanceEfficiency / DEFAULT_QUALITY_WEIGHTS.performanceEfficiency;
        expect(gamePerfRatio).toBeGreaterThanOrEqual(1.5);
        expect(gameWeights.commentQuality).toBeLessThan(DEFAULT_QUALITY_WEIGHTS.commentQuality);

        const libWeights = tuner.tuneWeights('library');
        expect(libWeights.standardization).toBeGreaterThan(DEFAULT_QUALITY_WEIGHTS.standardization);
        expect(libWeights.commentQuality).toBeGreaterThan(DEFAULT_QUALITY_WEIGHTS.commentQuality);

        const webWeights = tuner.tuneWeights('web');
        const webSecurityRatio = webWeights.codeSecurity / DEFAULT_QUALITY_WEIGHTS.codeSecurity;
        expect(webSecurityRatio).toBeGreaterThanOrEqual(1.3);
        expect(webSecurityRatio).toBeGreaterThan(
            webWeights.modernity / DEFAULT_QUALITY_WEIGHTS.modernity,
        );

        const demoWeights = tuner.tuneWeights('demo');
        expect(demoWeights.performanceEfficiency).toBeLessThan(
            DEFAULT_QUALITY_WEIGHTS.performanceEfficiency,
        );
    });

    it('preserves total weight mass within 0.05 across all archetypes', () => {
        const tuner = new ArchetypeWeightTuner();
        let baseMass = 0;
        for (const dim of ALL_QUALITY_DIMENSIONS) {
            baseMass += DEFAULT_QUALITY_WEIGHTS[dim];
        }

        const archetypes = ['systems_runtime', 'game', 'library', 'stdlib', 'web', 'cli', 'demo'];
        for (const arch of archetypes) {
            const tuned = tuner.tuneWeights(arch);
            let tunedMass = 0;
            for (const dim of ALL_QUALITY_DIMENSIONS) {
                tunedMass += tuned[dim];
            }
            expect(Math.abs(tunedMass - baseMass)).toBeLessThan(0.05);
        }
    });

    it('falls back gracefully to DEFAULT_QUALITY_WEIGHTS for undefined or unknown archetypes', () => {
        const tuner = new ArchetypeWeightTuner();

        expect(tuner.tuneWeights(undefined)).toEqual(DEFAULT_QUALITY_WEIGHTS);
        expect(
            tuner.tuneWeights('unknown_arbitrary_archetype' as unknown as ProjectArchetype),
        ).toEqual(DEFAULT_QUALITY_WEIGHTS);
    });

    it('integrates with QualityScorer to produce archetype-divergent scores and dynamic steering', () => {
        const sysScorer = new QualityScorer(undefined, 'systems_runtime');
        const demoScorer = new QualityScorer(undefined, 'demo');

        const perfIssue: Issue = {
            id: 'perf-io-1',
            rule: 'PRF-IO-001',
            analyzer: 'performance',
            message: 'Synchronous blocking I/O in render loop',
            severity: 'error',
            detail: {},
            location: {
                file: 'src/kernel.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 40 },
            },
        };

        const sysScore = sysScorer.evaluateFile('src/kernel.ts', [perfIssue]);
        const demoScore = demoScorer.evaluateFile('src/kernel.ts', [perfIssue]);

        expect(sysScore.compositeScore).toBeLessThan(demoScore.compositeScore);
        expect(sysScore.weights.performanceEfficiency).toBeGreaterThan(
            demoScore.weights.performanceEfficiency,
        );

        const dynamicScorer = new QualityScorer();
        const gameConfig = { archetype: 'game', analyzers: {} } as unknown as ScanConfig;
        const gameScore = dynamicScorer.evaluateFile(
            'src/player.gd',
            [perfIssue],
            null,
            gameConfig,
        );
        expect(gameScore.weights.performanceEfficiency).toBeGreaterThan(
            DEFAULT_QUALITY_WEIGHTS.performanceEfficiency,
        );
    });
});
