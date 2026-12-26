/**
 * Module: Unit Tests — Tensor Partitioning & All-Reduce Suite
 * File Path: tests/unit/core/tensor-partitions.test.ts
 * Architecture Role: Integration and correctness verification suite for multi-dimensional
 *   `TensorPartitioner` and All-Reduce `SemanticConvergenceEngine` via `dist/api`.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` exports (`TensorPartitioner`,
 *   `SemanticConvergenceEngine`, `DEFAULT_TENSOR_RULE_FAMILIES`).
 * Responsibilities:
 *   1. Assert 3D tensor grid partitioning across Data, Rule, and Dependency Depth dimensions;
 *   2. Assert topological depth stratification for imported vs importer files;
 *   3. Assert All-Reduce issue deduplication and deterministic position sorting;
 *   4. Assert cross-partition circular dependency loop and symbol collision detection.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory assertions against built runtime.
 */

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { SemanticDelta } from '../../../src/core/scheduler/semantic-convergence';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { TensorPartitioner, SemanticConvergenceEngine, DEFAULT_TENSOR_RULE_FAMILIES } =
    requireFromHere('../../../dist/api') as typeof import('../../../src/api');

describe('Tensor Partitioning & All-Reduce Convergence', () => {
    it('partitions workload in 3D across data domains, rule families, and dependency depth', () => {
        const partitioner = new TensorPartitioner(10);
        const files = [
            'src/core/models/user.ts',
            'src/core/models/account.ts',
            'src/core/services/user-service.ts',
            'src/core/controllers/user-controller.ts',
            'src/utils/string-helper.ts',
        ];
        const edges: [string, string][] = [
            ['src/core/controllers/user-controller.ts', 'src/core/services/user-service.ts'],
            ['src/core/services/user-service.ts', 'src/core/models/user.ts'],
        ];

        const plan = partitioner.partition(files, edges);
        expect(plan.totalCells).toBeGreaterThan(0);
        expect(plan.dataDimensionSize).toBeGreaterThanOrEqual(2);
        expect(plan.ruleDimensionSize).toBe(Object.keys(DEFAULT_TENSOR_RULE_FAMILIES).length);
        expect(plan.maxDependencyDepth).toBeGreaterThanOrEqual(2);

        const modelCell = plan.cells.find((cell) =>
            cell.dataFiles.includes('src/core/models/user.ts'),
        );
        expect(modelCell).toBeDefined();
        expect(modelCell?.dependencyDepth).toBe(0);

        const serviceCell = plan.cells.find((cell) =>
            cell.dataFiles.includes('src/core/services/user-service.ts'),
        );
        expect(serviceCell).toBeDefined();
        expect(serviceCell?.dependencyDepth).toBe(1);

        const ctrlCell = plan.cells.find((cell) =>
            cell.dataFiles.includes('src/core/controllers/user-controller.ts'),
        );
        expect(ctrlCell).toBeDefined();
        expect(ctrlCell?.dependencyDepth).toBe(2);
    });

    it('deduplicates overlapping All-Reduce issues and enforces deterministic ordering', () => {
        const engine = new SemanticConvergenceEngine();
        const sharedIssue: Issue = {
            id: 'security:SEC-001:src/core/service.ts:42',
            analyzer: 'security',
            rule: 'SEC-001',
            severity: 'error',
            message: 'Hardcoded secret detected',
            location: {
                file: 'src/core/service.ts',
                start: { line: 42, column: 5 },
                end: { line: 42, column: 20 },
            },
            detail: {},
        };

        const delta1: SemanticDelta = {
            partitionId: 'cell-1',
            issues: [
                sharedIssue,
                {
                    id: 'naming:NAM-001:src/core/util.ts:10',
                    analyzer: 'naming',
                    rule: 'NAM-001',
                    severity: 'warning',
                    message: 'Identifier should be camelCase',
                    location: {
                        file: 'src/core/util.ts',
                        start: { line: 10, column: 1 },
                        end: { line: 10, column: 15 },
                    },
                    detail: {},
                },
            ],
            executionTimeMs: 15,
        };

        const delta2: SemanticDelta = {
            partitionId: 'cell-2',
            issues: [
                { ...sharedIssue },
                {
                    id: 'comments:CMT-001:src/core/service.ts:12',
                    analyzer: 'comments',
                    rule: 'CMT-001',
                    severity: 'info',
                    message: 'Missing function JSDoc',
                    location: {
                        file: 'src/core/service.ts',
                        start: { line: 12, column: 1 },
                        end: { line: 12, column: 25 },
                    },
                    detail: {},
                },
            ],
            executionTimeMs: 25,
        };

        engine.ingestDelta(delta1);
        engine.ingestDelta(delta2);

        const converged = engine.converge();
        expect(converged.issuesCount).toBe(converged.issues.length);
        expect(converged.issues).toHaveLength(3);
        expect(converged.convergedPartitionsCount).toBe(2);
        expect(converged.totalExecutionTimeMs).toBe(40);
        expect(converged.issuesBySeverity.error).toBe(1);
        expect(converged.issuesBySeverity.warning).toBe(1);
        expect(converged.issuesBySeverity.info).toBe(1);

        expect(converged.issues[0].rule).toBe('CMT-001');
        expect(converged.issues[1].rule).toBe('SEC-001');
        expect(converged.issues[2].rule).toBe('NAM-001');
    });

    it('detects cross-partition circular dependencies and exported symbol conflicts', () => {
        const engine = new SemanticConvergenceEngine();
        const deltaA: SemanticDelta = {
            partitionId: 'cell-a',
            issues: [],
            exportedSymbols: {
                'src/domain/a.ts': ['UserConfig', 'parseUser'],
            },
            dependencies: [['src/domain/a.ts', 'src/domain/b.ts']],
            executionTimeMs: 10,
        };
        const deltaB: SemanticDelta = {
            partitionId: 'cell-b',
            issues: [],
            exportedSymbols: {
                'src/domain/b.ts': ['UserConfig', 'validateUser'],
            },
            dependencies: [['src/domain/b.ts', 'src/domain/a.ts']],
            executionTimeMs: 12,
        };

        engine.ingestDelta(deltaA);
        engine.ingestDelta(deltaB);

        const converged = engine.converge();
        expect(converged.circularDependencies.length).toBeGreaterThanOrEqual(1);
        const cycle = converged.circularDependencies[0];
        expect(cycle).toContain('src/domain/a.ts');
        expect(cycle).toContain('src/domain/b.ts');

        expect(converged.symbolConflicts).toHaveLength(1);
        expect(converged.symbolConflicts[0].symbol).toBe('UserConfig');
        expect(converged.symbolConflicts[0].definedIn).toEqual([
            'src/domain/a.ts',
            'src/domain/b.ts',
        ]);
    });
});
