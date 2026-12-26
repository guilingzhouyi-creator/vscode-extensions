/**
 * Module: Verification Harness — Extended Vitest Suite Filter Registry
 * File Path: scripts/common/suite-filters-extended.ts
 * Architecture Role: Supplies the second half of `VITEST_SUITE_FILTERS` plus the canonical
 *   `VitestSuiteFilter` tuple type so `suite-filters.ts` remains comfortably within per-file
 *   weighted ELOC differential bounds without changing consumer imports.
 * Dependencies & Triggers: Pure data module imported solely by `scripts/common/suite-filters.ts`.
 * Responsibilities:
 *   1. Export `VitestSuiteFilter` tuple contract.
 *   2. Export `EXTENDED_VITEST_SUITE_FILTERS` covering security through language-adapter suites.
 * Exit Semantics & Design Rationale: Zero runtime side effects; separated symmetrically by
 *   registry section so both filter modules stay maintainable and reviewable.
 */

/** Mapping from legacy suite filter name to one or more Vitest test files. */
export type VitestSuiteFilter = readonly [name: string, files: readonly string[]];

/** Extended legacy suite filters spread into `VITEST_SUITE_FILTERS`. */
export const EXTENDED_VITEST_SUITE_FILTERS: readonly VitestSuiteFilter[] = [
    ['validate-security-preflight', ['tests/unit/security/validate-security.test.ts']],
    ['validate-security', ['tests/unit/security/validate-security-levels.test.ts']],
    [
        'validate-governance',
        [
            'tests/unit/governance/validate-governance-rules.test.ts',
            'tests/unit/governance/validate-governance-adaptation.test.ts',
        ],
    ],
    [
        'validate-generalized',
        [
            'tests/unit/governance/validate-generalized-capabilities.test.ts',
            'tests/unit/governance/validate-generalized-hygiene.test.ts',
        ],
    ],
    ['validate-language-matrix', ['tests/unit/quality/lang-language-matrix.test.ts']],
    ['validate-modern-packs', ['tests/unit/quality/lang-modern-packs.test.ts']],
    ['validate-stdlib-profile', ['tests/unit/quality/lang-stdlib-profile.test.ts']],
    [
        'validate-shell-lint',
        [
            'tests/unit/quality/lang-shell-lint-rules.test.ts',
            'tests/unit/quality/lang-shell-lint-safety.test.ts',
        ],
    ],
    ['validate-python', ['tests/unit/quality/lang-python.test.ts']],
    ['validate-python-imports', ['tests/unit/quality/lang-python-imports.test.ts']],
    ['validate-python-modern', ['tests/unit/quality/lang-python-modern.test.ts']],
    ['validate-rust-modern', ['tests/unit/quality/lang-rust-modern.test.ts']],
    ['validate-ts-modern', ['tests/unit/quality/lang-ts-modern.test.ts']],
    [
        'validate-go-support',
        [
            'tests/unit/quality/lang-go-support-adapter.test.ts',
            'tests/unit/quality/lang-go-support-modern.test.ts',
        ],
    ],
    ['validate-sparse-scheduler', ['tests/unit/core/sparse-scheduler.test.ts']],
    ['validate-tensor-partitions', ['tests/unit/core/tensor-partitions.test.ts']],
    ['validate-grouped-moe-dispatch', ['tests/unit/core/grouped-moe-dispatch.test.ts']],
    ['validate-change-quality-arbiter', ['tests/unit/scoring/change-quality-arbiter.test.ts']],
    [
        'validate-project-governance-evaluator',
        ['tests/unit/governance/project-governance-evaluator.test.ts'],
    ],
    ['validate-quality-efficiency', ['tests/unit/scoring/quality-efficiency.test.ts']],
    [
        'validate-topological-churn-scoring',
        ['tests/unit/scoring/topological-churn-scoring.test.ts'],
    ],
    ['validate-agent-quota-gateway', ['tests/unit/resilience/agent-quota-gateway.test.ts']],
    [
        'validate-feedback-adaptive-supervisor',
        ['tests/unit/governance/feedback-adaptive-supervisor.test.ts'],
    ],
    ['validate-domain-adapters', ['tests/unit/analyzers/validate-domain-adapters.test.ts']],
    ['validate-fail-closed', ['tests/unit/governance/validate-fail-closed.test.ts']],
    ['validate-regex-ssot', ['tests/unit/governance/validate-regex-ssot.test.ts']],
    ['validate-path-classifier', ['tests/unit/quality/validate-path-classifier.test.ts']],
    ['validate-sidecar-coverage', ['tests/unit/reporting/validate-sidecar-coverage.test.ts']],
    ['validate-report-schema', ['tests/unit/reporting/validate-report-schema.test.ts']],
    ['validate-control-flow-graph', ['tests/unit/core/control-flow-graph.test.ts']],
    [
        'validate-control-flow-nesting-tolerance',
        ['tests/unit/architecture/control-flow-nesting-tolerance.test.ts'],
    ],
    [
        'validate-constant-library-topology',
        ['tests/unit/architecture/constant-library-topology.test.ts'],
    ],
    [
        'validate-nested-constant-cleanliness',
        ['tests/unit/governance/nested-constant-cleanliness.test.ts'],
    ],
    ['validate-diff-score', ['tests/unit/scoring/diff-score.test.ts']],
    [
        'validate-coverage-telemetry-fusion',
        ['tests/unit/scoring/coverage-telemetry-fusion.test.ts'],
    ],
    [
        'validate-data-flow',
        [
            'tests/unit/intelligence/data-flow.test.ts',
            'tests/unit/intelligence/incremental-metrics.test.ts',
            'tests/unit/consumer/consumer-runner-artifact.test.ts',
        ],
    ],
    ['validate-project-neutrality', ['tests/unit/quality/project-neutrality.test.ts']],
    ['validate-physical-naming', ['tests/unit/quality/physical-naming.test.ts']],
    ['validate-marker-scope', ['tests/unit/quality/marker-scope.test.ts']],
    ['validate-governance-exemptions', ['tests/unit/quality/governance-exemptions.test.ts']],
    ['validate-empty-directory-audit', ['tests/unit/scanner/empty-directory-audit.test.ts']],
    ['validate-baseline-ratchet', ['tests/unit/scanner/baseline-ratchet.test.ts']],
    [
        'validate-consumer-runner',
        [
            'tests/unit/consumer/consumer-runner-cli.test.ts',
            'tests/unit/consumer/consumer-runner-e2e.test.ts',
            'tests/unit/consumer/consumer-runner-artifact.test.ts',
        ],
    ],
    ['validate-ast-query', ['tests/unit/ast/ast-query.test.ts']],
    ['validate-name-integrity', ['tests/unit/core/name-integrity.test.ts']],
    ['validate-constants-ssot', ['tests/unit/governance/constants-ssot.test.ts']],
    ['validate-latency-metrics', ['tests/unit/governance/latency-metrics.test.ts']],
    [
        'validate-boundary-discipline-engine',
        ['tests/unit/intelligence/boundary-discipline-engine.test.ts'],
    ],
    ['validate-code-density', ['tests/unit/intelligence/code-density.test.ts']],
    ['validate-dimension-consistency', ['tests/unit/scoring/dimension-consistency.test.ts']],
    [
        'validate-config-driven-architecture',
        ['tests/unit/architecture/config-driven-architecture.test.ts'],
    ],
    ['validate-meta-architecture', ['tests/unit/architecture/meta-architecture.test.ts']],
    ['validate-data-architecture', ['tests/unit/intelligence/data-architecture.test.ts']],
    [
        'validate-sparse-ast-hopper',
        [
            'tests/unit/scanner/sparse-ast-hopper.test.ts',
            'tests/unit/scanner/sliding-symbol-stream.test.ts',
        ],
    ],
    ['validate-risk-fusion-engine', ['tests/unit/scoring/risk-fusion-engine.test.ts']],
    ['validate-static-quality-model', ['tests/unit/scoring/static-quality-model.test.ts']],
    ['validate-scoring-parameters', ['tests/unit/scoring/scoring-parameters.test.ts']],
    ['validate-ring-buffer-bus', ['tests/unit/core/ring-buffer-bus.test.ts']],
    ['validate-scheduler-pools', ['tests/unit/core/scheduler-pools.test.ts']],
    ['validate-dspark-radix-cache', ['tests/unit/ast/dspark-radix-cache.test.ts']],
    ['validate-regex-constants', ['tests/unit/core/regex-constants.test.ts']],
    ['validate-gate-system', ['tests/unit/quality/gate-system.test.ts']],
    ['validate-code-evolution-scoring', ['tests/unit/scoring/code-evolution-scoring.test.ts']],
    ['validate-closed-loop', ['tests/unit/scoring/closed-loop.test.ts']],
    ['validate-composite-gate', ['tests/unit/praxis/composite-gate.test.ts']],
    ['validate-dynamic-quality-model', ['tests/unit/scoring/dynamic-quality-model.test.ts']],
    ['validate-archetype-weight-tuner', ['tests/unit/scoring/archetype-weight-tuner.test.ts']],
    [
        'validate-resource-pooling-auditor',
        ['tests/unit/intelligence/resource-pooling-auditor.test.ts'],
    ],
    ['validate-semantic-ir', ['tests/unit/quality/semantic-ir.test.ts']],
    ['validate-topology-cache', ['tests/unit/core/topology-cache.test.ts']],
    ['validate-baseline-freeze', ['tests/unit/governance/baseline-freeze.test.ts']],
    [
        'validate-trajectory-learning',
        [
            'tests/unit/trajectory/trajectory-recipe-extraction.test.ts',
            'tests/unit/trajectory/trajectory-scoring-regression.test.ts',
        ],
    ],
    [
        'validate-confidence-calibration',
        ['tests/unit/scoring/confidence-calibration-ratchet.test.ts'],
    ],
    ['validate-memory-governor', ['tests/unit/core/memory-governor.test.ts']],
    ['validate-capp-protocol', ['tests/unit/praxis/capp-protocol.test.ts']],
    [
        'validate-cognitive-cost-anti-gaming',
        ['tests/unit/scoring/cognitive-cost-anti-gaming.test.ts'],
    ],
    ['validate-suppression-gate', ['tests/unit/scanner/suppression-gate.test.ts']],
    ['validate-logistic-deduction-curve', ['tests/unit/math/logistic-deduction-curve.test.ts']],
    ['validate-refactoring-roi-arbiter', ['tests/unit/scoring/refactoring-roi-arbiter.test.ts']],
    ['validate-i18n-cleanliness', ['tests/unit/governance/i18n-cleanliness.test.ts']],
    [
        'validate-framework-lifecycle-guards',
        ['tests/unit/analyzers/framework-lifecycle-guards.test.ts'],
    ],
    ['validate-gdscript-adapter-tolerance', ['tests/unit/ast/gdscript-adapter-tolerance.test.ts']],
    ['validate-pools-optimization', ['tests/unit/core/pools-optimization.test.ts']],
    [
        'validate-role-aware-deduplication',
        ['tests/unit/analyzers/role-aware-deduplication.test.ts'],
    ],
    ['validate-literal-policy-declarative', ['tests/unit/core/literal-policy-declarative.test.ts']],
    ['validate-docs', ['tests/unit/quality/documentation-scan.test.ts']],
    ['validate-trajectory-accumulator', ['tests/unit/trajectory/trajectory-accumulator.test.ts']],
    ['validate-symbol-index', ['tests/unit/intelligence/symbol-index.test.ts']],
    ['validate-facade-governance', ['tests/unit/governance/facade-governance.test.ts']],
    ['validate-call-graph', ['tests/unit/intelligence/call-graph.test.ts']],
    ['validate-literal-index', ['tests/unit/intelligence/literal-index.test.ts']],
    ['validate-error-flow', ['tests/unit/quality/error-flow.test.ts']],
    [
        'validate-diff',
        [
            'tests/unit/diff/diff-equivalence.test.ts',
            'tests/unit/diff/diff-fallback-delta.test.ts',
            'tests/unit/diff/diff-daemon-roundtrip.test.ts',
        ],
    ],
    ['validate-diff-interface', ['tests/unit/diff/diff-interface.test.ts']],
    [
        'test-codec',
        ['tests/unit/core/result-codec.test.ts', 'tests/unit/core/result-codec-fidelity.test.ts'],
    ],
    ['validate-compact-ledger', ['tests/unit/trajectory/compact-ledger.test.ts']],
    ['validate-pattern-kernel', ['tests/unit/core/domain-matcher.test.ts']],
    ['validate-shadowing', ['tests/unit/analyzers/python-shadowing.test.ts']],
    ['validate-language-adapters', ['tests/unit/quality/language-adapters.test.ts']],
];
