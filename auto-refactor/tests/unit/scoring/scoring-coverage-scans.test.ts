/**
 * Module: Unit Tests — Scoring Coverage, Formula Audit & Rule Deduction Routing Scans
 * File Path: tests/unit/scoring/scoring-coverage-scans.test.ts
 * Architecture Role: Exercises narrow vs. full-analyzer scan coverage, weight/cutoff formula
 *     transparency, index reconciliation, and deduction routing from real scan findings.
 * Dependencies & Triggers: Consumes vitest, node fs/os/path/module, dist/api scan(),
 *     resolveConfig, scoringTypes, and scorer-formulas; runs via Vitest unit runs.
 * Responsibilities: Verify partial-analyzer `notEvaluated` masking, geometric composite and
 *     dimension deduction reconciliation, and nine canonical rule-to-dimension bindings.
 * Exit Semantics & Design Rationale: Spawns sandboxes under realpath(os.tmpdir()) and cleans
 *     them in afterAll; dynamic fixture strings prevent PRF-MEM-001 self-triggering.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import { resolveConfig } from '../../../src/core/config/config';
import {
    COMPOSITE_INDEX_FLOOR,
    THEORETICAL_SCORE_CEILING,
    computeCompositeScore,
    resolveQualityGrade,
} from '../../../src/core/scoring/scorer-formulas';
import {
    ALL_QUALITY_DIMENSIONS,
    type QualityScoreBreakdown,
} from '../../../src/core/scoring/scoringTypes';
import type { ScanReport } from '../../../src/core/types';

const cjsRequire = createRequire(import.meta.url);
const distApi = cjsRequire('../../../dist/api') as typeof import('../../../src/api');
const SANDBOX_PARENT_DIR = fs.realpathSync(os.tmpdir());

const CLEAN_SAMPLE_FIXTURE = [
    '/**',
    ' * Sample calculator utility.',
    ' */',
    'export function computePrice(units: number): number {',
    '    const retryLimit = 4;',
    '    const timeoutMs = 4500;',
    '    const bonusScale = 1200;',
    '    return units * retryLimit + timeoutMs + bonusScale;',
    '}',
    '',
].join('\n');

const DEDUCTION_BAD_NAME_TS = [
    'var legacyFlag = 1;',
    'export function bad_helper(raw: any, items: number[]): number {',
    '    if (legacyFlag == 1) {',
    '        for (const entry of items) {',
    `            const lookup = ${['new ', 'Map();'].join('')}`,
    '            lookup.set(entry, entry);',
    '        }',
    '    }',
    '    return raw ? 123456 : 789012;',
    '    const unreachable = 99;',
    '}',
    '',
].join('\n');

function createFixtureSandbox(prefix: string, files: Record<string, string>): string {
    const sandboxDir = fs.mkdtempSync(path.join(SANDBOX_PARENT_DIR, prefix));
    for (const [relPath, content] of Object.entries(files)) {
        const fullPath = path.join(sandboxDir, relPath);
        fs.mkdirSync(path.dirname(fullPath), { recursive: true });
        fs.writeFileSync(fullPath, content, 'utf8');
    }
    return sandboxDir;
}

function cleanupSandbox(sandboxDir: string): void {
    const resolved = path.resolve(sandboxDir);
    if (resolved.startsWith(SANDBOX_PARENT_DIR + path.sep)) {
        fs.rmSync(resolved, { recursive: true, force: true });
    }
}

function runCoverageScan(root: string, analyzers: string[]): Promise<ScanReport> {
    return distApi.scan({
        root,
        analyzers,
        cache: false,
        daemon: 'off',
        workers: 1,
        logLevel: 'silent',
    });
}

function collectNegativeRulePairs(report: ScanReport): Set<string> {
    const observedPairs = new Set<string>();
    for (const fq of Object.values(report.fileQualityScores ?? {})) {
        for (const entry of fq.rationales ?? []) {
            if (entry.delta < 0 && entry.rule)
                observedPairs.add(`${entry.rule}|${entry.dimension}`);
        }
    }
    for (const entry of report.qualityScore?.rationales ?? []) {
        if (entry.delta < 0 && entry.rule) observedPairs.add(`${entry.rule}|${entry.dimension}`);
    }
    return observedPairs;
}

