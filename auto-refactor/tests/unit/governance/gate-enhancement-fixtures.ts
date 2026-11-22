/**
 * Module: Unit Test Fixtures — Gate Architecture Enhancement & Composite Scoring
 * File Path: tests/unit/governance/gate-enhancement-fixtures.ts
 * Architecture Role: Supplies deterministic `AuditIndexEntry`, `Issue`, `ElocCounters`,
 *     `TrajectoryQualityMetrics`, and temporary hardened gate-script fixtures for
 *     `tests/unit/governance/gate-architecture-enhancement.test.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `os`, and `path` plus `src/core` type contracts.
 * Responsibilities: Build deterministic index entries without `Date.now()`, create/harden
 *     gate infrastructure sandboxes, and clean up temporary folders safely.
 * Exit Semantics & Design Rationale: Pure test fixtures with `os.tmpdir()` path-jailed cleanup.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import type {
    AuditIndexEntry,
    FileAuditType,
    LanguageKind,
} from '../../../src/core/preflight/audit-index';
import type { FineGrainedFileRole } from '../../../src/core/intelligence/file-role-inference';
import type {
    ElocCounters,
    TrajectoryQualityMetrics,
} from '../../../src/core/trajectory/eloc-types';
import type { Issue, Severity } from '../../../src/core/types';
import type { QualityDimension } from '../../../src/core/scoring/scoringTypes';

const FIXED_INDEX_TIMESTAMP_MS = 1_700_000_000_000;

/**
 * Construct a deterministic `AuditIndexEntry` fixture for sparse-activation tests.
 *
 * @param options - Target file metadata overrides (path, audit type, role, language, ELOC, risk).
 * @returns Populated `AuditIndexEntry` without wall-clock `Date.now()` dependence.
 */
export function buildAuditIndexEntry(options: {
    filePath: string;
    type: FileAuditType;
    role: FineGrainedFileRole;
    lang: LanguageKind;
    physicalLines: number;
    nonBlankLines: number;
    estimatedEloc: number;
    fanIn: number;
    fanOut: number;
    inherentRisk: number;
}): AuditIndexEntry {
    return {
        filePath: options.filePath,
        type: options.type,
        role: options.role,
        lang: options.lang,
        eloc: {
            physicalLines: options.physicalLines,
            nonBlankLines: options.nonBlankLines,
            estimatedEloc: options.estimatedEloc,
        },
        deps: { imports: [], exports: [], fanIn: options.fanIn, fanOut: options.fanOut },
        risk: {
            inherentRisk: options.inherentRisk,
            isHighFanIn: false,
            isSecuritySensitive: false,
            isTerminologySensitive: false,
            historicalDefectDensity: 0,
        },
        history: { recentFindingCount: 0, recentRuleIds: [] },
        indexedAt: FIXED_INDEX_TIMESTAMP_MS,
    };
}

/**
 * Create an unhardened temporary gate infrastructure directory missing extended contracts.
 *
 * @param registry - Mutable cleanup list collecting the created directory path.
 * @returns Absolute path to the temporary repository root.
 */
export function createUnhardenedGateWorkspace(registry: string[]): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'gate-enhancement-extended-rules-'));
    registry.push(dir);
    fs.mkdirSync(path.join(dir, '.githooks'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'scripts', 'ps1'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'scripts', 'sh'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'scripts', 'common'), { recursive: true });
    fs.mkdirSync(path.join(dir, '.github', 'workflows'), { recursive: true });

    fs.writeFileSync(path.join(dir, '.github', 'workflows', 'ci.yml'), 'name: CI\n');
    fs.writeFileSync(path.join(dir, '.githooks', 'pre-commit'), '#!/bin/sh\nexec pwsh "$@"\n');
    fs.writeFileSync(path.join(dir, '.githooks', 'commit-msg'), '#!/bin/sh\nexec pwsh "$@"\n');
    fs.writeFileSync(path.join(dir, '.githooks', 'pre-push'), '#!/bin/sh\nexec pwsh "$@"\n');

    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'pre-commit-gate.ps1'),
        "$ErrorActionPreference = 'Stop'\n# 0-byte check\n",
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'commit-msg-gate.ps1'),
        "$ErrorActionPreference = 'Stop'\n# commit-msg\n",
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'pre-push-gate.ps1'),
        "$ErrorActionPreference = 'Stop'\n# pre-push\n",
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'sh', 'pre-commit-gate.sh'),
        'set -euo pipefail\n# 0-byte check\n',
    );
    return dir;
}

