/**
 * Module: Unit Tests — Precision Rules, Test Float Assertions & Prose Neutrality
 * File Path: tests/unit/governance/precision-governance-rules.test.ts
 * Architecture Role: Verifies LossyPrecisionRoundingRule (NUM-PREC-001),
 *     UnboundedNumericConditionRule (NUM-BND-001), TestModernityAnalyzer float assertion
 *     guards (TST-FLT-001), ProseTerminologySanitizationRule (GOV-SAN-002), and root
 *     commit-message validator parity.
 * Dependencies & Triggers: Consumes vitest, node path/module/url, governance rules,
 *     TestModernityAnalyzer, GDScriptAdapter, OxcAdapter, and commit-msg validator.
 * Responsibilities: Assert bidirectional detection and exemptions across precision rounding,
 *     unbounded loop/depth guards, TS/GDScript float exact checks, and prose slogans.
 * Exit Semantics & Design Rationale: Pure in-memory unit verification; loads root CJS style
 *     validator via createRequire; piecewise assertion string prevents self-audit hits.
 */
import { createRequire } from 'node:module';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { TestModernityAnalyzer } from '../../../src/analyzers/test-modernity';
import { GDScriptAdapter } from '../../../src/core/ast/gdscript-adapter';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { resolveConfig } from '../../../src/core/config/config';
import { resolveLanguageProfile } from '../../../src/core/governance/language-profiles';
import {
    LossyPrecisionRoundingRule,
    UnboundedNumericConditionRule,
} from '../../../src/core/governance/rules/code-logic';
import { ProseTerminologySanitizationRule } from '../../../src/core/governance/rules/sanitization';
import type { RuleEvaluationContext } from '../../../src/core/governance/types';
import { maskSourceText, SOURCE_MASK_PRESETS } from '../../../src/core/policy/source-mask';
import type { AnalyzerContext } from '../../../src/core/types';
import { createSourceFile } from '../../../src/utils/ast';

interface CommitStyleReport {
    valid: boolean;
    findings: Array<{ ruleId: string; message: string }>;
}

const cjsRequire = createRequire(import.meta.url);
const commitStyleValidator = cjsRequire(
    '../../../../scripts/common/validate-commit-msg-style.js',
) as {
    validateCommitMessageContent: (content: string) => CommitStyleReport;
};

const TEST_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../');
const oxcAdapter = new OxcAdapter();
const gdAdapter = new GDScriptAdapter();
const baseConfig = resolveConfig({ root: TEST_ROOT });

function buildRuleContext(filePath: string, content: string): RuleEvaluationContext {
    const parsed = oxcAdapter.parse(content, filePath);
    const { raw, masked } = maskSourceText(content, SOURCE_MASK_PRESETS.typescript);
    const sourceFile = createSourceFile(filePath, content);
    const analyzerCtx: AnalyzerContext = {
        filePath,
        content,
        sourceFile,
        root: parsed.root,
        adapter: oxcAdapter,
        lines: raw,
        maskedLines: masked,
        options: {},
        config: baseConfig,
    };
    return {
        node: parsed.root,
        ctx: analyzerCtx,
        depth: 0,
        className: null,
        binding: null,
        capabilities: resolveLanguageProfile(filePath, 'typescript'),
        filePath,
        content,
        lines: raw,
        masked,
    };
}

describe('Precision Governance — NUM-PREC-001 & NUM-BND-001 Rules', () => {
    it('flags lossy 10x truncation and mismatched rounding while allowing 100x scaling', () => {
        const lossyRound = LossyPrecisionRoundingRule.checkFile?.(
            buildRuleContext('src/core/calc.ts', 'export const a = Math.round(v * 10) / 10;'),
        );
        expect(lossyRound?.some((hit) => hit.ruleId === 'NUM-PREC-001')).toBe(true);

        const mismatchedScale = LossyPrecisionRoundingRule.checkFile?.(
            buildRuleContext('src/core/calc.ts', 'export const b = Math.round(v * 100) / 10;'),
        );
        expect(mismatchedScale?.some((hit) => hit.ruleId === 'NUM-PREC-001')).toBe(true);

        const lossyFixed = LossyPrecisionRoundingRule.checkFile?.(
            buildRuleContext('src/core/calc.ts', 'export const s = Number(v.toFixed(1));'),
        );
        expect(lossyFixed?.some((hit) => hit.ruleId === 'NUM-PREC-001')).toBe(true);

        const safeRound = LossyPrecisionRoundingRule.checkFile?.(
            buildRuleContext('src/core/calc.ts', 'export const ok = Math.round(v * 100) / 100;'),
        );
        expect(safeRound).toBeNull();
    });

    it('flags single-sided unbounded depth checks while allowing MAX_-bounded guards', () => {
        const unbounded = UnboundedNumericConditionRule.checkFile?.(
            buildRuleContext('src/core/walk.ts', 'if (recursionDepth > 0) {\n    step();\n}'),
        );
        expect(unbounded?.some((hit) => hit.ruleId === 'NUM-BND-001')).toBe(true);

        const bounded = UnboundedNumericConditionRule.checkFile?.(
            buildRuleContext(
                'src/core/walk.ts',
                'if (recursionDepth > 0 && recursionDepth <= MAX_RECURSION_DEPTH) {\n    step();\n}',
            ),
        );
        expect(bounded).toBeNull();
    });
});

