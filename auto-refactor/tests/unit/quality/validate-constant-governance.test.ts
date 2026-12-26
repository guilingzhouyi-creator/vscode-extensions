/**
 * Module: Unit Test — Constant Semantic Governance & Position Tracking
 * File Path: tests/unit/quality/validate-constant-governance.test.ts
 * Architecture Role: Unit suite verifying constant semantic identity, cross-line relocation,
 *   anti-gaming debouncing, layout/scope guards, clustering, domain naming, and anti-drift.
 * Dependencies & Triggers: Consumes vitest and core constant/scoring/governance modules;
 *   executed via `vitest run` or `test-parallel` filter `validate-constant-governance`.
 * Responsibilities: Assert all 9 constant governance and position tracking invariants.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    extractEmbeddedTestLineRanges,
    isInsideEmbeddedTestZone,
} from '../../../src/analyzers/constants-literal-helper';
import { detectConstantDrift } from '../../../src/core/architecture/constant-drift-guard';
import { isAlreadyInConstantLibrary } from '../../../src/core/architecture/constant-library-auditor';
import { arbitrateConstantOwnership } from '../../../src/core/architecture/constant-ownership-arbiter';
import { NodeKind } from '../../../src/core/ast/multilang';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { getDefaultConfig } from '../../../src/core/config/config';
import {
    analyzeConstantTransitions,
    extractConstantEntities,
} from '../../../src/core/diff/constant-relocation-detector';
import type { LiteralRecord } from '../../../src/core/diff/incremental-state';
import { checkConstantLayoutAndScope } from '../../../src/core/governance/constant-layout-guard';
import { resolveLanguageProfile } from '../../../src/core/governance/language-profiles';
import {
    findUnregisteredRuleDrift,
    isRegisteredWorkspaceRule,
    isTerminalStatusBadge,
} from '../../../src/core/governance/rule-catalog-ssot';
import { RuleCatalogIntegrityRule } from '../../../src/core/governance/rules/standardization';
import { generateSemanticConstantName } from '../../../src/core/governance/semantic-naming-engine';
import type { RuleEvaluationContext } from '../../../src/core/governance/types';
import {
    compareSemanticEquality,
    computeConstantFingerprint,
    normalizeLiteralValue,
} from '../../../src/core/intelligence/constant-identity';
import { scanNearLiteralClusters } from '../../../src/core/intelligence/near-literal-cluster';
import { detectDiffScoreGaming } from '../../../src/core/scoring/anti-gaming';
import { evaluatePatchQuality } from '../../../src/core/scoring/patch-quality';
import type { AnalyzerContext } from '../../../src/core/types';

function createRustRuleContext(filePath: string, content: string): RuleEvaluationContext {
    const lines = content.split(/\r?\n/);
    const rootNode = { kind: NodeKind.SourceFile, children: [] };
    const analyzerCtx: AnalyzerContext = {
        filePath,
        content,
        root: rootNode,
        adapter: new OxcAdapter(),
        config: getDefaultConfig(process.cwd()),
        options: {},
    };
    return {
        node: rootNode,
        ctx: analyzerCtx,
        depth: 0,
        className: null,
        binding: null,
        capabilities: resolveLanguageProfile(filePath),
        filePath,
        content,
        lines,
        masked: lines,
    };
}

describe('Constant Semantic Governance & Position Tracking Suite', () => {
    it('computes deterministic semantic fingerprints and normalizes string quotes', () => {
        const fp1 = computeConstantFingerprint({
            value: '5000',
            isNumeric: true,
            semanticKind: 'time-ms',
        });
        const fp2 = computeConstantFingerprint({
            value: '5000',
            isNumeric: true,
            semanticKind: 'time-ms',
        });
        const fp3 = computeConstantFingerprint({
            value: '3000',
            isNumeric: true,
            semanticKind: 'time-ms',
        });

        expect(fp1.semanticHash).toBe(fp2.semanticHash);
        expect(fp1.semanticHash).not.toBe(fp3.semanticHash);
        expect(compareSemanticEquality(fp1, fp2)).toBe(true);
        expect(compareSemanticEquality(fp1, fp3)).toBe(false);

        expect(normalizeLiteralValue("'hello'", false)).toBe('hello');
        expect(normalizeLiteralValue('"hello"', false)).toBe('hello');
        expect(normalizeLiteralValue('`hello`', false)).toBe('hello');
    });

    it('detects pure constant relocation without false insert/delete or mutation', () => {
        const beforeCode = `
import { foo } from './foo';

const RETRY_LIMIT = 3;
const TIMEOUT_MS = 5000;

function execute() {
    return run(TIMEOUT_MS, RETRY_LIMIT);
}
`;

        const afterRelocated = `
import { foo } from './foo';

const RETRY_LIMIT = 3;

function execute() {
    return run(TIMEOUT_MS, RETRY_LIMIT);
}

const TIMEOUT_MS = 5000;
`;

        const beforeEntities = extractConstantEntities(beforeCode, 'test.ts');
        const afterEntities = extractConstantEntities(afterRelocated, 'test.ts');
        const result = analyzeConstantTransitions(beforeEntities, afterEntities);

        expect(result.relocatedCount).toBe(1);
        expect(result.unchangedCount).toBe(1);
        expect(result.mutatedCount).toBe(0);
        expect(result.insertedCount).toBe(0);
        expect(result.deletedCount).toBe(0);

        const timeoutTransition = result.transitions.find(
            (transition) => transition.before?.identity.name === 'TIMEOUT_MS',
        );
        expect(timeoutTransition).toBeDefined();
        expect(timeoutTransition?.classification).toBe('relocated');
        expect(timeoutTransition?.isPureRelocation).toBe(true);
        expect(result.lineMigrationMap.has(5)).toBe(true);
    });

    it('debounces pure relocations in patch quality and penalizes relocation padding', () => {
        const beforeCode = `
const A = 100;
const B = 200;
function run() { return A + B; }
`;
        const afterRelocated = `
// Shifted lines
const B = 200;
const A = 100;
function run() { return A + B; }
`;

        const patchResult = evaluatePatchQuality({
            filePath: 'src/sample.ts',
            beforeContent: beforeCode,
            afterContent: afterRelocated,
        });
        expect(patchResult.introducedIssues).toHaveLength(0);
        expect(patchResult.resolvedIssues).toHaveLength(0);
        expect(patchResult.deltaScore).toBeLessThanOrEqual(0);
        expect(patchResult.verdict).toBe('neutral');

        const beforeMulti = `
const C1 = 1;
const C2 = 2;
const C3 = 3;
const C4 = 4;
const C5 = 5;
function foo() { return C1 + C2 + C3 + C4 + C5; }
`;
        const afterMultiRelocated = `
function foo() { return C1 + C2 + C3 + C4 + C5; }
const C5 = 5;
const C4 = 4;
const C3 = 3;
const C2 = 2;
const C1 = 1;
`;

        const gamingCheck = detectDiffScoreGaming(
            'src/sample.ts',
            beforeMulti,
            afterMultiRelocated,
        );
        expect(gamingCheck.hasGaming).toBe(true);
        expect(gamingCheck.gamingKinds).toContain('artificial_relocation_padding');
        expect(gamingCheck.gamingPenalty).toBeGreaterThanOrEqual(15.0);
    });

    it('enforces CONST-LAY-001 module constant placement and CONST-SCP-001 scope discipline', () => {
        const misplacedCode = `
import { util } from './util';

function doWork() {
    return 42;
}

const MODULE_TIMEOUT_MS = 5000;
`;

        const layIssues = checkConstantLayoutAndScope(misplacedCode, 'src/work.ts');
        const layIssue = layIssues.find((issue) => issue.rule === 'CONST-LAY-001');
        expect(layIssue).toBeDefined();
        expect(layIssue?.severity).toBe('warning');
        expect(layIssue?.message).toContain('MODULE_TIMEOUT_MS');

        const compliantCode = `
import { util } from './util';

const MODULE_TIMEOUT_MS = 5000;

function doWork() {
    return MODULE_TIMEOUT_MS;
}
`;
        const cleanIssues = checkConstantLayoutAndScope(compliantCode, 'src/work.ts');
        expect(cleanIssues.find((issue) => issue.rule === 'CONST-LAY-001')).toBeUndefined();

        const overWidenedCode = `
import { log } from './log';

const LOCAL_OFFSET = 42;

function calculate(val: number) {
    return val + LOCAL_OFFSET;
}

function otherWork() {
    return 'ok';
}
`;
        const scpIssues = checkConstantLayoutAndScope(overWidenedCode, 'src/calc.ts');
        const scpIssue = scpIssues.find((issue) => issue.rule === 'CONST-SCP-001');
        expect(scpIssue).toBeDefined();
        expect(scpIssue?.message).toContain('over-widened');
    });

    it('identifies sibling unextracted literals in near-literal domains (CONST-CLU-001)', () => {
        const mockLiterals: LiteralRecord[] = [
            {
                value: '200',
                numeric: true,
                isConstBound: true,
                tolerated: false,
                line: 10,
                node: {
                    kind: NodeKind.NumericLiteral,
                    start: { line: 10, column: 5 },
                    text: '200',
                },
            },
            {
                value: '404',
                numeric: true,
                isConstBound: false,
                tolerated: false,
                line: 12,
                node: {
                    kind: NodeKind.NumericLiteral,
                    start: { line: 12, column: 15 },
                    text: '404',
                },
            },
            {
                value: '500',
                numeric: true,
                isConstBound: false,
                tolerated: false,
                line: 15,
                node: {
                    kind: NodeKind.NumericLiteral,
                    start: { line: 15, column: 15 },
                    text: '500',
                },
            },
        ];

        const clusterIssues = scanNearLiteralClusters(mockLiterals, 'src/api/handler.ts');
        expect(clusterIssues.length).toBeGreaterThan(0);
        const cluIssue = clusterIssues[0];
        expect(cluIssue.rule).toBe('CONST-CLU-001');
        expect(cluIssue.message).toContain('http_status');
        expect(cluIssue.suggestion).toContain('HTTP_STATUS_NOT_FOUND');
        expect(cluIssue.suggestion).toContain('HTTP_STATUS_INTERNAL_SERVER_ERROR');
    });

    it('generates domain-aware semantic names for HTTP codes, ports, durations, and routes', () => {
        expect(generateSemanticConstantName('200', true)).toBe('HTTP_STATUS_OK');
        expect(generateSemanticConstantName('404', true)).toBe('HTTP_STATUS_NOT_FOUND');
        expect(generateSemanticConstantName('500', true)).toBe('HTTP_STATUS_INTERNAL_SERVER_ERROR');

        expect(generateSemanticConstantName('80', true)).toBe('DEFAULT_HTTP_PORT');
        expect(generateSemanticConstantName('443', true)).toBe('DEFAULT_HTTPS_PORT');
        expect(generateSemanticConstantName('8080', true)).toBe('DEFAULT_HTTP_ALT_PORT');

        expect(generateSemanticConstantName('1000', true)).toBe('ONE_SECOND_MS');
        expect(
            generateSemanticConstantName('5000', true, { parentPropertyName: 'timeoutMs' }),
        ).toBe('TIMEOUT_MS');
        expect(
            generateSemanticConstantName('3', true, { parentPropertyName: 'maxRetryCount' }),
        ).toBe('MAX_RETRY_COUNT');

        expect(generateSemanticConstantName("'click'", false)).toBe('EVENT_CLICK');
        expect(generateSemanticConstantName("'keydown'", false)).toBe('EVENT_KEYDOWN');
        expect(generateSemanticConstantName("'/api/v1/users'", false)).toContain('USERS');
    });

    it('arbitrates cross-file ownership tiers and detects constant value drift (CONST-DRF-001)', () => {
        const resSingle = arbitrateConstantOwnership(
            'LOCAL_PAGE_SIZE',
            '20',
            'src/core/router/view.ts',
            5,
            ['src/core/router/view.ts'],
        );
        expect(resSingle.resolution.recommendedTier).toBe('module_private');

        const resDomain = arbitrateConstantOwnership(
            'ROUTER_STATE_IDLE',
            '"idle"',
            'src/core/router/view.ts',
            5,
            ['src/core/router/view.ts', 'src/core/router/parser.ts'],
        );
        expect(resDomain.resolution.recommendedTier).toBe('domain_shared');
        expect(resDomain.resolution.recommendedTargetFile).toBe('src/core/router/types.ts');

        const resProtocol = arbitrateConstantOwnership(
            'GLOBAL_CORE_VERSION',
            '"1.0.0"',
            'src/core/router/view.ts',
            5,
            ['src/core/router/view.ts', 'src/analyzers/constants.ts'],
        );
        expect(resProtocol.resolution.recommendedTier).toBe('protocol_shared');

        const driftIssues = detectConstantDrift([
            {
                name: 'DEFAULT_TIMEOUT',
                normalizedValue: '3000',
                filePath: 'src/moduleA.ts',
                line: 10,
            },
            {
                name: 'DEFAULT_TIMEOUT',
                normalizedValue: '5000',
                filePath: 'src/moduleB.ts',
                line: 15,
            },
        ]);
        expect(driftIssues.length).toBeGreaterThanOrEqual(2);
        expect(driftIssues[0].rule).toBe('CONST-DRF-001');
        expect(driftIssues[0].message).toContain('DEFAULT_TIMEOUT');
    });

    it('extracts Rust constants, recognizes libraries, and enforces SSOT rule drift guards', () => {
        const rustCode = `
pub const LEASE_TTL_SECS: u64 = 3600;
pub(crate) const DEFAULT_SYSTEM_BRANCH: &'static str = "main";
const INTERNAL_RETRIES: usize = 3;
pub struct CliTag;
impl CliTag {
    pub const WORKTREE_OK: &'static str = "[WORKTREE_OK]";
}
fn compute() {
    const LOCAL_BUF: usize = 64;
}
`;
        const entities = extractConstantEntities(rustCode, 'crates/fg-core/src/constants/git.rs');
        expect(entities.length).toBeGreaterThanOrEqual(5);
        const byName = new Map(entities.map((entity) => [entity.identity.name, entity]));
        expect(byName.get('LEASE_TTL_SECS')?.identity.isExported).toBe(true);
        expect(byName.get('LEASE_TTL_SECS')?.fingerprint.inferredType).toBe('number');
        expect(byName.get('DEFAULT_SYSTEM_BRANCH')?.identity.isExported).toBe(true);
        expect(byName.get('WORKTREE_OK')?.identity.isExported).toBe(true);
        expect(byName.get('LOCAL_BUF')?.identity.codeDomain).toBe('function_local');

        expect(isAlreadyInConstantLibrary('crates/fg-core/src/constants/mod.rs')).toBe(true);
        expect(isAlreadyInConstantLibrary('src/constants.rs')).toBe(true);
        expect(isAlreadyInConstantLibrary('crates/fg-gate/src/commit_guard.rs')).toBe(false);

        expect(isRegisteredWorkspaceRule('FGT-GAT-001')).toBe(true);
        expect(isRegisteredWorkspaceRule('GUARD-MSG-001')).toBe(true);
        expect(isRegisteredWorkspaceRule('L3-CONFLICT')).toBe(false);

        expect(
            findUnregisteredRuleDrift('Complies with FGT-GAT-001 and UTF-8 under SHA-256.'),
        ).toHaveLength(0);

        const drifted = findUnregisteredRuleDrift(
            'Encountered L3-CONFLICT and FAKE-RULE-999 during verify.',
        );
        expect(drifted).toContain('L3-CONFLICT');
        expect(drifted).toContain('FAKE-RULE-999');

        expect(isTerminalStatusBadge('[WORKTREE_OK]')).toBe(true);
        expect(isTerminalStatusBadge('[UAC_PROMOTION_STAGED]')).toBe(true);
        expect(isTerminalStatusBadge('[plain]')).toBe(false);

        const rustWithInlineTest = [
            'pub fn production_fn() -> usize {',
            '    42',
            '}',
            '#[cfg(test)]',
            'mod tests {',
            '    #[test]',
            '    fn sample() {',
            '        assert_eq!(42, 42);',
            '    }',
            '}',
        ].join('\n');
        const testRanges = extractEmbeddedTestLineRanges(rustWithInlineTest);
        expect(testRanges).toHaveLength(1);
        expect(testRanges[0]).toEqual([4, 10]);
        expect(isInsideEmbeddedTestZone(2, testRanges)).toBe(false);
        expect(isInsideEmbeddedTestZone(7, testRanges)).toBe(true);

        const ruleCheckLine =
            'pub const DOC_RULE: &str = "L3-DOC-LAYOUT";\npub const REV_RULE: &str = "L3-REVIEW-CONFIG";';
        const ruleViolations = RuleCatalogIntegrityRule.checkFile?.(
            createRustRuleContext('crates/fg-gate/src/commit_guard/rule_ids.rs', ruleCheckLine),
        );
        expect(ruleViolations).toBeNull();
    });
});
