/**
 * Module: Verification Harness — Test Suite Registry Data Source
 * File Path: scripts/common/suite-registry.ts
 * Architecture Role: Pure data-only manifest of runnable test suites across the parallel pool,
 *   daemon lane, and self-audit lane, shared without circularity by `scripts/test-parallel.ts`
 *   and `scripts/validate-suite-manifest.ts`.
 * Dependencies & Triggers: Imported by `scripts/test-parallel.ts` and
 *   `scripts/validate-suite-manifest.ts`; also read statically by root `sync-doc-metrics.js`.
 * Responsibilities:
 *   1. Declare `PARALLEL_SUITES`, `DAEMON_SUITES`, `SELF_AUDIT_SUITES`, and `SEQUENTIAL_SUITES`.
 * Exit Semantics & Design Rationale: Zero runtime side effects and zero subprocess imports;
 *   preserving literal `const <LANE>_SUITES = [` and closing `];` delimiters keeps external
 *   metric readers compatible without regex fragility.
 */

import type { SuiteEntry } from './runner-process';

// Stage 1: Isolated parallel test suites (no shared daemon or corpus disk state)
export const PARALLEL_SUITES = [
    { name: 'validate-redundancy-governance', script: 'dist/cli/self-gate-redundancy.js' },
    { name: 'validate-review-loop', script: 'scripts/dist/validate-review-loop.js' },
    { name: 'validate-stale-dist', script: 'scripts/dist/validate-stale-dist.js' },
    { name: 'validate-suite-manifest', script: 'scripts/dist/validate-suite-manifest.js' },
];

// Stage 2: Partitioned Stateful Suites.
export const DAEMON_SUITES = [{ name: 'validate-warm', script: 'scripts/dist/validate-warm.js' }];

/** Stage 3: Self-audit, baseline radar, and rule-closure suites. */
export const SELF_AUDIT_SUITES = [
    { name: 'validate-self-audit', script: 'scripts/dist/validate-self-audit.js' },
    { name: 'validate-self-refactor', script: 'scripts/dist/validate-self-refactor.js' },
    {
        name: 'validate-self-multidimensional-audit',
        script: 'scripts/dist/validate-self-multidimensional-audit.js',
    },
    { name: 'validate-redundant-reads', script: 'scripts/dist/validate-redundant-reads.js' },
    { name: 'validate-diff-exemption', script: 'scripts/dist/validate-diff-exemption.js' },
    {
        name: 'validate-rule-dictionary-closure',
        script: 'scripts/dist/validate-rule-dictionary-closure.js',
    },
];

/** Ordered sequential suites combining daemon and self-audit lanes. */
export const SEQUENTIAL_SUITES: readonly SuiteEntry[] = [...DAEMON_SUITES, ...SELF_AUDIT_SUITES];