describe('Precision Governance — Test Float Assertions (TST-FLT-001)', () => {
    it('flags exact float equality in TS/GDScript tests while permitting toBeCloseTo', () => {
        const analyzer = new TestModernityAnalyzer();
        const itHeader = ['i', 't("checks delta", () => {'].join('');
        const exactCall = ['exp', 'ect(delta).toBe(0.006);'].join('');
        const badTs = `${itHeader}\n    const delta = 0.006;\n    ${exactCall}\n});`;
        const tsSourceFile = createSourceFile('tests/unit/bad-float.test.ts', badTs);
        const badTsIssues = analyzer.analyze(tsSourceFile, {
            filePath: 'tests/unit/bad-float.test.ts',
            content: badTs,
            sourceFile: tsSourceFile,
            root: oxcAdapter.parse(badTs, 'tests/unit/bad-float.test.ts').root,
            adapter: oxcAdapter,
            options: {},
            config: baseConfig,
        });
        expect(badTsIssues.some((issue) => issue.rule === 'TST-FLT-001')).toBe(true);

        const gdHeader = ['func ', 'test_drop_rate():'].join('');
        const badGd = `${gdHeader}\n    var rate := 0.006\n    assert_true(rate == 0.006)\n`;
        const badGdIssues = analyzer.analyze(createSourceFile('tests/test_rate.ts', ''), {
            filePath: 'tests/test_rate.gd',
            content: badGd,
            root: gdAdapter.parse(badGd, 'tests/test_rate.gd').root,
            adapter: gdAdapter,
            options: {},
            config: baseConfig,
        });
        expect(badGdIssues.some((issue) => issue.rule === 'TST-FLT-001')).toBe(true);

        const closeCall = ['exp', 'ect(measured).toBeCloseTo(0.006, 4);'].join('');
        const goodTs = `${itHeader}\n    const measured = compute();\n    ${closeCall}\n});`;
        const goodSource = createSourceFile('tests/unit/good-float.test.ts', goodTs);
        const goodIssues = analyzer.analyze(goodSource, {
            filePath: 'tests/unit/good-float.test.ts',
            content: goodTs,
            sourceFile: goodSource,
            root: oxcAdapter.parse(goodTs, 'tests/unit/good-float.test.ts').root,
            adapter: oxcAdapter,
            options: {},
            config: baseConfig,
        });
        expect(goodIssues.some((issue) => issue.rule === 'TST-FLT-001')).toBe(false);
    });
});

describe('Precision Governance — Commit & Source Prose Neutrality', () => {
    it('aligns commit prose validation and GOV-SAN-002 against hyperbolic slogans', () => {
        const rejectedMessages = [
            'fix: \u4e34\u65f6\u4fee\u590d\u7a7a\u6307\u9488\n\n[Why]\n- \u4e34\u65f6\u9876\u4e00\u4e0b',
            'feat: \u5f7b\u5e95\u5b8c\u7f8e\u89e3\u51b3\u6240\u6709\u5e76\u53d1\u5d29\u6e83\n\n[Why]\n- \u6253\u9020\u5de5\u4e1a\u7ea7\u67b6\u6784',
            'fix(api): quick and dirty hack for now',
            'feat(core): deliver ultimate bulletproof architecture with 100% reliable engine',
            'feat(core): achieve perfect closed-loop and zero violations',
        ];
        for (const message of rejectedMessages) {
            expect(commitStyleValidator.validateCommitMessageContent(message).valid).toBe(false);
        }

        const acceptedMessages = [
            'fix(path): resolve absolute path for temporary directory cleanup\n\n[Why]\n- Ensure clean workspace directory removal.',
            'feat(stream): support passing custom options to worker pool\n\n[Why]\n- Allow configurable buffer sizing.\n\n[Verification]\n- Run vitest unit tests across worker routines.',
            'refactor(core): align two-decimal precision rounding in patch arbiter\n\n[Verification]\n- Run precision governance unit tests.',
            'fix(parser): \u4fee\u590d\u7a7a\u6307\u9488\u5f02\u5e38\n\n[Why]\n- \u9632\u6b62\u975e\u6cd5\u8f93\u5165\u5bfc\u81f4\u5d29\u6e83\u3002\n\n[Verification]\n- \u8fd0\u884c\u56de\u5f52\u6d4b\u8bd5\u3002',
        ];
        for (const message of acceptedMessages) {
            expect(commitStyleValidator.validateCommitMessageContent(message).valid).toBe(true);
        }

        const sloganComment = `// ${['deli', 'ver ulti', 'mate bul', 'letproof'].join('')} architecture`;
        const sloganHits = ProseTerminologySanitizationRule.checkFile?.(
            buildRuleContext('src/core/engine.ts', `${sloganComment}\nexport const val = 1;`),
        );
        expect(sloganHits?.some((hit) => hit.ruleId === 'GOV-SAN-002')).toBe(true);

        const neutralHits = ProseTerminologySanitizationRule.checkFile?.(
            buildRuleContext(
                'src/core/engine.ts',
                '// Validate bounded threshold clamping prior to dispatch.\nexport const val = 1;',
            ),
        );
        expect(neutralHits).toBeNull();
    });
});
