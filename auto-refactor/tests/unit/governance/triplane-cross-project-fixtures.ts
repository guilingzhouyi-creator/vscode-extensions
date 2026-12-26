/**
 * Module: Unit Test Fixtures — Tri-Plane Cross-Project Governance Audit
 * File Path: tests/unit/governance/triplane-cross-project-fixtures.ts
 * Architecture Role: Supplies deterministic project profiles, telemetry DTOs, sample issues,
 *     metric records, and sandbox directory lifecycle helpers for
 *     `tests/unit/governance/triplane-cross-project.test.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `os`, `path`, `src/api`, `src/core/dynamic`,
 *     `src/core/scoring`, and `src/core/types`.
 * Responsibilities: Build non-wall-clock telemetry and issue fixtures across `auto-refactor`,
 *     `workspace-timing`, and `WebGames` without polluting repository `.praxis` state.
 * Exit Semantics & Design Rationale: Pure test fixtures with `os.tmpdir()` path-jailed cleanup.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import type { DynamicEvidenceDTO } from '../../../src/core/dynamic/dynamic-types';
import type { GovernanceProjectProfile } from '../../../src/core/scoring/fusion-scorer';
import type { FileMetric, Issue, Severity } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { createDefaultFallbackEvidence } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

/** Fixed timestamp replacing wall-clock `Date.now()` for deterministic test execution. */
export const FIXED_TELEMETRY_TIMESTAMP_MS = 1_700_000_000_000;

/** Cross-project audit descriptor pairing workspace root resolution with scan globs. */
export interface TriPlaneProjectSpec {
    id: 'auto-refactor' | 'workspace-timing' | 'WebGames';
    displayName: string;
    relativeRoot: string;
    includeGlobs: string[];
    sampleChangePath: string;
    profile: GovernanceProjectProfile;
}

/** Three workspace projects audited under the tri-plane governance model. */
export const TRIPLANE_PROJECTS: readonly TriPlaneProjectSpec[] = [
    {
        id: 'auto-refactor',
        displayName: 'auto-refactor (Node CLI Engine)',
        relativeRoot: '.',
        includeGlobs: ['src/api.ts', 'src/core/scoring/*.ts', 'src/core/evolution/*.ts'],
        sampleChangePath: 'src/core/runner.ts',
        profile: {
            stage: 'production',
            scale: 'large',
            domain: 'core_framework',
            riskTolerance: 'strict_zero_defect',
        },
    },
    {
        id: 'workspace-timing',
        displayName: 'workspace-timing (VS Code Ext)',
        relativeRoot: '../workspace-timing',
        includeGlobs: ['src/extension.ts', 'src/domain/**/*.ts'],
        sampleChangePath: 'src/core/runner.ts',
        profile: {
            stage: 'production',
            scale: 'medium',
            domain: 'business_app',
            riskTolerance: 'balanced',
        },
    },
    {
        id: 'WebGames',
        displayName: 'WebGames (Godot 4.7 Engine)',
        relativeRoot: '../WebGames',
        includeGlobs: [
            'backend/domains/contract_registry/**/*.gd',
            'backend/domains/currency_economy/**/*.gd',
        ],
        sampleChangePath: 'backend/domains/narrative/engine.gd',
        profile: {
            stage: 'production',
            scale: 'massive',
            domain: 'algorithm_lib',
            riskTolerance: 'strict_zero_defect',
        },
    },
];

/**
 * Build a deterministic `DynamicEvidenceDTO` matching the target workspace project profile.
 *
 * @param projectId - Project identifier (`auto-refactor`, `workspace-timing`, or `WebGames`).
 * @returns Populated `DynamicEvidenceDTO` using a fixed deterministic timestamp.
 */
