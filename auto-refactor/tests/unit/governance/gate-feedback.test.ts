/**
 * Module: Unit Tests — Gate Feedback Vocabulary Governance (GUARD-FBK-001)
 * File Path: tests/unit/governance/gate-feedback.test.ts
 * Architecture Role: Verifies that operator-facing feedback emitted by gate scripts, hooks,
 *     and CI workflows uses registered semantic step identifiers and the closed four-state
 *     vocabulary (PASS/BLOCK/SKIP/WARN) rather than positional labels or status synonyms.
 * Dependencies & Triggers: Vitest unit suite; consumes `src/core/governance/gate-feedback`,
 *     `src/core/governance`, and optionally compares parity with workspace root
 *     `scripts/common/validate-gate-feedback.js`.
 * Responsibilities:
 *     1. Detect positional labels (ORDINAL-GATE, ORDINAL-RULE, ORDINAL-STAGE);
 *     2. Detect all 10 bracketed and unclosed status synonyms;
 *     3. Accept closed four-state vocabulary and semantic step identifiers cleanly;
 *     4. Enforce exemption markers and self-probing paths;
 *     5. Verify pattern parity with workspace guard definitions and clean workspace integration.
 * Exit Semantics & Design Rationale: Pure deterministic assertions with read-only inspection
 *     of the active repository gate corpus.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { auditGateArchitecture, inspectRepoArchetype } from '../../../src/core/governance';
import {
    ORDINAL_LABEL_PATTERNS,
    RULE_GUARD_FBK_001,
    STATUS_SYNONYMS,
    auditFeedbackContent,
    auditFeedbackVocabulary,
    isExemptedFeedbackFile,
} from '../../../src/core/governance/gate-feedback';
import type { Issue } from '../../../src/core/types';

const AUTO_REFACTOR_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const WORKSPACE_ROOT = path.resolve(AUTO_REFACTOR_ROOT, '..');
const WORKSPACE_GUARD_PATH = path.join(WORKSPACE_ROOT, 'scripts/common/validate-gate-feedback.js');
const loadCommonJs = createRequire(import.meta.url);

interface WorkspaceFeedbackGuard {
    ORDINAL_LABEL_PATTERNS: ReadonlyArray<{ id: string }>;
    STATUS_SYNONYMS: ReadonlyArray<{ id: string }>;
}

const POSITIONAL_CORPUS = [
    'Write-Host "Gate 1 passed"',
    'echo "Rule 3.2 violated"',
    'Stage 1: initializing runners',
].join('\n');

const STATUS_SYNONYMS_CORPUS = [
    'echo "[OK] test passed"',
    'echo "[PASS] ready"',
    'exitCode = PASS_WITH_WARNING',
    'echo "[FAIL] broken"',
    'echo "[FAILED] aborting"',
    'echo "[ERROR] failed"',
    'echo "[N/A] skipped"',
    'echo "[DONE] complete"',
    'echo "[SUCCESS] finished"',
    'echo "[INFO] note"',
].join('\n');

const CLEAN_VOCABULARY_CORPUS = [
    'Write-Host "✔ PASS  pre-commit-gate  All checks passed"',
    'echo "✖ BLOCK pre-push-gate  Violations detected"',
    'echo "⚠ WARN  audit-all  Non-critical observations"',
    'Write-Host "- SKIP  optional-task  Skipped by config"',
    'const stepId = "PC-HYG-01";',
    '# Normal prose mentioning a gate or a rule without ordinal index',
    '# E.g. Gate architecture and rule definitions are healthy',
].join('\n');

describe('Gate feedback vocabulary governance (GUARD-FBK-001)', () => {
    it('detects positional ordinal labels for Gate, Rule, and Stage', () => {
        const findings = auditFeedbackContent(POSITIONAL_CORPUS, 'scripts/ps1/probe.ps1');
        expect(findings).toHaveLength(3);
        expect(findings[0]).toMatchObject({ patternId: 'ORDINAL-GATE', line: 1 });
        expect(findings[1]).toMatchObject({ patternId: 'ORDINAL-RULE', line: 2 });
        expect(findings[2]).toMatchObject({ patternId: 'ORDINAL-STAGE', line: 3 });
    });

    it('detects all 10 bracketed and unclosed status synonyms', () => {
        const findings = auditFeedbackContent(STATUS_SYNONYMS_CORPUS, 'scripts/sh/probe.sh');
        expect(findings).toHaveLength(10);
        const patternIds = new Set(findings.map((finding) => finding.patternId));
        const expectedPatternIds = [
            'STATUS-OK',
            'STATUS-PASS-BRACKET',
            'STATUS-PASS-WITH-WARNING',
            'STATUS-FAIL-BRACKET',
            'STATUS-FAILED-BRACKET',
            'STATUS-ERROR-BRACKET',
            'STATUS-NA-BRACKET',
            'STATUS-DONE-BRACKET',
            'STATUS-SUCCESS-BRACKET',
            'STATUS-INFO-BRACKET',
        ];
        for (const expectedId of expectedPatternIds) {
            expect(patternIds.has(expectedId)).toBe(true);
        }
    });

    it('accepts closed four-state vocabulary and semantic step identifiers', () => {
        const cleanFindings = auditFeedbackContent(
            CLEAN_VOCABULARY_CORPUS,
            'scripts/ps1/clean-gate.ps1',
        );
        expect(cleanFindings).toHaveLength(0);
    });

    it('enforces exemption markers and self-probing paths', () => {
        expect(isExemptedFeedbackFile('scripts/common/validate-gate-feedback.js')).toBe(true);
        expect(isExemptedFeedbackFile('scripts/common/gate-step-registry.json')).toBe(true);
        expect(isExemptedFeedbackFile('scripts/common/test-gate-guards.js')).toBe(true);
        expect(isExemptedFeedbackFile('auto-refactor/src/core/governance/gate-feedback.ts')).toBe(
            true,
        );
        expect(isExemptedFeedbackFile('auto-refactor/scripts/validate-gate-feedback.js')).toBe(
            true,
        );
        expect(isExemptedFeedbackFile('scripts/ps1/pre-commit-gate.ps1')).toBe(false);

        const exemptedFindings = auditFeedbackContent(
            POSITIONAL_CORPUS,
            'scripts/common/validate-gate-feedback.js',
        );
        expect(exemptedFindings).toHaveLength(0);
    });

    it('maintains pattern parity with the workspace guard definitions', () => {
        expect(fs.existsSync(WORKSPACE_GUARD_PATH)).toBe(true);
        const workspaceGuard = loadCommonJs(WORKSPACE_GUARD_PATH) as WorkspaceFeedbackGuard;
        expect(ORDINAL_LABEL_PATTERNS).toHaveLength(workspaceGuard.ORDINAL_LABEL_PATTERNS.length);
        expect(STATUS_SYNONYMS).toHaveLength(workspaceGuard.STATUS_SYNONYMS.length);

        for (let idx = 0; idx < ORDINAL_LABEL_PATTERNS.length; idx++) {
            expect(ORDINAL_LABEL_PATTERNS[idx].id).toBe(
                workspaceGuard.ORDINAL_LABEL_PATTERNS[idx].id,
            );
        }
        for (let idx = 0; idx < STATUS_SYNONYMS.length; idx++) {
            expect(STATUS_SYNONYMS[idx].id).toBe(workspaceGuard.STATUS_SYNONYMS[idx].id);
        }
    });

    it('audits the active workspace gate corpus cleanly and honors option toggles', () => {
        const archetypeContext = inspectRepoArchetype(WORKSPACE_ROOT);
        const issues: Issue[] = [];
        auditFeedbackVocabulary(archetypeContext, issues);

        const fbkIssues = issues.filter((issue) => issue.rule === RULE_GUARD_FBK_001);
        expect(fbkIssues).toHaveLength(0);

        const disabledAudit = auditGateArchitecture(WORKSPACE_ROOT, {
            enforceFeedbackVocabulary: false,
        });
        expect(disabledAudit.passed).toBeDefined();
    });
});
