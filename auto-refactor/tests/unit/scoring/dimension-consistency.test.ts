/**
 * Module: Quality dimension consistency regression tests
 * File Path: tests/unit/scoring/dimension-consistency.test.ts
 * Architecture Role: Cross-check registered rule families against score deductions.
 * Dependencies & Triggers: Vitest, the rule registry, and declarative dimension tables.
 * Responsibilities: Verify family resolution, analyzer coverage, and bounded axis charges.
 * Exit Semantics & Design Rationale: Exercise the registered predicates with synthetic findings.
 */
import { expect, it } from 'vitest';
import { RULE_REGISTRY } from '../../../src/core/rules/registry';
import {
    FAMILY_DIMENSIONS,
    familyDimensionOf,
} from '../../../src/core/scoring/dimension-deductions';
import { DIMENSION_RULES } from '../../../src/core/scoring/dimension-rule-table';
import type { QualityDimension } from '../../../src/core/scoring/scoringTypes';
import type { Issue } from '../../../src/core/types';

const MAX_AXES_PER_FINDING = 4;

/** Collect all possible dimension charges for each analyzer in the table. */
function collectAnalyzerAxes() {
    const tableAxes = new Map<string, Set<QualityDimension>>();
    for (const { analyzer, dimension } of DIMENSION_RULES) {
        const axes = tableAxes.get(analyzer) ?? new Set<QualityDimension>();
        axes.add(dimension);
        tableAxes.set(analyzer, axes);
    }
    return tableAxes;
}

/** Collect only the dimensions whose predicates cover a registered finding. */
function collectFindingAxes(rule: (typeof RULE_REGISTRY)[number]) {
    const finding: Issue = {
        id: rule.id,
        analyzer: rule.analyzer,
        rule: rule.id,
        message: 'message' in rule && typeof rule.message === 'string' ? rule.message : rule.id,
        severity: 'warning',
        location: {
            file: 'fixture.ts',
            start: { line: 1, column: 1 },
            end: { line: 1, column: 1 },
        },
        detail: {},
    };
    const axes = new Set<QualityDimension>();
    for (const row of DIMENSION_RULES) {
        if (row.analyzer === finding.analyzer && !axes.has(row.dimension) && row.covers(finding)) {
            axes.add(row.dimension);
        }
    }
    return axes;
}

it('charges covered registered rules to their family dimension', () => {
    const conflicts = [];
    for (const rule of RULE_REGISTRY) {
        const routed = familyDimensionOf(rule.id);
        if (!routed) continue;
        const axes = collectFindingAxes(rule);
        if (axes.size > 0 && !axes.has(routed)) {
            conflicts.push({ rule: rule.id, analyzer: rule.analyzer, routed, axes: [...axes] });
        }
    }
    expect(conflicts).toEqual([]);
});

it('charges each table analyzer to at least one dimension', () => {
    const uncharged = [...collectAnalyzerAxes()].filter(([, axes]) => axes.size === 0);
    expect(uncharged).toEqual([]);
});

it('resolves each bare family identifier', () => {
    const unresolved = Object.keys(FAMILY_DIMENSIONS).filter(
        (family) => familyDimensionOf(family) === null,
    );
    expect(unresolved).toEqual([]);
});

it('bounds the number of dimensions that any analyzer can charge', () => {
    const excessive = [...collectAnalyzerAxes()]
        .filter(([, axes]) => axes.size > MAX_AXES_PER_FINDING)
        .map(([analyzer, axes]) => ({ analyzer, axes: [...axes] }));
    expect(excessive).toEqual([]);
});
