/**
 * Module: Verification Harness — Vitest Suite Filter Registry
 * File Path: scripts/common/suite-filters.ts
 * Architecture Role: Maps legacy suite names to Vitest unit test file paths so filtered runs
 *   (`npm test -- <suite-name>` and `--skip-unit`) retain backward-compatible suite selection.
 * Dependencies & Triggers: Imported by `scripts/test-parallel.ts` and
 *   `scripts/validate-suite-manifest.ts`; pure data with zero runtime side effects.
 * Responsibilities:
 *   1. Define the `VitestSuiteFilter` tuple contract and LPT priority set.
 *   2. Maintain the canonical `VITEST_SUITE_FILTERS` mapping to `tests/unit` test files.
 * Exit Semantics & Design Rationale: Separated from `suite-registry.ts` so both files remain
 *   compact, under volume budgets, and free of circular dependencies.
 */

import { EXTENDED_VITEST_SUITE_FILTERS, type VitestSuiteFilter } from './suite-filters-extended';

export type { VitestSuiteFilter };

/** Priority set for heavy suites scheduled first in the parallel pool (LPT ordering). */
export const HIGH_LATENCY_SUITES_PRIORITY: ReadonlySet<string> = new Set([
    'validate-batch-git-history',
    'validate-data-flow',
    'validate-review-memory',
    'validate-triplane-cross-project',
    'validate-no-empty-scripts',
    'validate-asymmetric',
    'validate-generalized',
    'validate-security',
    'validate-language-matrix',
    'validate-grouped-moe-dispatch',
    'validate-governance',
    'validate-self-slice-audit',
    'validate-context-slice',
]);