export function buildProjectTelemetry(projectId: TriPlaneProjectSpec['id']): DynamicEvidenceDTO {
    const telemetry = createDefaultFallbackEvidence();
    telemetry.timestamp = FIXED_TELEMETRY_TIMESTAMP_MS;
    telemetry.environment = 'workspace_production_ci';

    if (projectId === 'auto-refactor') {
        telemetry.latency = { p50Ms: 0.25, p95Ms: 1.8, p99Ms: 3.5, budgetMs: 10.0 };
        telemetry.throughput = { opsPerSec: 4400, targetOpsPerSec: 2000 };
        telemetry.memory = {
            peakHeapBytes: 52 * 1024 * 1024,
            allocationRateBytesPerSec: 3 * 1024 * 1024,
            gcPauseCount: 3,
            gcTotalPauseMs: 8.5,
            detectedLeakBytes: 0,
        };
        telemetry.concurrency = {
            lockWaitCount: 0,
            totalLockWaitMs: 0,
            deadlockDetected: false,
            contentionRatio: 0.0,
        };
        telemetry.execution = {
            lineCoveragePct: 96.5,
            branchCoveragePct: 92.0,
            callCount: 44000,
            invocationsPerHour: 158400,
        };
        return telemetry;
    }

    if (projectId === 'workspace-timing') {
        telemetry.latency = { p50Ms: 1.2, p95Ms: 4.5, p99Ms: 8.2, budgetMs: 16.67 };
        telemetry.throughput = { opsPerSec: 650, targetOpsPerSec: 500 };
        telemetry.memory = {
            peakHeapBytes: 24 * 1024 * 1024,
            allocationRateBytesPerSec: 1 * 1024 * 1024,
            gcPauseCount: 1,
            gcTotalPauseMs: 3.2,
            detectedLeakBytes: 0,
        };
        telemetry.concurrency = {
            lockWaitCount: 0,
            totalLockWaitMs: 0,
            deadlockDetected: false,
            contentionRatio: 0.0,
        };
        telemetry.execution = {
            lineCoveragePct: 91.4,
            branchCoveragePct: 88.0,
            callCount: 12000,
            invocationsPerHour: 43200,
        };
        return telemetry;
    }

    telemetry.latency = { p50Ms: 0.8, p95Ms: 3.1, p99Ms: 6.5, budgetMs: 16.67 };
    telemetry.throughput = { opsPerSec: 1800, targetOpsPerSec: 1000 };
    telemetry.memory = {
        peakHeapBytes: 68 * 1024 * 1024,
        allocationRateBytesPerSec: 8 * 1024 * 1024,
        gcPauseCount: 4,
        gcTotalPauseMs: 11.0,
        detectedLeakBytes: 0,
    };
    telemetry.concurrency = {
        lockWaitCount: 1,
        totalLockWaitMs: 0.8,
        deadlockDetected: false,
        contentionRatio: 0.01,
    };
    telemetry.execution = {
        lineCoveragePct: 89.2,
        branchCoveragePct: 84.5,
        callCount: 64800,
        invocationsPerHour: 233280,
    };
    return telemetry;
}

/**
 * Construct a valid `Issue` record with populated location and empty detail payload.
 *
 * @param params - Rule, analyzer, severity, message, file, and line coordinates.
 * @returns Strictly typed `Issue` object.
 */
export function buildSampleIssue(params: {
    id: string;
    rule: string;
    analyzer: string;
    severity: Severity;
    message: string;
    file: string;
    line: number;
}): Issue {
    return {
        id: params.id,
        rule: params.rule,
        analyzer: params.analyzer,
        severity: params.severity,
        message: params.message,
        location: {
            file: params.file,
            start: { line: params.line, column: 0 },
            end: { line: params.line, column: 0 },
        },
        detail: {},
    };
}

/**
 * Build the representative sample issue used for cross-project static risk checks.
 *
 * @param projectId - Project identifier (`auto-refactor`, `workspace-timing`, or `WebGames`).
 * @returns Sample `Issue` tied to a realistic source path in that project.
 */
export function buildProjectSampleIssue(projectId: TriPlaneProjectSpec['id']): Issue {
    if (projectId === 'auto-refactor') {
        return buildSampleIssue({
            id: 'issue-ar-01',
            rule: 'SEC-RE-001',
            analyzer: 'security',
            severity: 'info',
            message: 'Representative static security heuristic finding',
            file: 'src/core/ast/parser.ts',
            line: 120,
        });
    }
    if (projectId === 'workspace-timing') {
        return buildSampleIssue({
            id: 'issue-wt-01',
            rule: 'CPX-CC-001',
            analyzer: 'complexity',
            severity: 'warning',
            message: 'Representative static complexity finding',
            file: 'src/domain/TimeAggregator.ts',
            line: 566,
        });
    }
    return buildSampleIssue({
        id: 'issue-wg-01',
        rule: 'PRF-MEM-001',
        analyzer: 'performance',
        severity: 'warning',
        message: 'Representative static allocation finding',
        file: 'backend/domains/contract_registry/entry.gd',
        line: 67,
    });
}

/**
 * Construct the synthetic 1000-line `FileMetric` used in Tier-3 debt isolation assertions.
 *
 * @returns Baseline `FileMetric` record for `large-core.ts`.
 */
export function buildLargeFileMetric(): FileMetric {
    return {
        file: 'large-core.ts',
        lines: 1000,
        nonBlankLines: 800,
        functions: 20,
        maxNestingDepth: 3,
        topLevelDeclarations: 10,
        exportedSymbols: 5,
    };
}

/**
 * Create a unique `os.tmpdir()` directory and register it for `afterAll` cleanup.
 *
 * @param registry - Mutable cleanup array owned by the test suite.
 * @param prefix - Directory name prefix under `os.tmpdir()`.
 * @returns Absolute path to the newly created scratch directory.
 */
export function createScratchSandboxDir(registry: string[], prefix: string): string {
    const createdDir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
    registry.push(createdDir);
    return createdDir;
}

/**
 * Safely delete registered scratch directories under `os.tmpdir()`.
 *
 * @param registry - List of directories created during test execution.
 */
export function cleanupScratchSandboxDirs(registry: readonly string[]): void {
    const scratchRoot = path.resolve(os.tmpdir());
    for (const dirPath of registry) {
        const resolved = path.resolve(dirPath);
        if (resolved.startsWith(scratchRoot)) {
            fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    }
}
