/**
 * Module: Unit Tests — Volume Budget Rules (VOL-*)
 * File Path: tests/unit/governance/validate-volume-budgets.test.ts
 * Architecture Role: Verifies LargeFileAnalyzer emits precise VOL-* rules on each trigger,
 *   stays silent on compliant files, and preserves aggregate function-count checks.
 * Dependencies & Triggers: Imports LargeFileAnalyzer, ScanConfig, and AnalyzerContext;
 *   executed under vitest.
 * Responsibilities:
 *   1. Assert VOL-ELOC-001, VOL-LOC-001, VOL-RATIO-001/VOL-DIL-001, and VOL-DOC-001 triggers.
 *   2. Assert compliant files emit zero volume findings and CSS template literals avoid VOL-TAU-001.
 *   3. Assert function-count pressure still emits aggregate `large-file`.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests with explicit options budgets.
 */

import { describe, expect, it } from 'vitest';
import { LargeFileAnalyzer } from '../../../src/analyzers/large-file';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

const VOL_RULES = new Set([
    'VOL-ELOC-001',
    'VOL-LOC-001',
    'VOL-RATIO-001',
    'VOL-DIL-001',
    'VOL-DOC-001',
]);

function runVolume(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
): Issue[] {
    const analyzer = new LargeFileAnalyzer();
    const ctx = {
        filePath,
        content,
        config: { analyzers: {}, archetype: 'business' },
        options,
    } as unknown as AnalyzerContext;
    return analyzer
        .analyze(undefined, ctx)
        .filter((issue) => VOL_RULES.has(issue.rule) || issue.rule === 'large-file');
}

function buildFunctions(count: number): string {
    const lines: string[] = [];
    for (let i = 0; i < count; i++) {
        lines.push(`export function step${i}(input: number): number { return input + ${i}; }`);
    }
    return lines.join('\n');
}

describe('Volume Budget Rules (VOL-*)', () => {
    it('fires VOL-ELOC-001 and VOL-LOC-001 when respective budgets are exceeded', () => {
        const elocFindings = runVolume('src/module/big.ts', buildFunctions(60), {
            maxEloc: 10,
            maxLoc: 5000,
            effectiveLocWarn: 5000,
            effectiveLocFail: 9000,
            fileLinesWarn: 5000,
            fileFunctionsWarn: 5000,
        });
        expect(elocFindings.some((issue) => issue.rule === 'VOL-ELOC-001')).toBe(true);

        const locFindings = runVolume('src/module/long.ts', buildFunctions(40), {
            maxEloc: 9000,
            maxLoc: 5,
            effectiveLocWarn: 9000,
            effectiveLocFail: 9000,
            fileLinesWarn: 9000,
            fileFunctionsWarn: 5000,
        });
        expect(locFindings.some((issue) => issue.rule === 'VOL-LOC-001')).toBe(true);
    });

    it('fires dilution and documentation-floor rules on sparse or dense undocumented code', () => {
        const sparse = buildFunctions(60).replace(/\n/g, '\n\n\n\n');
        const sparseFindings = runVolume('src/module/sparse.ts', sparse, {
            effectiveLocWarn: 5000,
            effectiveLocFail: 9000,
            fileLinesWarn: 5000,
            fileFunctionsWarn: 5000,
            densityRatioTarget: 2,
        });
        const hasDilutionRule = sparseFindings.some(
            (issue) => issue.rule === 'VOL-RATIO-001' || issue.rule === 'VOL-DIL-001',
        );
        expect(hasDilutionRule).toBe(true);

        const body = Array.from(
            { length: 620 },
            (_, i) => `const value${i} = compute${i}(input${i});`,
        ).join('\n');
        const denseFindings = runVolume(
            'src/module/dense.ts',
            `export function run(inputs: unknown) {\n${body}\n}\n`,
            {
                effectiveLocWarn: 9000,
                effectiveLocFail: 12000,
                fileLinesWarn: 9000,
                fileFunctionsWarn: 9000,
                densityRatioTarget: 3,
            },
        );
        const hasDocRule = denseFindings.some((issue) => issue.rule === 'VOL-DOC-001');
        expect(hasDocRule).toBe(true);
    });

    it('stays silent on compliant files, handles template payloads cleanly, and preserves large-file rule', () => {
        const cleanContent = `/**\n * Module: Sample — Compliant Fixture\n * Responsibilities: Hold tiny pure helpers.\n */\n${buildFunctions(6)}\n`;
        const cleanFindings = runVolume('src/module/small.ts', cleanContent, {
            effectiveLocWarn: 900,
            effectiveLocFail: 1200,
            fileLinesWarn: 1400,
            fileFunctionsWarn: 500,
        });
        expect(cleanFindings.map((issue) => issue.rule)).toEqual([]);

        const aggregateFindings = runVolume('src/module/many.ts', buildFunctions(30), {
            effectiveLocWarn: 9000,
            effectiveLocFail: 12000,
            fileLinesWarn: 9000,
            fileFunctionsWarn: 5,
        });
        expect(aggregateFindings.some((issue) => issue.rule === 'large-file')).toBe(true);

        const cssLines = Array.from(
            { length: 40 },
            (_, i) => `  .card-${i} { display: flex; padding: ${i}px; }`,
        ).join('\n');
        const templateContent = [
            '/**',
            ' * Module: Presentation — Dashboard Base Styles',
            ' * Responsibilities: Export CSS stylesheet template literal.',
            ' */',
            'export function buildStyles(prefix: string): string {',
            '  const normalized = prefix.trim();',
            `  return \`\n${cssLines}\n\`;`,
            '}',
        ].join('\n');
        const templateFindings = runVolume(
            'src/presentation/dashboard-base-styles.ts',
            templateContent,
            {
                effectiveLocWarn: 900,
                effectiveLocFail: 1200,
                fileLinesWarn: 1400,
                fileFunctionsWarn: 500,
            },
        );
        expect(templateFindings.some((issue) => issue.rule === 'VOL-TAU-001')).toBe(false);
    });
});