/**
 * Apply hardened gate contracts (forbidden-terms dict, slice guard, facade check,
 * and interactive redirection guard) into `dir`.
 *
 * @param dir - Sandbox root created by `createUnhardenedGateWorkspace`.
 * @returns Nothing.
 */
export function applyHardenedGateWorkspace(dir: string): void {
    fs.writeFileSync(
        path.join(dir, 'scripts', 'common', 'commit-msg-forbidden-terms.json'),
        JSON.stringify({
            patterns: [{ regex: '临时改动', reason: 'temporary phrasing' }],
            asciiPatterns: [{ regex: 'tone down', reason: 'meta-narrative slogan' }],
        }),
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'commit-msg-gate.ps1'),
        "$ErrorActionPreference = 'Stop'\n# commit-msg-forbidden-terms.json wired\nnode validate-commit-msg-style.js\n",
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'pre-commit-gate.ps1'),
        "$ErrorActionPreference = 'Stop'\n# 0-byte check\nnode validate-staged-slice.js\n",
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'pre-push-gate.ps1'),
        "$ErrorActionPreference = 'Stop'\n# facade-discipline check\nnode validate-facade.js\n",
    );
    fs.writeFileSync(
        path.join(dir, 'scripts', 'ps1', 'interactive-gate.ps1'),
        '$ErrorActionPreference = \'Stop\'\nif ([Environment]::UserInteractive -and -not [Console]::IsOutputRedirected) { Read-Host "Prompt" }\n',
    );
}

/**
 * Create a minimal valid `Issue` object for debt-tier classification assertions.
 *
 * @param rule - Canonical rule identifier.
 * @param analyzer - Analyzer identifier.
 * @param severity - Issue severity level.
 * @param message - Short diagnostic message.
 * @returns Complete `Issue` payload.
 */
export function makeClassificationIssue(
    rule: string,
    analyzer: string,
    severity: Severity,
    message: string,
): Issue {
    return {
        id: `${analyzer}:${rule}:probe.ts:1`,
        analyzer,
        rule,
        severity,
        message,
        location: {
            file: 'probe.ts',
            start: { line: 1, column: 1 },
            end: { line: 1, column: 10 },
        },
        detail: {},
    };
}

/**
 * Build deterministic `ElocCounters` for composite quality gate assertions.
 *
 * @param processed - Processed ELOC total.
 * @param semantic - Semantic ELOC total.
 * @param changed - Physical changed ELOC total.
 * @returns Complete `ElocCounters` payload.
 */
export function makeElocCounters(
    processed: number,
    semantic: number,
    changed: number,
): ElocCounters {
    return {
        processed,
        unique: processed,
        changed,
        semantic,
        relocated: 0,
        cosmetic: Math.max(0, changed - semantic),
        boilerplate: 0,
        added: semantic,
        deleted: 0,
        modified: 0,
    };
}

/**
 * Build deterministic `TrajectoryQualityMetrics` for composite quality gate assertions.
 *
 * @param overrides - Core score, QED, and gaming-penalty values for the scenario.
 * @returns Complete `TrajectoryQualityMetrics` payload.
 */
export function makeTrajectoryMetrics(overrides: {
    qed: number;
    deltaQSemantic: number;
    reviewYield: number;
    gamingPenalty: number;
    beforeScore: number;
    afterScore: number;
}): TrajectoryQualityMetrics {
    return {
        qed: overrides.qed,
        reviewYield: overrides.reviewYield,
        regressionDensity: 0,
        deltaQSemantic: overrides.deltaQSemantic,
        beforeScore: overrides.beforeScore,
        afterScore: overrides.afterScore,
        scoreVector: Array.from({ length: 10 }, () => overrides.afterScore),
        dimensionDeltas: {},
        debtDelta: {
            addedDebtPoints: 0,
            resolvedDebtPoints: 5,
            netDebtCleared: 5,
            regressionFindingsCount: 0,
            regressionFindingIds: [],
        },
        gamingPenalty: overrides.gamingPenalty,
    };
}

/**
 * Construct a complete 10-dimension score record initialized uniformly to `score`.
 *
 * @param score - Uniform index score applied across every quality dimension.
 * @returns Exhaustive `Record<QualityDimension, number>` mapping.
 */
export function makeUniformDimensionScores(score: number): Record<QualityDimension, number> {
    return {
        architectureConsistency: score,
        semanticPurity: score,
        codeSecurity: score,
        performanceEfficiency: score,
        standardization: score,
        modernity: score,
        maintainability: score,
        commentQuality: score,
        duplication: score,
        techDebtRisk: score,
    };
}
