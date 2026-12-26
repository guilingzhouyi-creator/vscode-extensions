/**
 * Module: Unit Test — Naming Standardization & Clarification Directives
 * File Path: tests/unit/quality/validate-naming-standardization-clarification.test.ts
 * Architecture Role: Integration suite validating identifier length, abbreviations,
 *   parameter counts, function slicing, and Agent clarification directives.
 * Dependencies & Triggers: Consumes vitest, fs, os, path, api scan, and core reporters;
 *   executed via `vitest run` or `test-parallel` filter
 *   `validate-naming-standardization-clarification`.
 * Responsibilities:
 *   1. Assert NAM-LEN-001 flags short (<=2) and excessively long (>=30) variables.
 *   2. Assert NAM-LEN-002 flags short (<3) function names.
 *   3. Assert NAM-ABR-001 flags unapproved abbreviations and suggests expansions.
 *   4. Assert SIM-ARGS-001 flags functions with >4 parameters and recommends ParameterObject.
 *   5. Assert SIM-LONG-001 calculates function slice boundaries.
 *   6. Assert toStructuredAgentDirectives produces clarification directives and CAPP DSL.
 * Exit Semantics & Design Rationale: Scans an isolated tempdir cleaned in finally block.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { formatCompactAgentPrompt } from '../../../src/core/guidance/agentConstraintGenerator';
import { toStructuredAgentDirectives } from '../../../src/core/reporters/agent-review-reporter';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api.js') as typeof import('../../../src/api');

function buildStandardizationFixture(): string {
    const adjustmentSteps: string[] = [];
    const wordNumbers = [
        'One',
        'Two',
        'Three',
        'Four',
        'Five',
        'Six',
        'Seven',
        'Eight',
        'Nine',
        'Ten',
        'Eleven',
        'Twelve',
        'Thirteen',
        'Fourteen',
        'Fifteen',
        'Sixteen',
        'Seventeen',
        'Eighteen',
        'Nineteen',
        'Twenty',
        'TwentyOne',
        'TwentyTwo',
        'TwentyThree',
        'TwentyFour',
        'TwentyFive',
        'TwentySix',
        'TwentySeven',
        'TwentyEight',
        'TwentyNine',
        'Thirty',
        'ThirtyOne',
        'ThirtyTwo',
        'ThirtyThree',
        'ThirtyFour',
        'ThirtyFive',
    ];
    for (let i = 0; i < wordNumbers.length; i++) {
        const prev = i === 0 ? 'calibratedVariance' : `step${wordNumbers[i - 1]}Adjustment`;
        const mult = (1.01 + i * 0.01).toFixed(2);
        adjustmentSteps.push(`    const step${wordNumbers[i]}Adjustment = ${prev} * ${mult};`);
    }

    return [
        'export interface UserProfile {',
        '    id: string;',
        '    name: string;',
        '}',
        '',
        'export function fn(x: number): number {',
        '    return x * 2;',
        '}',
        '',
        'export function processData(usrProfile: UserProfile): void {',
        '    const ab = 10;',
        '    const usr = usrProfile;',
        '    const thisIsAnExtremelyLongVariableNameThatExceedsThirtyCharactersLimit = 42;',
        '    const userConfig: UserProfile = usrProfile;',
        '}',
        '',
        'export function renderComplexWidget(',
        '    firstArg: string,',
        '    secondArg: number,',
        '    thirdArg: boolean,',
        '    fourthArg: string[],',
        '    fifthArg: Record<string, unknown>,',
        '): string {',
        '    return `${firstArg}-${secondArg}`;',
        '}',
        '',
        'export function computeAggregateMetrics(inputValues: number[]): number {',
        '    let totalSum = 0;',
        '    let squareSum = 0;',
        '    let minVal = Infinity;',
        '    let maxVal = -Infinity;',
        '    for (let i = 0; i < inputValues.length; i++) {',
        '        const v = inputValues[i];',
        '        totalSum += v;',
        '        squareSum += v * v;',
        '        if (v < minVal) minVal = v;',
        '        if (v > maxVal) maxVal = v;',
        '    }',
        '    const mean = totalSum / (inputValues.length || 1);',
        '    const variance = squareSum / (inputValues.length || 1) - mean * mean;',
        '    const stdDev = Math.sqrt(Math.max(0, variance));',
        '    const normalizedMin = (minVal - mean) / (stdDev || 1);',
        '    const normalizedMax = (maxVal - mean) / (stdDev || 1);',
        '    const range = normalizedMax - normalizedMin;',
        '    const coefficient = range > 0 ? totalSum / range : 0;',
        '    const adjustedMean = mean * 1.05 + coefficient * 0.1;',
        '    const calibratedVariance = variance * 0.95;',
        ...adjustmentSteps,
        '    const finalScore = adjustedMean + Math.sqrt(stepThirtyFiveAdjustment);',
        '    const boundedScore = Math.min(100, Math.max(0, finalScore));',
        '    const weightedResult = boundedScore * 0.8 + stdDev * 0.2;',
        '    const formattedResult = Number(weightedResult.toFixed(2));',
        '    return formattedResult;',
        '}',
    ].join('\n');
}

describe('Naming Standardization & Clarification Directives Suite', () => {
    it('detects naming, simplification, and directive payloads across scanned component', async () => {
        const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-std-clarify-vitest-'));

        try {
            const testFile = path.join(tmpDir, 'test-component.ts');
            const configFile = path.join(tmpDir, 'auto-refactor.config.json');
            fs.writeFileSync(testFile, buildStandardizationFixture(), 'utf8');
            fs.writeFileSync(
                configFile,
                JSON.stringify({
                    analyzers: {
                        naming: { enabled: true },
                        simplify: { enabled: true, options: { maxFunctionLines: 20 } },
                    },
                }),
                'utf8',
            );

            const report = await scan({
                root: tmpDir,
                configFile,
                include: ['**/*.ts'],
                analyzers: ['naming', 'simplify'],
                cache: false,
                daemon: 'off',
                logLevel: 'silent',
                workers: 1,
            });

            const fnLengthIssue = report.issues.find(
                (issue) => issue.rule === 'NAM-LEN-002' && issue.detail?.name === 'fn',
            );
            expect(fnLengthIssue).toBeDefined();

            const shortVarIssue = report.issues.find(
                (issue) => issue.rule === 'NAM-LEN-001' && issue.detail?.name === 'ab',
            );
            expect(shortVarIssue).toBeDefined();

            const longVarIssue = report.issues.find(
                (issue) =>
                    issue.rule === 'NAM-LEN-001' &&
                    typeof issue.detail?.name === 'string' &&
                    issue.detail.name.length >= 30,
            );
            expect(longVarIssue).toBeDefined();

            const abrIssue = report.issues.find(
                (issue) => issue.rule === 'NAM-ABR-001' && issue.detail?.unapproved === 'usr',
            );
            expect(abrIssue).toBeDefined();
            expect(abrIssue?.detail?.expanded).toBe('user');

            const argsIssue = report.issues.find((issue) => issue.rule === 'SIM-ARGS-001');
            expect(argsIssue).toBeDefined();
            expect(argsIssue?.actionable?.action).toBe('introduce_parameter_object');

            const longFnIssue = report.issues.find((issue) => issue.rule === 'SIM-LONG-001');
            expect(longFnIssue).toBeDefined();
            const sliceRange = longFnIssue?.detail?.sliceRange as
                { startLine: number; endLine: number } | undefined;
            expect(sliceRange).toBeDefined();
            expect(sliceRange?.startLine).toBeGreaterThan(0);

            const structuredDirectives = toStructuredAgentDirectives(report);
            expect(structuredDirectives.envelope.directives.length).toBeGreaterThan(0);

            const hasClarificationOrStandardization = structuredDirectives.envelope.directives.some(
                (directive) =>
                    directive.clarificationRequest ||
                    directive.standardizationProposal ||
                    directive.remediationRecipe.safeToAutomate !== undefined,
            );
            expect(hasClarificationOrStandardization).toBe(true);

            const cappPrompt = formatCompactAgentPrompt(testFile, report.issues);
            expect(cappPrompt.compactPromptText.length).toBeGreaterThan(0);
        } finally {
            fs.rmSync(tmpDir, { recursive: true, force: true });
        }
    });
});
