/**
 * Module: Unit Tests — QualityScorer Pure-JS Statistical Moments Parity
 * File Path: tests/unit/scoring/quality-scorer-moments.test.ts
 * Architecture Role: Verifies QualityScorer.scoreProject computes dispersionMetrics and
 *   polyglotGeneralization via in-memory pure-JS computeStatisticalMoments without invoking
 *   nativeCore.computeStatisticalMoments, while maintaining exact numeric parity.
 * Dependencies & Triggers: Imports QualityScorer, computePopoviciuDispersionPenalty, and
 *   nativeCore; executed under vitest (`npm run test:unit` or `npm test`).
 * Responsibilities:
 *   1. Assert QualityScorer.scoreProject does not cross the N-API boundary for statistical moments.
 *   2. Assert multi-language dispersionMetrics and polyglotGeneralization match native moments.
 *   3. Assert empty and single-file projects handle zero dispersion deterministically.
 * Exit Semantics & Design Rationale: Deterministic in-memory unit tests; isolates scorer
 *   regression prevention from native-bridge-dual-track contract tests.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import { computePopoviciuDispersionPenalty } from '../../../src/core/math';
import { nativeCore } from '../../../src/core/native';
import { QualityScorer, type QualityScoreBreakdown } from '../../../src/core/scoring';
import type { FileMetric, Issue } from '../../../src/core/types';

function makeMetric(file: string, lines: number, nonBlankLines: number): FileMetric {
    return {
        file,
        lines,
        nonBlankLines,
        functions: 3,
        maxNestingDepth: 2,
        topLevelDeclarations: 2,
        exportedSymbols: 1,
    };
}

function makeWarning(file: string, analyzer: string, rule: string, line: number): Issue {
    return {
        id: `${analyzer}:${rule}:${file}:${line}`,
        analyzer,
        rule,
        severity: 'warning',
        message: `Test diagnostic ${rule}`,
        location: {
            file,
            start: { line, column: 1 },
            end: { line, column: 1 },
        },
        detail: {},
    };
}

describe('QualityScorer statistical moments in-memory parity', () => {
    afterEach(() => {
        vi.restoreAllMocks();
    });

    it('computes multi-file and polyglot dispersion in JS with exact native parity', () => {
        const scorer = new QualityScorer();
        const metrics: FileMetric[] = [
            makeMetric('src/a.ts', 120, 100),
            makeMetric('src/b.ts', 180, 140),
            makeMetric('lib/c.py', 90, 75),
            makeMetric('crates/d.rs', 200, 160),
            makeMetric('scripts/e.gd', 60, 50),
        ];
        const issues: Issue[] = [
            makeWarning('src/a.ts', 'complexity', 'CPX-001', 10),
            makeWarning('src/b.ts', 'security', 'SEC-VUL-001', 20),
            makeWarning('src/b.ts', 'hygiene', 'HYG-CLN-001', 40),
            makeWarning('lib/c.py', 'python-modern', 'PYM-001', 12),
            makeWarning('crates/d.rs', 'rust-modern', 'RSM-001', 18),
        ];

        const perFileResults: Record<string, QualityScoreBreakdown> = {};
        for (const metric of metrics) {
            const fileIssues = issues.filter((issue) => issue.location.file === metric.file);
            perFileResults[metric.file] = scorer.evaluateFile(metric.file, fileIssues, metric);
        }
        const expectedFileScores = Object.values(perFileResults).map((s) => s.compositeScore);
        const expectedFileMoments = nativeCore.computeStatisticalMoments(expectedFileScores);
        const expectedPenalty = computePopoviciuDispersionPenalty(
            expectedFileMoments.standardDeviation,
        );

        const langCompositeMeans = [
            Math.round(
                ((perFileResults['src/a.ts'].compositeScore +
                    perFileResults['src/b.ts'].compositeScore) /
                    2) *
                    100,
            ) / 100,
            Math.round(perFileResults['lib/c.py'].compositeScore * 100) / 100,
            Math.round(perFileResults['crates/d.rs'].compositeScore * 100) / 100,
            Math.round(perFileResults['scripts/e.gd'].compositeScore * 100) / 100,
        ];
        const expectedLangMoments = nativeCore.computeStatisticalMoments(langCompositeMeans);
        const expectedLangSd = Math.round(expectedLangMoments.standardDeviation * 100) / 100;

        const nativeSpy = vi.spyOn(nativeCore, 'computeStatisticalMoments');
        const report = scorer.evaluateProject(perFileResults, metrics, undefined, issues);

        expect(nativeSpy).not.toHaveBeenCalled();
        expect(report.dispersionMetrics).toEqual({
            mean: Math.round(expectedFileMoments.mean * 100) / 100,
            variance: Math.round(expectedFileMoments.variance * 100) / 100,
            standardDeviation: Math.round(expectedFileMoments.standardDeviation * 100) / 100,
            penaltyFactor: Math.round(expectedPenalty * 100) / 100,
        });
        expect(report.polyglotGeneralization).toBeDefined();
        expect(report.polyglotGeneralization?.languageCount).toBe(4);
        expect(report.polyglotGeneralization?.meanScore).toBe(
            Math.round(expectedLangMoments.mean * 100) / 100,
        );
        expect(report.polyglotGeneralization?.standardDeviation).toBe(expectedLangSd);
        expect(report.polyglotGeneralization?.dispersionPenalty).toBe(
            Math.round(Math.max(0, 1.0 - expectedLangSd / 100) * 100) / 100,
        );
    });

    it('handles empty and single-file project metrics cleanly without invoking native moments', () => {
        const scorer = new QualityScorer();
        const nativeSpy = vi.spyOn(nativeCore, 'computeStatisticalMoments');

        const emptyReport = scorer.evaluateProject({}, []);
        expect(emptyReport.dispersionMetrics).toBeUndefined();
        expect(emptyReport.polyglotGeneralization).toBeUndefined();

        const soloMetric = makeMetric('src/only.ts', 80, 60);
        const soloScore = scorer.evaluateFile(soloMetric.file, [], soloMetric);
        const soloReport = scorer.evaluateProject({ [soloMetric.file]: soloScore }, [soloMetric]);

        expect(nativeSpy).not.toHaveBeenCalled();
        expect(soloReport.dispersionMetrics).toEqual({
            mean: Math.round(soloScore.compositeScore * 100) / 100,
            variance: 0,
            standardDeviation: 0,
            penaltyFactor: 1,
        });
        expect(soloReport.polyglotGeneralization?.languageCount).toBe(1);
    });
});
