/**
 * Module: Unit Test — Baseline Freeze & AuditSnapshot Verification
 * File Path: tests/unit/governance/baseline-freeze.test.ts
 * Architecture Role: Validates the immutable AuditSnapshot (E, R, C, L, S) quintuple,
 *   verifies the read-only production baseline at reports/baseline-v0.3.0.json,
 *   and asserts isolated sandbox freeze/reload roundtrip and fail-closed tamper checks.
 * Dependencies & Triggers: Consumes vitest and src/api snapshot/registry exports;
 *   executed via `vitest run` or `npm run validate-baseline`.
 * Responsibilities: Assert snapshot structure, rules digest reproducibility, filesystem
 *   freeze/reload roundtrip in temp sandbox, and tampered snapshot rejection.
 * Exit Semantics & Design Rationale: Read-only against repo baselines; isolates temporary
 *   writes under `os.tmpdir()` cleaned up unconditionally in `afterAll`.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import {
    CURRENT_ADAPTER_VERSION,
    CURRENT_CONFIG_VERSION,
    CURRENT_ENGINE_VERSION,
    CURRENT_RULE_VERSION,
    CURRENT_SCORING_VERSION,
    RULE_REGISTRY,
    createAuditSnapshot,
    freezeBaselineToFile,
    loadFrozenBaseline,
    verifyAuditSnapshot,
} from '../../../src/api';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(TEST_DIR, '../../..');
const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

const MIN_BASELINE_RULE_COUNT = Math.floor(RULE_REGISTRY.length * 0.75);

afterAll(() => {
    for (const dir of createdSandboxes) {
        if (!fs.existsSync(dir)) {
            continue;
        }
        const resolved = fs.realpathSync(dir);
        if (!resolved.startsWith(`${SANDBOX_BASE}${path.sep}`)) {
            continue;
        }
        try {
            fs.rmSync(resolved, { recursive: true, force: true });
        } catch {
            // Best-effort cleanup for transient Windows file handles.
        }
    }
});

describe('Baseline Freeze & AuditSnapshot Verification', () => {
    it('captures the (E, R, C, L, S) version quintuple, rule locks, and digests', () => {
        const snapshot = createAuditSnapshot();

        expect(snapshot.snapshotId.startsWith('snapshot-v')).toBe(true);
        expect(snapshot.timestamp).toBeTruthy();

        expect(snapshot.versions.engineVersion).toBe(CURRENT_ENGINE_VERSION);
        expect(snapshot.versions.ruleVersion).toBe(CURRENT_RULE_VERSION);
        expect(snapshot.versions.configVersion).toBe(CURRENT_CONFIG_VERSION);
        expect(snapshot.versions.languageAdapterVersion).toBe(CURRENT_ADAPTER_VERSION);
        expect(snapshot.versions.scoringVersion).toBe(CURRENT_SCORING_VERSION);

        expect(snapshot.registeredRuleIds).toHaveLength(RULE_REGISTRY.length);
        expect(snapshot.registeredRuleIds.length).toBeGreaterThanOrEqual(MIN_BASELINE_RULE_COUNT);

        const registeredRuleSet = new Set(RULE_REGISTRY.map((rule) => rule.id));
        for (const baseId of snapshot.registeredRuleIds) {
            expect(registeredRuleSet.has(baseId)).toBe(true);
        }

        expect(snapshot.rulesDigest).toHaveLength(64);
        expect(snapshot.configDigest).toHaveLength(64);

        const supportedLangs = new Set(snapshot.supportedLanguages);
        for (const lang of ['typescript', 'javascript', 'python', 'rust', 'gdscript']) {
            expect(supportedLangs.has(lang)).toBe(true);
        }

        const checkResult = verifyAuditSnapshot(snapshot);
        expect(checkResult.valid).toBe(true);
        expect(checkResult.errors).toEqual([]);
    });

    it('verifies the production baseline read-only and roundtrips sandbox freeze/reload', () => {
        const targetReportPath = path.join(REPO_ROOT, 'reports', 'baseline-v0.3.0.json');
        expect(fs.existsSync(targetReportPath)).toBe(true);

        const existingBaseline = loadFrozenBaseline(targetReportPath);
        expect(existingBaseline).not.toBeNull();

        const baselineCheck = verifyAuditSnapshot(existingBaseline!, { allowDrift: true });
        expect(baselineCheck.valid).toBe(true);
        expect(existingBaseline!.baselineMetrics.compositeScore).toBeGreaterThan(90);
        expect(existingBaseline!.baselineMetrics.ruleCount).toBeGreaterThanOrEqual(
            MIN_BASELINE_RULE_COUNT,
        );

        const sandboxDir = fs.mkdtempSync(path.join(SANDBOX_BASE, 'ar-baseline-freeze-'));
        createdSandboxes.push(sandboxDir);
        const tempTestPath = path.join(sandboxDir, 'frozen-baseline.json');

        const testMetrics = {
            compositeScore: existingBaseline!.baselineMetrics.compositeScore,
            ruleCount: RULE_REGISTRY.length,
            suppressedCount: existingBaseline!.baselineMetrics.suppressedCount,
            blockingErrorCount: 0,
            blockingWarningCount: existingBaseline!.baselineMetrics.blockingWarningCount,
            testSuiteLatencySec: 7.5,
            incrementalBuildLatencySec: 2.1,
        };

        const frozen = freezeBaselineToFile(tempTestPath, testMetrics);
        expect(fs.existsSync(tempTestPath)).toBe(true);

        const reloaded = loadFrozenBaseline(tempTestPath);
        expect(reloaded).not.toBeNull();
        expect(reloaded!.snapshotId).toBe(frozen.snapshotId);
        expect(reloaded!.rulesDigest).toBe(frozen.rulesDigest);
        expect(reloaded!.baselineMetrics.compositeScore).toBe(testMetrics.compositeScore);
        expect(reloaded!.baselineMetrics.testSuiteLatencySec).toBe(testMetrics.testSuiteLatencySec);
        expect(reloaded!.baselineMetrics.incrementalBuildLatencySec).toBe(
            testMetrics.incrementalBuildLatencySec,
        );
    });

    it('rejects snapshots with a tampered rulesDigest (fail-closed)', () => {
        const snapshot = createAuditSnapshot();
        const tampered = {
            ...snapshot,
            rulesDigest: '0'.repeat(64),
        };

        const tamperedCheck = verifyAuditSnapshot(tampered);
        expect(tamperedCheck.valid).toBe(false);
        expect(tamperedCheck.errors.length).toBeGreaterThan(0);
    });
});
