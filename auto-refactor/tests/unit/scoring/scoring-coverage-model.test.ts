/**
 * Module: Unit Tests — Scoring Coverage Model Symmetry
 * File Path: tests/unit/scoring/scoring-coverage-model.test.ts
 * Architecture Role: Enforces SSOT closure between DIMENSION_ANALYZERS in scoringTypes.ts
 *     and dimensionDeductionSources() in dimension-deductions.ts.
 * Dependencies & Triggers: Consumes vitest, scoringTypes, and dimension-deductions;
 *     executed under Vitest unit test runs.
 * Responsibilities: Assert every deduction table / family emitter appears in
 *     DIMENSION_ANALYZERS and every quality dimension declares non-empty analyzer feeds.
 * Exit Semantics & Design Rationale: Zero-I/O structural parity check; prevents silent
 *     scoring under-coverage whenever rules map analyzers into quality dimensions.
 */
import { describe, expect, it } from 'vitest';
import { dimensionDeductionSources } from '../../../src/core/scoring/dimension-deductions';
import {
    ALL_QUALITY_DIMENSIONS,
    DIMENSION_ANALYZERS,
    type QualityDimension,
} from '../../../src/core/scoring/scoringTypes';

const FAMILY_DEDUCTION_SOURCES: Partial<Record<QualityDimension, readonly string[]>> = {
    architectureConsistency: ['architecture', 'dependency-graph'],
    codeSecurity: ['architecture', 'security', 'secrets'],
    performanceEfficiency: ['performance'],
};

function mergeDeductionEmitters(): Record<string, Set<string>> {
    const emitters: Record<string, Set<string>> = {};
    const tableSources = dimensionDeductionSources();

    for (const [dim, analyzers] of Object.entries(tableSources)) {
        emitters[dim] = new Set(analyzers);
    }
    for (const [dim, analyzers] of Object.entries(FAMILY_DEDUCTION_SOURCES)) {
        if (!emitters[dim]) emitters[dim] = new Set();
        for (const analyzerId of analyzers ?? []) {
            emitters[dim].add(analyzerId);
        }
    }
    return emitters;
}

describe('Scoring Coverage — DIMENSION_ANALYZERS & Deduction Table Closure', () => {
    it('declares every deduction emitter in DIMENSION_ANALYZERS across all table dimensions', () => {
        const emitters = mergeDeductionEmitters();
        const dimensionKeys = Object.keys(emitters);
        expect(dimensionKeys.length).toBeGreaterThanOrEqual(8);

        for (const dim of dimensionKeys) {
            const declared = new Set(DIMENSION_ANALYZERS[dim as QualityDimension] ?? []);
            for (const emitter of emitters[dim]) {
                expect(declared.has(emitter)).toBe(true);
            }
        }

        for (const dim of ALL_QUALITY_DIMENSIONS) {
            expect(DIMENSION_ANALYZERS[dim].length).toBeGreaterThan(0);
        }
    });
});
