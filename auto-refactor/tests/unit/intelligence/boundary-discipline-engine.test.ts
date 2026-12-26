/**
 * Module: Boundary discipline regression tests
 * File Path: tests/unit/intelligence/boundary-discipline-engine.test.ts
 * Architecture Role: Verify the utility routing and audit contracts.
 * Dependencies & Triggers: Vitest and the boundary discipline engine.
 * Responsibilities: Cover canonical destinations, mixed utilities, and indirection.
 * Exit Semantics & Design Rationale: Deterministic utility file descriptors drive the audit.
 */
import { expect, it } from 'vitest';
import {
    auditBoundaryDiscipline,
    routeSymbolDestination,
} from '../../../src/core/intelligence/boundary-discipline-engine';
import type { UtilityFileInspectionContext } from '../../../src/core/intelligence/boundary-discipline-engine';

/** Supply the defaults shared by utility audit fixtures. */
function makeUtilityFile(overrides: Partial<UtilityFileInspectionContext>) {
    const fixture: UtilityFileInspectionContext = {
        filePath: 'src/util.ts',
        loc: 100,
        exportedSymbols: [
            {
                name: 'fn',
                line: 10,
                category: 'domain_dto',
                suggestedStream: 'foundation_capability_layer',
                isPure: false,
            },
        ],
        distinctCategoryCount: 1,
        isGenericUtilityName: false,
        hasCyclicDependencies: false,
        delegationHopDepth: 1,
    };
    return { ...fixture, ...overrides };
}

it.each([
    ['calculateCircleArea', 'algorithm_operator_library', 'math'],
    ['DEFAULT_TIMEOUT_MS', 'constant_registry_library', 'constant'],
    ['validateUserAge', 'rule_policy_module', 'validation_rule'],
    ['formatIsoTimestamp', 'foundation_capability_layer', 'formatting'],
])('routes %s to %s with category %s', (name, stream, category) => {
    expect(routeSymbolDestination(name, true)).toMatchObject({ stream, category });
});

it('flags a mixed generic utility and suggests the canonical destinations', () => {
    const file = makeUtilityFile({
        filePath: 'src/common/utils.ts',
        loc: 450,
        exportedSymbols: [
            {
                name: 'roundCents',
                line: 10,
                category: 'math',
                suggestedStream: 'algorithm_operator_library',
                isPure: true,
            },
            {
                name: 'MAX_RETRIES',
                line: 30,
                category: 'constant',
                suggestedStream: 'constant_registry_library',
                isPure: true,
            },
            {
                name: 'validateEmail',
                line: 50,
                category: 'validation_rule',
                suggestedStream: 'rule_policy_module',
                isPure: true,
            },
            {
                name: 'formatCurrency',
                line: 80,
                category: 'formatting',
                suggestedStream: 'foundation_capability_layer',
                isPure: true,
            },
        ],
        distinctCategoryCount: 4,
        isGenericUtilityName: true,
    });
    expect(auditBoundaryDiscipline([file]).issues).toMatchObject([
        {
            rule: 'ARCH-UTL-001',
            detail: { distinctCategoryCount: 4 },
            suggestion: expect.stringContaining('four canonical destinations'),
        },
    ]);
});

it.each([
    {
        fixture: { filePath: 'src/adapters/proxy_facade_layer.ts', delegationHopDepth: 4 },
        detail: { delegationHopDepth: 4 },
    },
    {
        fixture: { filePath: 'src/shared/domain_bridge.ts', hasCyclicDependencies: true },
        detail: { hasCyclicDependencies: true },
    },
])('flags spurious indirection in $fixture.filePath', ({ fixture, detail }) => {
    expect(auditBoundaryDiscipline([makeUtilityFile(fixture)]).issues).toMatchObject([
        { rule: 'ARCH-ABS-001', detail },
    ]);
});

it('allows a focused operator library', () => {
    const file = makeUtilityFile({
        filePath: 'src/algo/vector_math.ts',
        exportedSymbols: ['vectorAdd', 'vectorSub'].map((name, index) => ({
            name,
            line: (index + 1) * 10,
            category: 'math',
            suggestedStream: 'algorithm_operator_library',
            isPure: true,
        })),
    });
    expect(auditBoundaryDiscipline([file]).issues).toEqual([]);
});
