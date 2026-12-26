/**
 * Module: Unit Test — Role Inference & Context Slice Guard
 * File Path: tests/unit/governance/validate-role-inference.test.ts
 * Architecture Role: Automated unit guard asserting role inference, diff classification,
 *   and governance path-based context exemption contracts.
 * Dependencies & Triggers: Consumes vitest and core governance/architecture/router modules;
 *   executed via `vitest run` or `test-parallel` filter `validate-role-inference`.
 * Responsibilities:
 *   1. Validate isToolOrTestScript isolates tooling & test paths from production.
 *   2. Validate inferSystemTopologyRole marks tool_script and test_suite.
 *   3. Validate inferCodeRoleFromPath returns PRODUCTION, TOOL_SCRIPT, or TEST_SUITE.
 *   4. Validate governance rules (GOV-LOG-001, GOV-SAN-001) honor role exemptions.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk mutation.
 */

import { describe, expect, it } from 'vitest';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { inferSystemTopologyRole } from '../../../src/core/architecture/role-inference';
import { getDefaultConfig } from '../../../src/core/config/config';
import { resolveLanguageProfile } from '../../../src/core/governance/language-profiles';
import {
    isTestOrFixturePath,
    isToolOrTestScript,
    isToolScriptPath,
} from '../../../src/core/governance/path-scope';
import { ExcessiveNestingRule } from '../../../src/core/governance/rules/code-logic';
import { LexicalHygieneRule } from '../../../src/core/governance/rules/sanitization';
import type { RuleEvaluationContext } from '../../../src/core/governance/types';
import { classifyDiff, inferCodeRoleFromPath } from '../../../src/core/router/diffClassifier';
import type { AnalyzerContext } from '../../../src/core/types';

function createNestedControlNode(depth: number): NormalizedNode {
    let current: NormalizedNode = {
        kind: NodeKind.ControlFlow,
        increasesNesting: true,
        children: [],
    };
    for (let i = 1; i < depth; i++) {
        current = {
            kind: NodeKind.ControlFlow,
            increasesNesting: true,
            children: [current],
        };
    }
    return {
        kind: NodeKind.Function,
        functionLike: true,
        name: 'batchWorker',
        children: [current],
    };
}

function createRuleEvaluationContext(params: {
    filePath: string;
    node: NormalizedNode;
    content: string;
    lines: string[];
    maxNestingDepth?: number;
}): RuleEvaluationContext {
    const config = getDefaultConfig(process.cwd());
    const analyzerCtx: AnalyzerContext = {
        filePath: params.filePath,
        content: params.content,
        root: params.node,
        adapter: new OxcAdapter(),
        config,
        options:
            params.maxNestingDepth !== undefined ? { maxNestingDepth: params.maxNestingDepth } : {},
    };
    return {
        node: params.node,
        ctx: analyzerCtx,
        depth: 0,
        className: null,
        binding: null,
        capabilities: resolveLanguageProfile(params.filePath),
        filePath: params.filePath,
        content: params.content,
        lines: params.lines,
        masked: params.lines,
    };
}

describe('Role Inference & Context Slice Guard Suite', () => {
    it('recognizes tooling scripts via pathScope helpers', () => {
        expect(isToolScriptPath('scripts/bench.js')).toBe(true);
        expect(isToolScriptPath('bin/run.sh')).toBe(true);
        expect(isToolScriptPath('/repo/scripts/check.js')).toBe(true);
        expect(isToolScriptPath('src/core/scanner.ts')).toBe(false);
    });

    it('recognizes test and fixture paths via pathScope helpers', () => {
        expect(isTestOrFixturePath('tests/unit/foo.test.ts')).toBe(true);
        expect(isTestOrFixturePath('test/validate-governance.js')).toBe(true);
        expect(isTestOrFixturePath('testdata/sample.json')).toBe(true);
        expect(isTestOrFixturePath('benchmarks/cold-scan.js')).toBe(true);
        expect(isTestOrFixturePath('src/analyzers/constants.ts')).toBe(false);
    });

    it('recognizes composite tool or test scripts via isToolOrTestScript', () => {
        expect(isToolOrTestScript('scripts/validate-warm.js')).toBe(true);
        expect(isToolOrTestScript('test/unit/test.ts')).toBe(true);
        expect(isToolOrTestScript('src/core/router/diffClassifier.ts')).toBe(false);
    });

    it('identifies tool_script, test_suite, and headless_domain_core topology roles', () => {
        const toolRes = inferSystemTopologyRole('scripts/test-parallel.js', []);
        expect(toolRes.role).toBe('tool_script');
        expect(toolRes.isHeadless).toBe(true);

        const testRes = inferSystemTopologyRole('test/validate-governance.js', []);
        expect(testRes.role).toBe('test_suite');
        expect(testRes.isHeadless).toBe(true);

        const coreRes = inferSystemTopologyRole('src/core/router/diffClassifier.ts', []);
        expect(coreRes.role).toBe('headless_domain_core');
    });

    it('produces expected CodeRole enum values and annotates classifyDiff results', () => {
        expect(inferCodeRoleFromPath('scripts/gate-self.js')).toBe('TOOL_SCRIPT');
        expect(inferCodeRoleFromPath('test/validate-diff.js')).toBe('TEST_SUITE');
        expect(inferCodeRoleFromPath('src/core/engine.ts')).toBe('PRODUCTION');
        expect(inferCodeRoleFromPath(undefined)).toBe('PRODUCTION');

        const resTool = classifyDiff('const a = 1;', 'const a = 2;', 'scripts/bench.js');
        expect(resTool.codeRole).toBe('TOOL_SCRIPT');

        const resProd = classifyDiff('const a = 1;', 'const a = 2;', 'src/core/diff.ts');
        expect(resProd.codeRole).toBe('PRODUCTION');
    });

    it('exempts tooling scripts from GOV-LOG-001 while flagging production code', () => {
        const fakeFunctionNode = createNestedControlNode(6);

        const scriptCtx = createRuleEvaluationContext({
            filePath: 'scripts/worker-batch.js',
            node: fakeFunctionNode,
            content: '',
            lines: [''],
            maxNestingDepth: 5,
        });
        const scriptViolations = ExcessiveNestingRule.checkNode?.(scriptCtx);
        expect(scriptViolations).toBeNull();

        const prodCtx = createRuleEvaluationContext({
            filePath: 'src/core/worker-batch.ts',
            node: fakeFunctionNode,
            content: '',
            lines: [''],
            maxNestingDepth: 5,
        });
        const prodViolations = ExcessiveNestingRule.checkNode?.(prodCtx);
        expect(prodViolations).not.toBeNull();
        expect(prodViolations).toHaveLength(1);
    });

    it('exempts scripts directory from GOV-SAN-001 lexical hygiene checks', () => {
        const rawJargon = Buffer.from('d2lw', 'base64').toString('utf8');
        const fakeScriptContent = `// Temporary ${rawJargon} marker in script`;
        const scriptCtx = createRuleEvaluationContext({
            filePath: 'scripts/temp-task.js',
            node: { kind: NodeKind.SourceFile, children: [] },
            content: fakeScriptContent,
            lines: [fakeScriptContent],
        });

        const violations = LexicalHygieneRule.checkFile?.(scriptCtx);
        expect(violations).toBeNull();
    });
});
