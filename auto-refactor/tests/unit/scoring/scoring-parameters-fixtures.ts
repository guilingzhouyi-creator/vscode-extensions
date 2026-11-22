/**
 * Module: Unit Test — Scoring Parameters Sandbox & Synthetic Fixture Helpers
 * File Path: tests/unit/scoring/scoring-parameters-fixtures.ts
 * Architecture Role: Provides isolated temporary sandbox lifecycle and synthetic file/issue
 *   builders consumed by `scoring-parameters.test.ts` so the main test suite stays compact and
 *   within per-file weighted ELOC differential ceilings.
 * Dependencies & Triggers: Imported solely by `tests/unit/scoring/scoring-parameters.test.ts`.
 * Responsibilities:
 *   1. Resolve workspace/auto-refactor roots for catalog closure checks.
 *   2. Create and path-jail-clean temporary sandboxes under `os.tmpdir()`.
 *   3. Construct synthetic `FileMetric`, deduction record, and `Issue` fixtures.
 * Exit Semantics & Design Rationale: Best-effort cleanup of temp sandboxes owned by this module.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
    ALL_QUALITY_DIMENSIONS,
    type QualityDimension,
} from '../../../src/core/scoring/scoringTypes';
import type { FileMetric, Issue } from '../../../src/core/types';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
export const AUTO_ROOT = path.resolve(TEST_DIR, '../../..');
export const WORKSPACE_ROOT = path.resolve(AUTO_ROOT, '..');
const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

/** Creates an isolated temporary sandbox under `os.tmpdir()` and tracks it for cleanup. */
export function createTempSandbox(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(SANDBOX_BASE, prefix));
    createdSandboxes.push(dir);
    return dir;
}

/** Removes all sandboxes allocated by `createTempSandbox` inside `SANDBOX_BASE`. */
export function cleanupSandboxes(): void {
    for (const dir of createdSandboxes) {
        if (!fs.existsSync(dir)) continue;
        const resolved = fs.realpathSync(dir);
        if (!resolved.startsWith(`${SANDBOX_BASE}${path.sep}`)) continue;
        try {
            fs.rmSync(resolved, { recursive: true, force: true });
        } catch {
            // Best-effort cleanup for transient Windows file handles.
        }
    }
    createdSandboxes.length = 0;
}

/** Builds a complete `QualityDimension -> number` map seeded from partial overrides. */
export function deductionsOf(
    points: Partial<Record<QualityDimension, number>>,
): Record<QualityDimension, number> {
    const record = {} as Record<QualityDimension, number>;
    for (const dim of ALL_QUALITY_DIMENSIONS) {
        record[dim] = points[dim] ?? 0;
    }
    return record;
}

/** Builds a synthetic `FileMetric` entry of the requested line count. */
export function makeSyntheticFile(lines: number): FileMetric {
    const body: string[] = [];
    for (let i = 0; i < lines; i++) {
        body.push(`export const value${i} = ${i};`);
    }
    return {
        file: 'src/core/logic.ts',
        lines,
        characters: lines * 30,
        nonBlankLines: lines,
        content: body.join('\n'),
    } as unknown as FileMetric;
}

/** Builds `count` synthetic `Issue` entries for autonomy scoring invariants. */
export function makeSyntheticIssues(
    count: number,
    rule: string,
    analyzer: string,
    severity: Issue['severity'],
    message: string,
): Issue[] {
    const issues: Issue[] = [];
    for (let i = 0; i < count; i++) {
        issues.push({
            id: `${analyzer}:${rule}:src/core/logic.ts:${i}`,
            analyzer,
            rule,
            severity,
            message,
            detail: {},
            location: {
                file: 'src/core/logic.ts',
                start: { line: i + 1, column: 1 },
                end: { line: i + 1, column: 80 },
            },
        });
    }
    return issues;
}
