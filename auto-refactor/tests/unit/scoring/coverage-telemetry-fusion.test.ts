/**
 * Module: Coverage telemetry fusion regression tests
 * File Path: tests/unit/scoring/coverage-telemetry-fusion.test.ts
 * Architecture Role: Verify that LCOV evidence drives the risk fusion contracts.
 * Dependencies & Triggers: Vitest, the LCOV ingester, and risk fusion engine.
 * Responsibilities: Cover profile resolution, damping tiers, and cross-plane risk.
 * Exit Semantics & Design Rationale: In-memory records keep coverage and risk deterministic.
 */
import { expect, it } from 'vitest';
import { RiskFusionEngine } from '../../../src/core/scoring/risk-fusion-engine';
import type { StaticIssueRisk } from '../../../src/core/scoring/static-quality-model';
import { LcovIngester } from '../../../src/core/telemetry/lcov-ingester';
import type { FileCoverageProfile } from '../../../src/core/telemetry/lcov-ingester';

const COVERAGE_TEXT = `
TN:
SF:src/core/complex-algorithm.ts
DA:1,1
DA:2,1
DA:3,10
DA:4,0
DA:5,0
LF:5
LH:3
BRF:4
BRH:2
end_of_record
SF:src/core/well-tested.ts
DA:10,5
DA:11,5
DA:12,5
DA:13,5
LF:4
LH:4
BRF:2
BRH:2
end_of_record
`;

const WELL_TESTED: FileCoverageProfile = {
    filePath: 'src/math.ts',
    linesFound: 10,
    linesHit: 10,
    lineCoverageRatio: 1,
    branchesFound: 4,
    branchesHit: 4,
    branchCoverageRatio: 1,
    lineHits: new Map([
        [5, 12],
        [6, 12],
    ]),
};

const PARTLY_TESTED: FileCoverageProfile = {
    filePath: 'src/parser.ts',
    linesFound: 10,
    linesHit: 5,
    lineCoverageRatio: 0.5,
    branchesFound: 2,
    branchesHit: 1,
    branchCoverageRatio: 0.5,
    lineHits: new Map([
        [20, 0],
        [21, 5],
    ]),
};

const COMPLEXITY_FINDING: StaticIssueRisk = {
    issueId: 'CPX-HOP-001:src/core/eval.ts:42',
    rule: 'CPX-HOP-001',
    P: 1,
    C: 0.8,
    I: 5,
    rawRisk: 4,
    normalizedRisk: 4,
    affectedAxis: 'M',
};

const FULL_EVALUATOR_COVERAGE: FileCoverageProfile = {
    filePath: 'src/core/eval.ts',
    linesFound: 20,
    linesHit: 20,
    lineCoverageRatio: 1,
    branchesFound: 5,
    branchesHit: 5,
    branchCoverageRatio: 1,
    lineHits: new Map([[42, 50]]),
};

it('looks up LCOV profiles by Windows-style path and basename', () => {
    const ingester = new LcovIngester();
    const profiles = ingester.parse(COVERAGE_TEXT);
    expect(profiles.size).toBe(2);

    const complex = ingester.findProfile('src\\core\\complex-algorithm.ts', profiles);
    expect(complex).toMatchObject({
        linesFound: 5,
        linesHit: 3,
        lineCoverageRatio: 0.6,
        branchCoverageRatio: 0.5,
    });
    expect(complex?.lineHits.get(3)).toBe(10);
    expect(complex?.lineHits.get(4)).toBe(0);
    expect(ingester.findProfile('well-tested.ts', profiles)).toMatchObject({
        lineCoverageRatio: 1,
        branchCoverageRatio: 1,
    });
});

it.each([
    { profile: WELL_TESTED, line: 5, status: 'well_covered', dampingMultiplier: 0.5 },
    { profile: PARTLY_TESTED, line: 20, status: 'uncovered_high_risk', dampingMultiplier: 1.8 },
    { profile: PARTLY_TESTED, line: 21, status: 'moderate_coverage', dampingMultiplier: 1 },
    { profile: undefined, line: 10, status: 'unmonitored', dampingMultiplier: 1 },
])(
    'applies $dampingMultiplier to $status coverage',
    ({ profile, line, status, dampingMultiplier }) => {
        expect(new LcovIngester().evaluateCoverageDamping(profile, line)).toMatchObject({
            status,
            dampingMultiplier,
        });
    },
);

it('suppresses static complexity risk when CI coverage exercises the line', () => {
    const evidence = new LcovIngester().asDynamicEvidence(
        FULL_EVALUATOR_COVERAGE,
        42,
        COMPLEXITY_FINDING.rule,
    );
    const fused = new RiskFusionEngine().evaluateIssue(COMPLEXITY_FINDING, evidence);
    expect(fused.suppressionApplied).toBe(true);
    expect(fused.fusedScore).toBeLessThan(2);
});

it('confirms critical risk when CI coverage never exercises the complex line', () => {
    const uncovered: FileCoverageProfile = {
        ...FULL_EVALUATOR_COVERAGE,
        linesHit: 3,
        lineCoverageRatio: 0.15,
        branchesHit: 0,
        branchCoverageRatio: 0,
        lineHits: new Map([[42, 0]]),
    };
    const evidence = new LcovIngester().asDynamicEvidence(uncovered, 42, COMPLEXITY_FINDING.rule);
    expect(new RiskFusionEngine().evaluateIssue(COMPLEXITY_FINDING, evidence)).toMatchObject({
        isDualConfirmed: true,
        level: 'critical',
    });
});
