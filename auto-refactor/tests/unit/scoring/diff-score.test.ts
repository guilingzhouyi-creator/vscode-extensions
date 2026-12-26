/**
 * Module: Diff scoring regression tests
 * File Path: tests/unit/scoring/diff-score.test.ts
 * Architecture Role: Verify verdicts and dimension deltas for source edits.
 * Dependencies & Triggers: Vitest and the source diff scorer.
 * Responsibilities: Cover coupling growth, local extraction, and published formulas.
 * Exit Semantics & Design Rationale: Compare edits against the same deterministic input.
 */
import { expect, it } from 'vitest';
import { scoreDiff } from '../../../src/core/scoring/diff-score';

const OLD_LOCAL = [
    "import { helper } from './helper';",
    'export function calculate(values) {',
    ...Array.from(
        { length: 55 },
        (_, index) => `  const step${index} = values[${index % 5}] + ${index};`,
    ),
    '  return helper(step0);',
    '}',
    '',
].join('\n');

const NEW_COUPLED = [
    ...Array.from('abcdefgh', (name) => `import ${name} from 'ext-${name}';`),
    'export function calculate(values) {',
    '  return a(b(c(d(e(f(g(h(values))))))));',
    '}',
    '',
].join('\n');

const NEW_EXTRACTED = [
    "import { helper } from './helper';",
    'function stepOf(values, index) {',
    '  return values[index % 5] + index;',
    '}',
    'export function calculate(values) {',
    '  return helper(stepOf(values, 0));',
    '}',
    '',
].join('\n');

const DEFAULT_WEIGHTS = {
    couplingPerUnit: 2,
    effectiveLocPerLine: 0.5,
    complexityPerUnit: 3,
    duplicationPerLine: 1,
};

/** Apply the published weight and round to two decimal places. */
function calculateExpectedDelta(metricValue: number, perUnit: number): number {
    return Math.round(-metricValue * perUnit * 100) / 100;
}

it('rejects a shorter implementation that raises external coupling', () => {
    const { verdict, metrics, dimensionDeltas } = scoreDiff(OLD_LOCAL, NEW_COUPLED);
    expect(verdict).toBe('FAILED');
    expect(metrics.effectiveLocDelta).toBeLessThan(0);
    expect(metrics.couplingDelta).toBeGreaterThan(0);
    expect(dimensionDeltas.architectureConsistency).toBeLessThan(0);
    expect(dimensionDeltas.maintainability).toBeGreaterThan(0);
    expect(dimensionDeltas.performanceEfficiency).toBe(
        calculateExpectedDelta(metrics.complexityDelta, DEFAULT_WEIGHTS.complexityPerUnit),
    );
    expect(dimensionDeltas.architectureConsistency).toBe(
        calculateExpectedDelta(metrics.couplingDelta, DEFAULT_WEIGHTS.couplingPerUnit),
    );
});

it('approves local extraction with stable architecture and higher maintainability', () => {
    const { verdict, dimensionDeltas } = scoreDiff(OLD_LOCAL, NEW_EXTRACTED);
    expect(verdict).toBe('PASSED');
    expect(dimensionDeltas.architectureConsistency ?? 0).toBeGreaterThanOrEqual(0);
    expect(dimensionDeltas.maintainability).toBeGreaterThan(0);
});

it('publishes applied weights and nonempty formulas with named metric deltas', () => {
    const { formulas, rationale } = scoreDiff(OLD_LOCAL, NEW_COUPLED);
    const nonemptyFormula = expect.stringMatching(/.+/);
    expect(formulas).toMatchObject({
        weights: DEFAULT_WEIGHTS,
        architectureConsistency: nonemptyFormula,
        performanceEfficiency: nonemptyFormula,
        maintainability: nonemptyFormula,
        duplication: nonemptyFormula,
    });
    expect(rationale.every((line) => line.includes('Delta'))).toBe(true);
});
