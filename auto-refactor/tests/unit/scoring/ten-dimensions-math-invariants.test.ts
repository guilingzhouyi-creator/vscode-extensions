/**
 * Module: Unit Tests — Ten-Dimension & Statistical Invariant Verification
 * File Path: tests/unit/scoring/ten-dimensions-math-invariants.test.ts
 * Architecture Role: Regression suite locking Milestone 1 mathematical invariants:
 *   micro-file smoothing, macro Jensen-free splitting invariance, strict-absolute security
 *   non-dilution, eight-pillar data mapping, static unmeasured-axis exclusion, tri-plane
 *   simplex rounding, CPX single-axis attribution, C0-anchored logistic saturation, continuous
 *   QSR/Sortino ratios, SQALE percentage display, and 10D delta-method uncertainty.
 * Dependencies & Triggers: Vitest runner; exercises scoring, math, and reporting modules.
 * Responsibilities: Verify every mathematical fix with deterministic boundary assertions.
 * Exit Semantics & Design Rationale: Pure in-memory unit checks without filesystem side effects.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { QualityScorer } from '../../../src/core/scoring/qualityScorer';
import { synthesizeEightPillars } from '../../../src/core/scoring/eight-pillar-model';
import {
    computeStaticQualityScore,
    synthesizeStaticQualityVector,
} from '../../../src/core/scoring/static-quality-model';
import {
    computeUnifiedQualityScore,
    resolveAdaptiveFusionWeights,
} from '../../../src/core/scoring/fusion-scorer';
import { applyLogisticSaturation } from '../../../src/core/math/saturation-curves';
import { computeQualityRiskRatios } from '../../../src/core/scoring/quantitative-risk-model';
import { propagateQualityUncertainty } from '../../../src/core/scoring/quality-uncertainty';
import { getDimensionRulesForAnalyzer } from '../../../src/core/scoring/dimension-rule-table';
import { printQualityScoreAssessment } from '../../../src/core/reporting/quality-printer';
import { printTerminalDashboard } from '../../../src/cli/self-audit-dashboard';
import { getReporter } from '../../../src/core/reporters/reporter-registry';
import type { FileMetric, Issue, ScanConfig, ScanReport } from '../../../src/core/types';
import {
    ALL_QUALITY_DIMENSIONS,
    type QualityDimension,
    type QualityScoreBreakdown,
} from '../../../src/core/scoring/scoringTypes';

function makeMetric(file: string, lines: number): FileMetric {
    return {
        file,
        lines,
        nonBlankLines: lines,
        functions: 1,
        maxNestingDepth: 1,
        topLevelDeclarations: 1,
        exportedSymbols: 1,
    };
}

function makeIssue(
    file: string,
    analyzer: string,
    rule: string,
    severity: 'error' | 'warning' = 'warning',
): Issue {
    return {
        id: `${analyzer}:${rule}:${file}:1`,
        analyzer,
        rule,
        severity,
        message: `Finding for ${rule}`,
        location: { file, start: { line: 1, column: 1 }, end: { line: 1, column: 5 } },
    };
}

describe('Ten-Dimensions Mathematical & Statistical Invariants', () => {
    it('enforces micro-file scale smoothing below 100 LOC without clamping to 1', () => {
        const scorer = new QualityScorer();
        const issues = [makeIssue('src/tiny.ts', 'complexity', 'CPX-001', 'warning')];
        const tinyScore = scorer.evaluateFile('src/tiny.ts', issues, makeMetric('src/tiny.ts', 10));
        const baseScore = scorer.evaluateFile(
            'src/base.ts',
            issues,
            makeMetric('src/base.ts', 100),
        );
        expect(tinyScore.indices.maintainability).toBeLessThan(baseScore.indices.maintainability);
    });

    it('guarantees splitting invariance under opt-in macro-jensen-free project aggregation', () => {
        const scorer = new QualityScorer();
        const cfg = {
            root: '.',
            scoring: { quality: { projectAggregationMode: 'macro-jensen-free' } },
        } as unknown as ScanConfig;
        const singleMetric = makeMetric('src/big.ts', 1000);
        const bigIssues = [
            makeIssue('src/big.ts', 'complexity', 'CPX-001', 'warning'),
            makeIssue('src/big.ts', 'complexity', 'CPX-001', 'warning'),
            makeIssue('src/big.ts', 'complexity', 'CPX-001', 'warning'),
        ];
        const singleMap = {
            'src/big.ts': scorer.evaluateFile('src/big.ts', bigIssues, singleMetric, cfg),
        };
        const unsplit = scorer.evaluateProject(singleMap, [singleMetric], cfg, bigIssues);

        const splitMetrics: FileMetric[] = [];
        const splitMap: Record<string, QualityScoreBreakdown> = {};
        const splitIssues = bigIssues.map((iss) => ({
            ...iss,
            location: { ...iss.location, file: 'src/part-0.ts' },
        }));
        for (let i = 0; i < 10; i++) {
            const fp = `src/part-${i}.ts`;
            const m = makeMetric(fp, 100);
            splitMetrics.push(m);
            splitMap[fp] = scorer.evaluateFile(fp, i === 0 ? splitIssues : [], m, cfg);
        }
        const split = scorer.evaluateProject(splitMap, splitMetrics, cfg, splitIssues);
        expect(split.indices.maintainability).toBeCloseTo(unsplit.indices.maintainability, 2);
    });

    it('prevents security dilution in strict-absolute mode and always exposes worstFileSecurityScore', () => {
        const scorer = new QualityScorer();
        const vulnIssue = makeIssue('src/auth.ts', 'security', 'SEC-VUL-001', 'error');
        const metrics: FileMetric[] = [makeMetric('src/auth.ts', 100)];
        const fileScores: Record<string, QualityScoreBreakdown> = {
            'src/auth.ts': scorer.evaluateFile('src/auth.ts', [vulnIssue], metrics[0]),
        };
        for (let i = 0; i < 19; i++) {
            const cleanFile = `src/clean-${i}.ts`;
            const m = makeMetric(cleanFile, 500);
            metrics.push(m);
            fileScores[cleanFile] = scorer.evaluateFile(cleanFile, [], m);
        }

        const defaultProj = scorer.evaluateProject(fileScores, metrics, undefined, [vulnIssue]);
        expect(defaultProj.worstFileSecurityScore).toBe(
            fileScores['src/auth.ts'].indices.codeSecurity,
        );
        expect(defaultProj.dispersionAdjustedComposite).toBeLessThanOrEqual(
            defaultProj.compositeScore,
        );

        const strictCfg = {
            root: '.',
            scoring: { quality: { securityAggregationMode: 'strict-absolute' } },
        } as unknown as ScanConfig;
        const strictProj = scorer.evaluateProject(fileScores, metrics, strictCfg, [vulnIssue]);
        expect(strictProj.indices.codeSecurity).toBeLessThanOrEqual(
            fileScores['src/auth.ts'].indices.codeSecurity,
        );
        expect(strictProj.indices.codeSecurity).toBeLessThan(80);
    });

    it('maps eight-pillar data to duplication & semanticPurity and filters unmeasured Q_s axes', () => {
        const indices = Object.fromEntries(ALL_QUALITY_DIMENSIONS.map((d) => [d, 100])) as Record<
            QualityDimension,
            number
        >;
        indices.duplication = 60;
        indices.semanticPurity = 80;
        indices.maintainability = 50;

        const pillars = synthesizeEightPillars(indices);
        expect(pillars.pillars.data).toBe(70);

        const vec = synthesizeStaticQualityVector(
            indices,
            {},
            {
                notEvaluated: ['codeSecurity', 'modernity'],
            },
        );
        expect(vec.unmeasuredAxes).toEqual(['T', 'S']);
        const qsMeasured = computeStaticQualityScore(vec);
        const qsNaive = computeStaticQualityScore({ ...vec, unmeasuredAxes: undefined });
        expect(qsMeasured).toBeLessThan(qsNaive);
        const qsGeom = computeStaticQualityScore(vec, {}, { mode: 'geometric' });
        expect(qsGeom).toBeLessThanOrEqual(qsMeasured);
    });

    it('preserves exact simplex weight sum W_s + W_d + W_f === 1.00 across arbitrary ratios', () => {
        const w1 = resolveAdaptiveFusionWeights(
            { supervisorWeights: { Ws: 1 / 3, Wd: 1 / 3, Wf: 1 / 3 } },
            true,
            true,
        );
        expect(w1.Ws + w1.Wd + w1.Wf).toBeCloseTo(1.0, 10);
        const w2 = resolveAdaptiveFusionWeights({ domain: 'core_framework' }, true, true);
        expect(w2.Ws + w2.Wd + w2.Wf).toBeCloseTo(1.0, 10);

        const vec = synthesizeStaticQualityVector(
            Object.fromEntries(ALL_QUALITY_DIMENSIONS.map((d) => [d, 90])) as Record<
                QualityDimension,
                number
            >,
        );
        const geom = computeUnifiedQualityScore(vec, { L: 20, T: 20, M: 20, C: 20, E: 20 }, 90, {
            fusionMode: 'geometric',
        });
        const linear = computeUnifiedQualityScore(vec, { L: 20, T: 20, M: 20, C: 20, E: 20 }, 90, {
            fusionMode: 'linear',
        });
        expect(geom.totalScore).toBeLessThan(linear.totalScore);
    });

    it('prevents CPX maintainability rules from double-deducting performanceEfficiency', () => {
        const cpxRules = getDimensionRulesForAnalyzer('complexity');
        const nestIssue = makeIssue('src/a.ts', 'complexity', 'CPX-NEST-001', 'warning');
        const matchedDims = new Set<string>();
        for (const r of cpxRules) {
            if (r.covers(nestIssue)) matchedDims.add(r.dimension);
        }
        expect(matchedDims.has('maintainability')).toBe(true);
        expect(matchedDims.has('performanceEfficiency')).toBe(false);
    });

    it('eliminates logistic saturation dead zone past linearThreshold and risk ratio jumps', () => {
        const opts = {
            linearThreshold: 15,
            inflectionPoint: 25,
            steepness: 0.25,
            capacityLimit: 50,
        };
        const atLin = applyLogisticSaturation(15, opts);
        const justAbove = applyLogisticSaturation(16, opts);
        const higher = applyLogisticSaturation(18, opts);
        expect(atLin).toBe(15);
        expect(justAbove).toBeGreaterThan(atLin);
        expect(higher).toBeGreaterThan(justAbove);

        const lowVar = computeQualityRiskRatios({
            historyScores: [90, 90, 90, 90, 90],
            baselineScore: 85,
        });
        const tinyVar = computeQualityRiskRatios({
            historyScores: [90.0005, 89.9995, 90, 90.0005, 89.9995],
            baselineScore: 85,
        });
        expect(Math.abs(lowVar.qsr - tinyVar.qsr)).toBeLessThan(1.0);
    });

    it('propagates calibrated Beta uncertainty into strictly tighter 10D credible intervals', () => {
        const indices = Object.fromEntries(ALL_QUALITY_DIMENSIONS.map((d) => [d, 80])) as Record<
            QualityDimension,
            number
        >;
        const weights = Object.fromEntries(ALL_QUALITY_DIMENSIONS.map((d) => [d, 0.1])) as Record<
            QualityDimension,
            number
        >;
        const issues = [
            makeIssue('src/a.ts', 'complexity', 'CPX-NEST-001', 'warning'),
            makeIssue('src/a.ts', 'security', 'SEC-VUL-001', 'error'),
        ];
        const uncalibrated = propagateQualityUncertainty({
            issues,
            indices,
            weights,
            compositeScore: 80,
            scaleFactor: 1,
        });
        const calibrated = propagateQualityUncertainty({
            issues,
            indices,
            weights,
            compositeScore: 80,
            scaleFactor: 1,
            calibrationStats: [
                {
                    rule: 'CPX-NEST-001',
                    truePositives: 100,
                    falsePositives: 0,
                    totalObservations: 100,
                },
                {
                    rule: 'SEC-VUL-001',
                    truePositives: 100,
                    falsePositives: 0,
                    totalObservations: 100,
                },
            ],
        });
        expect(uncalibrated.composite.stdError).toBeGreaterThan(calibrated.composite.stdError);
        expect(calibrated.composite.lower95).toBeGreaterThanOrEqual(uncalibrated.composite.lower95);
    });

    it('renders SQALE TDR scaled by 100% and prints N/A for unobserved Feedback Plane Q_f', () => {
        const stdoutChunks: string[] = [];
        const spy = vi.spyOn(process.stdout, 'write').mockImplementation((chunk) => {
            stdoutChunks.push(String(chunk));
            return true;
        });
        const scorer = new QualityScorer();
        const breakdown = scorer.evaluateFile('src/a.ts', [], makeMetric('src/a.ts', 100));
        breakdown.technicalDebt = {
            totalRemediationMinutes: 300,
            technicalDebtRatio: 0.0434,
            sqaleGrade: 'A',
        };
        const vec = synthesizeStaticQualityVector(breakdown.indices);
        const triPlane = computeUnifiedQualityScore(vec);
        printQualityScoreAssessment(breakdown, triPlane);
        spy.mockRestore();
        const printed = stdoutChunks.join('');
        expect(printed).toContain('4.3%');
        expect(printed).toContain('Feedback Plane Q_f (0% wt) : N/A (No Historical Feedback)');

        const md = getReporter('markdown')!.format({
            tool: 'auto-refactor',
            version: '0.0.0',
            generatedAt: new Date(0).toISOString(),
            root: '.',
            config: { root: '.' } as ScanConfig,
            summary: {
                filesScanned: 1,
                issuesTotal: 0,
                bySeverity: { error: 0, warning: 0, info: 0 },
                byAnalyzer: {},
                durationMs: 1,
            },
            issues: [],
            qualityScore: breakdown,
        } as unknown as ScanReport);
        expect(md).toContain('`4.3%`');

        const dashLines: string[] = [];
        printTerminalDashboard(
            {
                snapshotId: 'snap-1',
                rulesDigest: '12345678',
                versions: { engineVersion: '1', ruleVersion: '1' },
                scope: { filesScanned: 1, durationMs: 10 },
                metrics: {
                    totalIssues: 0,
                    compositeScore: 99,
                    grade: 'A+',
                    effectiveCodeDensity: 0.8,
                    byDebtTier: { critical: 0, high: 0, medium: 0, low: 0 },
                    sqale: { tdr: 0.0434, grade: 'A', remediationMinutes: 300 },
                },
                eightPillars: { pillars: {} },
                tenDimensions: breakdown.indices,
                trajectory: {},
                topHotspots: [],
            } as unknown as Parameters<typeof printTerminalDashboard>[0],
            { isCheckMode: false, writers: { stdout: (l) => dashLines.push(l), stderr: () => {} } },
        );
        expect(dashLines.join('\n')).toContain('4.3%');
    });

    it('verifies mirrored skill parity invariant reminder', () => {
        const skillPath = path.resolve(
            __dirname,
            '../../../../.agents/skills/telemetry-statistical-modeling/SKILL.md',
        );
        if (fs.existsSync(skillPath)) {
            expect(fs.readFileSync(skillPath, 'utf8')).toContain('macro-jensen-free');
        }
    });
});
