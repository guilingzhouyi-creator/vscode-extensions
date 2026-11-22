/**
 * Module: Unit Tests — Project-Scale Progressive Governance Evaluator
 * File Path: tests/unit/governance/project-governance-evaluator.test.ts
 * Architecture Role: Verifies 3-stage lifecycle severity calibration (`prototype`, `stable`,
 *     `enterprise`), zero-inflation bonus policy, over-abstraction anti-gaming warnings,
 *     and technical-debt grade deductions.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `evaluateProjectGovernance` from `src/core/scoring/project-governance-evaluator`.
 * Responsibilities:
 *     1. Verify monotonic severity/deduction escalation across prototype -> stable -> enterprise;
 *     2. Verify clean reuse bonus remains zero-padded and below epistemic ceiling 100;
 *     3. Verify over-abstraction nullification warnings and severe debt grade `D` assignment.
 * Exit Semantics & Design Rationale: Pure deterministic governance scoring assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    evaluateProjectGovernance,
    type ProjectGovernanceInput,
} from '../../../src/core/scoring/project-governance-evaluator';

const SAMPLE_METRICS: Omit<ProjectGovernanceInput, 'stage'> = {
    totalFiles: 100,
    totalLOC: 10000,
    distributedRedundancyCount: 2,
    pseudoSharedLibraryCount: 1,
    unboundedUtilityCreepCount: 1,
    godObjectUtilityCount: 1,
    overAbstractionCount: 0,
    unpooledHotspotCount: 1,
    unsoundPoolCount: 0,
    negativeRoiPoolCount: 0,
    cleanSharedLibraryCount: 2,
    soundPoolCount: 1,
    issues: [
        {
            id: 'issue-1',
            analyzer: 'complexity',
            rule: 'CPX-RED-001',
            severity: 'warning',
            message: 'Distributed redundancy warning',
            detail: {},
            location: {
                file: 'src/sample.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
        },
    ],
};

describe('ProjectGovernanceEvaluator lifecycle stage calibration', () => {
    it('escalates deductions strictly across prototype, stable, and enterprise stages', () => {
        const protoOutcome = evaluateProjectGovernance({ ...SAMPLE_METRICS, stage: 'prototype' });
        expect(protoOutcome.stage).toBe('prototype');
        expect(protoOutcome.calibratedIssues[0].severity).toBe('warning');

        const stableOutcome = evaluateProjectGovernance({ ...SAMPLE_METRICS, stage: 'stable' });
        expect(stableOutcome.stage).toBe('stable');
        expect(stableOutcome.calibratedIssues[0].severity).toBe('warning');
        expect(stableOutcome.compositeScore).toBeLessThan(protoOutcome.compositeScore);

        const enterpriseOutcome = evaluateProjectGovernance({
            ...SAMPLE_METRICS,
            stage: 'enterprise',
        });
        expect(enterpriseOutcome.stage).toBe('enterprise');
        expect(enterpriseOutcome.compositeScore).toBeLessThan(stableOutcome.compositeScore);
    });
});

describe('ProjectGovernanceEvaluator anti-gaming protection and debt grades', () => {
    it('enforces epistemic ceiling below 100 and warns on over-abstraction gaming', () => {
        const cleanInput: ProjectGovernanceInput = {
            stage: 'stable',
            totalFiles: 50,
            totalLOC: 5000,
            distributedRedundancyCount: 0,
            pseudoSharedLibraryCount: 0,
            unboundedUtilityCreepCount: 0,
            godObjectUtilityCount: 0,
            overAbstractionCount: 0,
            unpooledHotspotCount: 0,
            unsoundPoolCount: 0,
            negativeRoiPoolCount: 0,
            cleanSharedLibraryCount: 3,
            soundPoolCount: 2,
            issues: [],
        };

        const cleanOutcome = evaluateProjectGovernance(cleanInput);
        expect(cleanOutcome.bonuses.cleanReuseBonus).toBe(0);
        expect(cleanOutcome.compositeScore).toBeGreaterThan(99);
        expect(cleanOutcome.compositeScore).toBeLessThan(100);
        expect(cleanOutcome.grade).toBe('A+');

        const gamingOutcome = evaluateProjectGovernance({
            ...cleanInput,
            overAbstractionCount: 1,
        });
        expect(gamingOutcome.bonuses.cleanReuseBonus).toBe(0);
        expect(gamingOutcome.antiGamingWarnings.length).toBeGreaterThanOrEqual(1);
        expect(gamingOutcome.antiGamingWarnings[0]).toContain('over-abstraction');
    });

    it('assigns grade D and positive category deductions under severe enterprise debt', () => {
        const debtOutcome = evaluateProjectGovernance({
            stage: 'enterprise',
            totalFiles: 200,
            totalLOC: 30000,
            distributedRedundancyCount: 4,
            pseudoSharedLibraryCount: 3,
            unboundedUtilityCreepCount: 3,
            godObjectUtilityCount: 2,
            overAbstractionCount: 2,
            unpooledHotspotCount: 3,
            unsoundPoolCount: 2,
            negativeRoiPoolCount: 1,
            cleanSharedLibraryCount: 0,
            soundPoolCount: 0,
            issues: [],
        });

        expect(debtOutcome.compositeScore).toBeLessThan(70);
        expect(debtOutcome.grade).toBe('D');
        expect(debtOutcome.deductions.distributedRedundancy).toBeGreaterThan(0);
        expect(debtOutcome.deductions.roleDrift).toBeGreaterThan(0);
        expect(debtOutcome.deductions.godUtils).toBeGreaterThan(0);
        expect(debtOutcome.deductions.poolingFlaws).toBeGreaterThan(0);
    });
});
