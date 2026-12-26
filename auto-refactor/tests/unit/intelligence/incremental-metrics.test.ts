/**
 * Module: Unit Test — Incremental Maintainability Metrics
 * File Path: tests/unit/intelligence/incremental-metrics.test.ts
 * Architecture Role: Checks the public metrics that support the consumer coupling gate.
 * Dependencies & Triggers: Vitest imports `src/api`.
 * Responsibilities: Verify effective code, complexity, coupling, duplication, and gate verdicts.
 * Exit Semantics & Design Rationale: Fixed inputs lock lexical behavior and configuration options.
 */

import { expect, test } from 'vitest';
import {
    computeComplexityProxy,
    computeCoupling,
    computeEffectiveLoc,
    computeIncrementalMetrics,
    countDuplicateLines,
} from '../../../src/api';

const ORIGINAL_IMPORTS = [
    "import { HelperA } from '@acme/helpers-a';",
    "import { HelperB } from '@acme/helpers-b';",
];

const ORIGINAL_SOURCE = [
    ...ORIGINAL_IMPORTS,
    'export class MonolithicWorker {',
    ...Array.from({ length: 530 }, (_, step) => `  public step${step}() { return ${step} * 2; }`),
    '}',
].join('\n');

test('rejects a refactor that deletes over 500 effective lines and raises external coupling', () => {
    const refactored = [
        ...ORIGINAL_IMPORTS,
        "import { SubModule } from '@acme/sub-module';",
        "import { ExternalService } from '@acme/external-service';",
        "import { EventBus } from '@acme/events';",
        "import { Storage } from '@acme/storage';",
        "import { Config } from '@acme/config';",
        'export class RefactoredWorker {',
        '  public execute() { ExternalService.call(Config.get()); }',
        '}',
    ].join('\n');
    const metrics = computeIncrementalMetrics(ORIGINAL_SOURCE, refactored);
    expect(metrics.effectiveLocDelta).toBeLessThan(-500);
    expect(metrics.couplingDelta).toBeGreaterThan(0);
    expect(metrics.verdict).toBe('FAILED');
    expect(metrics.rejectionRationale).toContain('Anti-pattern rejected');
    expect(metrics.rejectionRationale).toContain('maintainability invariant');
});

test('accepts a smaller refactor with less external coupling', () => {
    const refactored = [ORIGINAL_IMPORTS[0], 'export function run() { return 42; }'].join('\n');
    expect(computeIncrementalMetrics(ORIGINAL_SOURCE, refactored).verdict).toBe('PASSED');
});

test('does not count a relative import as new external coupling', () => {
    const refactored = [
        ...ORIGINAL_IMPORTS,
        "import { Extracted } from './extracted-locally';",
        'export function run() { return Extracted.value(); }',
    ].join('\n');
    expect(computeIncrementalMetrics(ORIGINAL_SOURCE, refactored)).toMatchObject({
        couplingDelta: 0,
        verdict: 'PASSED',
    });
});

test.each([
    ['/* note */ const y = 2;\nconst z = 3;\n', 2],
    ['// note\n# note\n\n', 0],
])('counts %i effective code lines in %j', (source, expected) => {
    expect(computeEffectiveLoc(source)).toBe(expected);
});

test.each(['// if (a) { } && || ??\nconst a = 1;', 'const s = "if && || ? :";'])(
    'ignores branch tokens in prose in %j',
    (source) => expect(computeComplexityProxy(source)).toBe(1),
);

test.each([
    ["import { X } from './local';", 0],
    ["import { X } from '../up';", 0],
    ["import fs from 'node:fs';", 1],
    ["// from 'ghost-pkg'", 0],
    ['const s = "import x from \'ghost-pkg\';";', 0],
    ["import { X } from 'real-pkg';", 1],
])('counts external dependencies in %j', (source, expected) => {
    expect(computeCoupling(source)).toBe(expected);
});

test('counts repeated lines and only enforces duplication through a declared floor', () => {
    const first = 'function a() { return 1; }\nfunction b() { return 2; }\n';
    const repeated = 'function c() { return 1; }\n';
    const next = first + repeated + repeated;
    expect(countDuplicateLines(first)).toBe(0);
    expect(countDuplicateLines(next)).toBe(1);

    const relaxed = computeIncrementalMetrics(first, next);
    expect(relaxed).toMatchObject({ duplicationDelta: 1, verdict: 'PASSED' });
    expect(relaxed.maintainabilityDelta).toBeLessThan(0);
    const floored = computeIncrementalMetrics(first, next, { minMaintainabilityDelta: 0 });
    expect(floored.verdict).toBe('FAILED');
    expect(floored.rejectionRationale).toContain('declared floor');
});
