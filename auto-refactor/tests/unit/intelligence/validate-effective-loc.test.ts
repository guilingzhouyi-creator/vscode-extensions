/**
 * Module: Unit Test — Multi-Language Elastic LOC & Intra-File Zone Partitioning
 * File Path: tests/unit/intelligence/validate-effective-loc.test.ts
 * Architecture Role: Regression suite asserting multi-language verbosity normalization,
 *   human-readable metric parsing, intra-file zone decomposition, and CLI config cascades.
 * Dependencies & Triggers: Consumes vitest, config/metric-parser, elastic-budget-matrix,
 *   and zone-partitioner; executed via `vitest run` or `test-parallel` filter `validate-effective-loc`.
 * Responsibilities:
 *   1. Assert parseHumanMetric converts metric suffixes (1k, 2.5k, 50k, 0.5M).
 *   2. Assert multi-language verbosity matrix (Python 0.7, TS 1.0, Rust 1.25, Go 1.4).
 *   3. Assert dynamic role budget scaling under custom base effective LOC budgets.
 *   4. Assert intra-file semantic zone partitioning for compute kernels vs interface gateways.
 *   5. Assert resolveConfig cascades effectiveLoc into large-file analyzer options.
 * Exit Semantics & Design Rationale: Pure unit assertions over deterministic fixtures.
 */

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { resolveConfig } from '../../../src/core/config/config';
import { parseHumanMetric } from '../../../src/core/config/metric-parser';
import type { CodeDensityMetrics } from '../../../src/core/intelligence/code-density-analyzer';
import {
    getLanguageVerbosityFactor,
    getRoleBudget,
} from '../../../src/core/intelligence/elastic-budget-matrix';
import {
    partitionFileZones,
    ZONE_COMPUTE_KERNEL,
} from '../../../src/core/intelligence/zone-partitioner';

const AUTO_REFACTOR_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');

describe('Elastic LOC & Intra-File Zone Partitioner Suite', () => {
    it('parses scalar numbers and human metric suffixes accurately', () => {
        expect(parseHumanMetric(800)).toBe(800);
        expect(parseHumanMetric('800')).toBe(800);
        expect(parseHumanMetric('1k')).toBe(1000);
        expect(parseHumanMetric('1K')).toBe(1000);
        expect(parseHumanMetric('2.5k')).toBe(2500);
        expect(parseHumanMetric('20k')).toBe(20000);
        expect(parseHumanMetric('50k')).toBe(50000);
        expect(parseHumanMetric('0.5M')).toBe(500000);
        expect(parseHumanMetric('invalid', 800)).toBe(800);
        expect(parseHumanMetric(-100, 800)).toBe(800);
    });

    it('scales role budgets according to multi-language verbosity matrix', () => {
        expect(getLanguageVerbosityFactor('python')).toBe(0.7);
        expect(getLanguageVerbosityFactor('.py')).toBe(0.7);
        expect(getLanguageVerbosityFactor('typescript')).toBe(1.0);
        expect(getLanguageVerbosityFactor('ts')).toBe(1.0);
        expect(getLanguageVerbosityFactor('rust')).toBe(1.25);
        expect(getLanguageVerbosityFactor('rs')).toBe(1.25);
        expect(getLanguageVerbosityFactor('go')).toBe(1.4);
        expect(getLanguageVerbosityFactor('unknown_lang')).toBe(1.0);

        const pyBudget = getRoleBudget('business_module', 'python');
        const tsBudget = getRoleBudget('business_module', 'typescript');
        const rsBudget = getRoleBudget('business_module', 'rust');
        const goBudget = getRoleBudget('business_module', 'go');

        expect(pyBudget.effectiveLocWarn).toBe(Math.round(280 * 0.7));
        expect(tsBudget.effectiveLocWarn).toBe(280);
        expect(rsBudget.effectiveLocWarn).toBe(Math.round(280 * 1.25));
        expect(goBudget.effectiveLocWarn).toBe(Math.round(280 * 1.4));

        const customParamBudget = getRoleBudget('algorithm_computation', 'rust', 2000);
        expect(customParamBudget.effectiveLocWarn).toBeGreaterThan(2000);
    });

    it('partitions intra-file semantic zones into lookup, kernel, and gateway segments', () => {
        const sampleContent = `
const TABLE_MATRIX = [1, 2, 3, 4, 5];
const MAPPING_DICT = { a: 1, b: 2 };

function computeKernelCore(data) {
  let acc = 0;
  for (let i = 0; i < data.length; i++) {
    acc += data[i] * 2;
  }
  return acc;
}

export function apiGatewayHandler(req) {
  return computeKernelCore(req.items);
}
`;

        const density: CodeDensityMetrics = {
            physicalLines: 20,
            effectiveCodeLines: 14,
            effectiveDensity: 0.7,
            commentRatio: 0.0,
            blankRatio: 0.2,
            dataConfigRatio: 0.1,
            classificationCounts: {
                EFFECTIVE_CODE: 14,
                COMMENT_LINE: 0,
                BLANK_LINE: 4,
                FORMATTED_WRAP: 2,
                AUTO_GENERATED: 0,
                DATA_DECLARATION: 2,
                CONFIG_DECLARATION: 0,
                TEMPLATE_DSL: 0,
                FRAMEWORK_SCAFFOLD: 0,
            },
            isLowDensityDocumented: false,
        };

        const profile = partitionFileZones(sampleContent, 'sample-operator.ts', density);

        expect(typeof profile.entanglementIndex).toBe('number');
        expect(typeof profile.isDecoupled).toBe('boolean');
        expect(profile.segments.length).toBeGreaterThanOrEqual(2);
        expect(profile.distribution[ZONE_COMPUTE_KERNEL]).toBeGreaterThan(0);
    });

    it('cascades CLI effectiveLoc and fileLinesWarn overrides into large-file analyzer options', () => {
        const cfg = resolveConfig({
            root: AUTO_REFACTOR_ROOT,
            effectiveLoc: 2000,
            fileLinesWarn: 3000,
        });

        expect(cfg.thresholds.fileLinesWarn).toBe(3000);
        const largeFileOpts = cfg.analyzers['large-file']?.options ?? {};
        expect(largeFileOpts.effectiveLocWarn).toBe(2000);
        expect(largeFileOpts.fileLinesWarn).toBe(3000);
    });
});
