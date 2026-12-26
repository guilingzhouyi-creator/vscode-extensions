/**
 * Module: Code density and elastic budget regression tests
 * File Path: tests/unit/intelligence/code-density.test.ts
 * Architecture Role: Verify line classification and role-aware scaling.
 * Dependencies & Triggers: Vitest, density analysis, file roles, and elastic budgets.
 * Responsibilities: Cover multilingual comments, documented modules, and role thresholds.
 * Exit Semantics & Design Rationale: Fixed source snippets and path fixtures need no filesystem.
 */
import { expect, it } from 'vitest';
import { analyzeCodeDensity } from '../../../src/core/intelligence/code-density-analyzer';
import {
    evaluateRoleElasticBudget,
    getRoleBudget,
} from '../../../src/core/intelligence/elastic-budget-matrix';
import { inferFineGrainedFileRole } from '../../../src/core/intelligence/file-role-inference';

it('counts TypeScript line classes and discounts comments, blanks, and declarations', () => {
    const lines = [
        '/**',
        ' * JSDoc header comment line 1',
        ' * JSDoc header comment line 2',
        ' */',
        '',
        '// Single line comment',
        'export interface UserOptions {',
        '    timeout?: number;',
        '    retries?: number;',
        '}',
        '',
        'export const APP_CONFIG = {',
        "    'endpoint': 'https://api.internal',",
        '    retryCount: 3,',
        '};',
        '',
        'export function computeScore(values: number[]): number {',
        '    if (!values || values.length === 0) {',
        '        return 0;',
        '    }',
        '    const sum = values.reduce((acc, curr) => acc + curr, 0);',
        '    return sum / values.length;',
        '}',
        '',
        ');',
    ];
    const metrics = analyzeCodeDensity(lines.join('\n'), 'src/scoring.ts');
    expect(metrics.physicalLines).toBe(lines.length);
    expect(metrics.classificationCounts.COMMENT_LINE).toBeGreaterThanOrEqual(5);
    expect(metrics.classificationCounts.BLANK_LINE).toBeGreaterThanOrEqual(4);
    expect(metrics.classificationCounts.FRAMEWORK_SCAFFOLD).toBeGreaterThanOrEqual(1);
    expect(metrics.classificationCounts.DATA_DECLARATION).toBeGreaterThanOrEqual(1);
    expect(metrics.classificationCounts.FORMATTED_WRAP).toBeGreaterThanOrEqual(1);
    expect(metrics.classificationCounts.EFFECTIVE_CODE).toBeGreaterThanOrEqual(5);
    expect(metrics.effectiveCodeLines).toBeLessThan(metrics.physicalLines * 0.7);
    expect(metrics.effectiveDensity).toBeGreaterThan(0);
    expect(metrics.effectiveDensity).toBeLessThan(1);
});

it.each([
    {
        file: 'calc.py',
        lines: [
            '"""',
            'Module documentation header',
            'Explaining package semantics in detail',
            '"""',
            'def calculate_total(a, b):',
            '    return a + b',
        ],
        counts: { COMMENT_LINE: 4, EFFECTIVE_CODE: 2 },
    },
    {
        file: 'task.ps1',
        lines: [
            '<#',
            '.SYNOPSIS',
            '    Commandlet help and documentation.',
            '#>',
            'function Invoke-Task {',
            '    Write-Output "Task"',
            '}',
        ],
        counts: { COMMENT_LINE: 4, EFFECTIVE_CODE: 2, FORMATTED_WRAP: 1 },
    },
])('counts block documentation in $file', ({ file, lines, counts }) => {
    expect(analyzeCodeDensity(lines.join('\n'), file).classificationCounts).toMatchObject(counts);
});

it('allows a low-density documented business module', () => {
    const lines = [
        ...Array.from(
            { length: 300 },
            (_, index) => `// Detailed technical specification line ${index}`,
        ),
        ...Array<string>(200).fill(''),
        ...Array.from({ length: 100 }, (_, index) => `export interface ScaffoldingType${index} {}`),
        ...Array.from(
            { length: 200 },
            (_, index) => `const val${index} = Math.sqrt(${index}) + 1;`,
        ),
    ];
    const metrics = analyzeCodeDensity(lines.join('\n'), 'src/core/math-spec.ts');
    expect(metrics.physicalLines).toBe(lines.length);
    expect(metrics.commentRatio).toBeGreaterThanOrEqual(0.35);
    expect(metrics.blankRatio).toBeGreaterThanOrEqual(0.2);
    expect(metrics.isLowDensityDocumented).toBe(true);
    expect(metrics.effectiveCodeLines).toBeLessThanOrEqual(250);
    expect(evaluateRoleElasticBudget('business_module', metrics).shouldFlagLargeFile).toBe(false);
});

it.each([
    { file: 'src/api.ts', role: 'core_trunk' },
    { file: 'src/core/cache.ts', role: 'business_module' },
    { file: 'src/utils/formatting.ts', role: 'shared_library' },
    { file: 'src/core/ast/oxc-predicates.ts', role: 'algorithm_computation' },
    { file: 'src/core/rules/entries/security.ts', role: 'rules_registry' },
    { file: 'src/config/thresholds.ts', role: 'config_constant' },
    { file: 'tests/unit/cache.test.ts', role: 'test_suite' },
    { file: 'dist/bundle.min.js', role: 'auto_generated' },
    {
        file: 'src/generated/proto.ts',
        role: 'auto_generated',
        header: '/* Code generated by protoc. DO NOT EDIT. */',
    },
])('infers $role for $file', ({ file, role, header }) => {
    expect(inferFineGrainedFileRole(file, header).role).toBe(role);
});

it('applies different role budgets to rule registries and algorithms', () => {
    expect(getRoleBudget('rules_registry')).toMatchObject({
        physicalLinesWarn: 1200,
        physicalLinesFail: 3000,
        complexityBudget: 6,
    });
    expect(getRoleBudget('algorithm_computation')).toMatchObject({
        physicalLinesWarn: 800,
        physicalLinesFail: 1500,
        complexityBudget: 20,
    });
    expect(getRoleBudget('auto_generated').physicalLinesWarn).toBe(Number.MAX_SAFE_INTEGER);
});