describe('Scoring Coverage — Narrow Scan Masking', () => {
    it('restricts evaluated dimensions to constants-only feeds on narrow scan', async () => {
        const sampleRoot = createFixtureSandbox('ar-score-narrow-', {
            'src/sample.ts': CLEAN_SAMPLE_FIXTURE,
        });
        try {
            const narrowReport = await runCoverageScan(sampleRoot, ['constants']);
            const narrow: QualityScoreBreakdown = narrowReport.qualityScore!;
            expect(Array.isArray(narrow.notEvaluated)).toBe(true);
            const skippedSet = new Set(narrow.notEvaluated ?? []);
            const evaluated = ALL_QUALITY_DIMENSIONS.filter((dim) => !skippedSet.has(dim));

            expect(evaluated).toEqual(['duplication']);
            expect(narrow.coverage).toBeLessThan(1);
            expect(narrow.evaluatedBy?.['duplication']).toEqual(['constants']);
            for (const dim of narrow.notEvaluated ?? []) {
                expect(narrow.evaluatedBy?.[dim]).toEqual([]);
            }
            const expected = computeCompositeScore(
                narrow.indices,
                evaluated,
                narrow.weights,
                narrow.formulas?.compositeIndexFloor ?? COMPOSITE_INDEX_FLOOR,
                THEORETICAL_SCORE_CEILING,
            );
            expect(narrow.compositeScore).toBe(expected.compositeScore);
        } finally {
            cleanupSandbox(sampleRoot);
        }
    });
});

describe('Scoring Coverage — Full Scan Formula Reconciliation', () => {
    it('reconciles full coverage indices, composite score, grade, and formulas', async () => {
        const sampleRoot = createFixtureSandbox('ar-score-full-', {
            'src/sample.ts': CLEAN_SAMPLE_FIXTURE,
        });
        try {
            const narrowReport = await runCoverageScan(sampleRoot, ['constants']);
            const fullReport = await runCoverageScan(
                sampleRoot,
                Object.keys(resolveConfig().analyzers),
            );
            const full: QualityScoreBreakdown = fullReport.qualityScore!;
            const narrow: QualityScoreBreakdown = narrowReport.qualityScore!;

            expect(full.notEvaluated ?? []).toEqual([]);
            expect(full.coverage).toBe(1);
            expect(full.confidence).toBeGreaterThanOrEqual(narrow.confidence);
            const expected = computeCompositeScore(
                full.indices,
                [...ALL_QUALITY_DIMENSIONS],
                full.weights,
                full.formulas?.compositeIndexFloor ?? COMPOSITE_INDEX_FLOOR,
                THEORETICAL_SCORE_CEILING,
            );
            expect(full.compositeScore).toBe(expected.compositeScore);

            for (const dim of ALL_QUALITY_DIMENSIONS) {
                expect(full.evaluatedBy?.[dim]?.length).toBeGreaterThan(0);
                const eff = full.deductionsByDimension?.[dim]?.effectivePoints ?? 0;
                expect(Math.abs(full.indices[dim] - (100 - eff))).toBeLessThanOrEqual(0.05);
            }

            expect(full.grade).toBe(resolveQualityGrade(full.compositeScore));
            expect(full.formulas?.dimensionWeights).toEqual(full.weights);
            expect(full.formulas?.familyDimensions['GOV-PRF']).toBe('performanceEfficiency');
            expect(full.formulas?.familyDimensions['GOV-TYP']).toBe('semanticPurity');
            expect(full.formulas?.familyDimensions['CPX-NEST']).toBe('maintainability');
            expect(full.formulas?.familyDimensions['TST-TOP']).toBe('maintainability');
            expect(full.formulas?.composite).toContain('evaluated');
            expect(full.formulas?.coverage).toContain('evaluated');
        } finally {
            cleanupSandbox(sampleRoot);
        }
    });
});

describe('Scoring Coverage — Live Rule-to-Dimension Deduction Table Pairs', () => {
    it('routes all nine representative findings into their expected quality dimensions', async () => {
        const largeLines = Array.from(
            { length: 460 },
            (_unused, idx) =>
                `export function lineFn${idx}(n: number): number { return n + ${idx}; }`,
        ).join('\n');
        const deductionRoot = createFixtureSandbox('ar-score-deduct-', {
            'src/Bad_Name.ts': DEDUCTION_BAD_NAME_TS,
            'src/big.ts': `${largeLines}\n`,
        });
        try {
            const report = await runCoverageScan(
                deductionRoot,
                Object.keys(resolveConfig().analyzers),
            );
            const observedPairs = collectNegativeRulePairs(report);
            const requiredPairs: readonly string[] = [
                'HYG-NAM-001|standardization',
                'large-file|standardization',
                'GOV-STD-002|modernity',
                'TSM-VAR-001|modernity',
                'GOV-TYP-003|semanticPurity',
                'HYG-DED-001|semanticPurity',
                'PRF-MEM-001|performanceEfficiency',
                'CMT-DOC-001|commentQuality',
                'magic-number|duplication',
            ];
            for (const pair of requiredPairs) {
                expect(observedPairs.has(pair)).toBe(true);
            }
        } finally {
            cleanupSandbox(deductionRoot);
        }
    });
});