/** Legacy validation suite names mapped to their migrated Vitest unit test files. */
export const VITEST_SUITE_FILTERS: readonly VitestSuiteFilter[] = [
    ['validate-gate-governance', ['tests/unit/governance/gate-governance.test.ts']],
    ['validate-gate-feedback', ['tests/unit/governance/gate-feedback.test.ts']],
    [
        'validate-gate-architecture-enhancement',
        ['tests/unit/governance/gate-architecture-enhancement.test.ts'],
    ],
    ['validate-gate-project-scope', ['tests/unit/governance/gate-project-scope.test.ts']],
    ['validate-role-inference', ['tests/unit/governance/validate-role-inference.test.ts']],
    [
        'validate-semantic-domain-detector',
        ['tests/unit/intelligence/validate-semantic-domain-detector.test.ts'],
    ],
    [
        'validate-file-taxonomy-ontology',
        ['tests/unit/architecture/validate-file-taxonomy-ontology.test.ts'],
    ],
    [
        'validate-structured-resource-topology',
        ['tests/unit/architecture/validate-structured-resource-topology.test.ts'],
    ],
    [
        'validate-function-cohesion-skeleton',
        ['tests/unit/intelligence/validate-function-cohesion-skeleton.test.ts'],
    ],
    ['validate-effective-loc', ['tests/unit/intelligence/validate-effective-loc.test.ts']],
    ['validate-aas-placeholder-patches', ['tests/unit/reporting/aas-placeholder-patches.test.ts']],
    ['validate-agent-actionable', ['tests/unit/reporting/agent-actionable.test.ts']],
    ['validate-praxis', ['tests/unit/praxis/praxis-foundation.test.ts']],
    ['validate-praxis-presentation', ['tests/unit/praxis/praxis-presentation.test.ts']],
    ['validate-dual-faced-presentation', ['tests/unit/praxis/dual-faced-presentation.test.ts']],
    ['validate-disaggregated-recipe', ['tests/unit/praxis/disaggregated-recipe.test.ts']],
    ['validate-yaml-adapter', ['tests/unit/quality/lang-yaml-adapter.test.ts']],
    ['validate-shell-safety', ['tests/unit/quality/lang-shell-safety.test.ts']],
    ['validate-universal-rules', ['tests/unit/quality/validate-universal-rules.test.ts']],
    ['validate-performance-rules', ['tests/unit/quality/validate-performance-rules.test.ts']],
    ['validate-simplify', ['tests/unit/quality/validate-simplify.test.ts']],
    ['validate-comment-hygiene', ['tests/unit/quality/validate-comment-hygiene.test.ts']],
    ['validate-comment-governance', ['tests/unit/quality/validate-comment-governance.test.ts']],
    ['validate-test-modernity', ['tests/unit/quality/validate-test-modernity.test.ts']],
    ['validate-triplane-cross-project', ['tests/unit/governance/triplane-cross-project.test.ts']],
    [
        'validate-frontend-architecture-governance',
        ['tests/unit/governance/frontend-architecture-governance.test.ts'],
    ],
    ['validate-no-empty-scripts', ['tests/unit/governance/no-empty-scripts.test.ts']],
    [
        'validate-naming-decoupling-architecture',
        ['tests/unit/quality/validate-naming-decoupling-architecture.test.ts'],
    ],
    [
        'validate-naming-standardization-clarification',
        ['tests/unit/quality/validate-naming-standardization-clarification.test.ts'],
    ],
    [
        'validate-terminology-governance',
        ['tests/unit/quality/validate-terminology-governance.test.ts'],
    ],
    ['validate-constant-governance', ['tests/unit/quality/validate-constant-governance.test.ts']],
    [
        'validate-dual-track-test-topology',
        ['tests/unit/quality/validate-dual-track-test-topology.test.ts'],
    ],
    ['validate-naming-suite', ['tests/unit/quality/validate-naming-suite.test.ts']],
    [
        'validate-autonomy-scorer',
        [
            'tests/unit/scoring/autonomy-scorer-model.test.ts',
            'tests/unit/scoring/autonomy-scorer-integration.test.ts',
        ],
    ],
    ['validate-quality-quantification', ['tests/unit/scoring/quality-quantification.test.ts']],
    [
        'validate-scoring-coverage',
        [
            'tests/unit/scoring/scoring-coverage-scans.test.ts',
            'tests/unit/scoring/scoring-coverage-model.test.ts',
        ],
    ],
    ['validate-self-norms', ['tests/unit/governance/self-norms.test.ts']],
    [
        'validate-precision-governance',
        [
            'tests/unit/governance/precision-governance-math.test.ts',
            'tests/unit/governance/precision-governance-rules.test.ts',
        ],
    ],
    [
        'validate-compression',
        [
            'tests/unit/governance/compression-bounds-scan.test.ts',
            'tests/unit/governance/compression-bounds-corpus.test.ts',
        ],
    ],
    [
        'validate-test-runner-harness',
        ['tests/unit/governance/validate-test-runner-harness.test.ts'],
    ],
    [
        'validate-aas-reporter',
        [
            'tests/unit/reporting/aas-reporter-schema.test.ts',
            'tests/unit/reporting/aas-reporter-compression.test.ts',
            'tests/unit/reporting/aas-reporter-adjudication.test.ts',
        ],
    ],
    ['validate-multi-agent', ['tests/unit/praxis/multi-agent.test.ts']],
    ['validate-mit-corpus', ['tests/unit/scoring/mit-corpus.test.ts']],
    ['validate-scalable-e2e', ['tests/unit/architecture/scalable-e2e.test.ts']],
    ['validate-staged-slice', ['tests/unit/diff/validate-staged-slice.test.ts']],
    ['validate-elastic-staged-slice', ['tests/unit/diff/validate-elastic-staged-slice.test.ts']],
    ['validate-codemod-engine', ['tests/unit/codemod/validate-codemod-engine.test.ts']],
    ['validate-context-slice', ['tests/unit/intelligence/validate-context-slice.test.ts']],
    ['validate-slice-audit', ['tests/unit/diff/validate-slice-audit.test.ts']],
    ['validate-self-slice-audit', ['tests/unit/diff/validate-self-slice-audit.test.ts']],
    ['validate-batch-git-history', ['tests/unit/evolution/validate-batch-git-history.test.ts']],
    ['validate-e2e-stress', ['tests/unit/trajectory/validate-e2e-stress.test.ts']],
    ['validate-rule-aliases', ['tests/unit/quality/validate-rule-aliases.test.ts']],
    ['validate-rule-lexicon', ['tests/unit/quality/validate-rule-lexicon.test.ts']],
    ['validate-rules-registry', ['tests/unit/quality/validate-rules-registry.test.ts']],
    [
        'validate-five-core-capabilities',
        ['tests/unit/quality/validate-five-core-capabilities.test.ts'],
    ],
    ['validate-capabilities', ['tests/unit/quality/validate-capabilities.test.ts']],
    [
        'validate-rule-generalization',
        [
            'tests/unit/quality/validate-rule-generalization.test.ts',
            'tests/unit/quality/validate-rule-generalization-pipeline.test.ts',
        ],
    ],
    ['validate-bidirectional-swa', ['tests/unit/intelligence/validate-bidirectional-swa.test.ts']],
    [
        'validate-sparse-reference-replay',
        [
            'tests/unit/scanner/validate-sparse-reference-replay.test.ts',
            'tests/unit/scanner/validate-sparse-reference-adaptive.test.ts',
        ],
    ],
    ['validate-asymmetric', ['tests/unit/core/validate-asymmetric-routing.test.ts']],
    ['validate-review-memory', ['tests/unit/praxis/validate-review-memory.test.ts']],
    [
        'validate-preflight-audit-index',
        ['tests/unit/scanner/validate-preflight-audit-index.test.ts'],
    ],
    ['validate-frontend-exposure', ['tests/unit/reporting/validate-frontend-exposure.test.ts']],
    ['validate-semantic-eloc', ['tests/unit/governance/validate-semantic-eloc.test.ts']],
    ['validate-volume-budgets', ['tests/unit/governance/validate-volume-budgets.test.ts']],
    [
        'validate-elastic-complexity-budget',
        ['tests/unit/governance/validate-elastic-complexity-budget.test.ts'],
    ],
    [
        'validate-elastic-debt-budget',
        ['tests/unit/governance/validate-elastic-debt-budget.test.ts'],
    ],
    ['validate-vscode-ui-folding', ['tests/unit/governance/validate-vscode-ui-folding.test.ts']],
    ['validate-literal-policy', ['tests/unit/governance/validate-literal-policy.test.ts']],
    ...EXTENDED_VITEST_SUITE_FILTERS,
];
