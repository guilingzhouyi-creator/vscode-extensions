/**
 * Module: Unit Tests — Generalized Comment Profiles, Hygiene & Python Naming Rules
 * File Path: tests/unit/governance/validate-generalized-hygiene.test.ts
 * Architecture Role: Covers `CommentAnalyzer` leveled profiles & config cascading,
 *   `HygieneAnalyzer` dead code / clones / declarable jargon patterns, and Python builtin
 *   shadowing / single-letter / exception naming rules (including kwargs & docstring safety).
 * Dependencies & Triggers: Vitest unit suite; imports `CommentAnalyzer`, `HygieneAnalyzer`,
 *   `resolveConfig`, and `adapterFor` from `src/`.
 * Responsibilities:
 *   1. Assert `commentLevel` off/standard/strict modes, `CMT-DOC-001`, `CMT-HDR-001/003`, cascade.
 *   2. Assert `HYG-DED-001`, `HYG-STB-001`, `HYG-STB-002` declarable/malformed patterns, `HYG-CLN-001`.
 *   3. Assert Python `HYG-BLT-001`, `HYG-SGL-001`, `HYG-EXC-001` allow-lists, kwargs & docstrings.
 * Exit Semantics & Design Rationale: All contexts reuse `resolveConfig` and `adapterFor` cleanly
 *   with zero `any` casts and zero temp disk writes.
 */

import { createRequire } from 'node:module';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import type { AnalyzerContext, CommentLevel } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { CommentAnalyzer, HygieneAnalyzer, resolveConfig } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');
const { adapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = path.resolve(HERE_DIR, '../../..');

function buildAnalyzerContext(
    filePath: string,
    content: string,
    options: Record<string, unknown>,
    commentLevel?: CommentLevel,
): AnalyzerContext {
    const adapter = adapterFor(filePath);
    const ast = adapter.parse(filePath, content);
    const config = resolveConfig(commentLevel ? { commentLevel } : {});
    return {
        filePath,
        content,
        root: ast.root,
        adapter,
        sourceFile: ast.sourceFile,
        options,
        config,
    };
}

describe('Comment Profiles, Code Hygiene & Python Naming Governance', () => {
    it('enforces CommentAnalyzer off/standard/strict profiles and config cascade', () => {
        const cmt = new CommentAnalyzer();

        expect(
            cmt.analyze(
                undefined,
                buildAnalyzerContext(
                    'src/raw.ts',
                    `${'export'} function noDoc() {}`,
                    { level: 'off' },
                    'off',
                ),
            ),
        ).toHaveLength(0);

        const stdIssues = cmt.analyze(
            undefined,
            buildAnalyzerContext(
                'src/api.ts',
                `// basic header\n\n${'export'} function calculateTotal(items: unknown[]) { return items.length; }\n`,
                { level: 'standard' },
                'standard',
            ),
        );
        expect(stdIssues.some((issue) => issue.rule === 'CMT-DOC-001')).toBe(true);

        const strictMismatch = cmt.analyze(
            undefined,
            buildAnalyzerContext(
                'src/service.ts',
                [
                    '// 模块归属: 支付系统',
                    '// 文件路径: src/other_path.ts',
                    '// 架构定位: 核心网关',
                    '// 依赖与触发: 定时任务',
                    '// 职责说明: 处理扣款',
                    '// 退出语义与设计依据: 0=成功',
                    `${'export'} function pay() { return 0; }`,
                ].join('\n'),
                { level: 'strict', strictSixFields: true },
                'strict',
            ),
        );
        expect(strictMismatch.some((issue) => issue.rule === 'CMT-HDR-003')).toBe(true);

        const strictCfg = resolveConfig({ root: AUTO_ROOT, commentLevel: 'strict' });
        expect(strictCfg.analyzers.comments.options?.level).toBe('strict');
        expect(strictCfg.analyzers.comments.enabled).toBe(true);

        const offCfg = resolveConfig({ root: AUTO_ROOT, commentLevel: 'off' });
        expect(offCfg.analyzers.comments.enabled).toBe(false);

        const noHeaderIssues = cmt.analyze(
            undefined,
            buildAnalyzerContext(
                'src/no_header.ts',
                `${'export'} function bare() {}\n`,
                { level: 'strict' },
                'strict',
            ),
        );
        const missingHeader = noHeaderIssues.find((issue) => issue.rule === 'CMT-HDR-001');
        expect(missingHeader).toBeDefined();
        expect(missingHeader?.severity).toBe('warning');
    });

    it('detects dead code, TODOs, clones, and declarable jargon rules with safe degradation', () => {
        const hyg = new HygieneAnalyzer();

        const deadContent = [
            'function test() {',
            '  return 42;',
            '  const dead = 100;',
            '  // TODO: fix this later in phase85',
            '}',
        ].join('\n');
        const deadIssues = hyg.analyze(
            undefined,
            buildAnalyzerContext('src/legacy_bad.ts', deadContent, {}),
        );
        expect(deadIssues.some((issue) => issue.rule === 'HYG-DED-001')).toBe(true);
        expect(deadIssues.some((issue) => issue.rule === 'HYG-STB-001')).toBe(true);
        expect(deadIssues.some((issue) => issue.rule === 'HYG-STB-002')).toBe(true);

        const cloneChunk =
            '  let a = 1;\n  let b = 2;\n  let c = a + b;\n  let d = c * 2;\n  let e = d - 1;\n  let f = e / 2;\n';
        const cloneIssues = hyg.analyze(
            undefined,
            buildAnalyzerContext(
                'src/clones.ts',
                `function f1() {\n${cloneChunk}}\nfunction f2() {\n${cloneChunk}}\n`,
                { minCloneLines: 5 },
            ),
        );
        expect(cloneIssues.some((issue) => issue.rule === 'HYG-CLN-001')).toBe(true);

        const hasJargon = (commentLine: string, options: Record<string, unknown>): boolean =>
            hyg
                .analyze(
                    undefined,
                    buildAnalyzerContext(
                        'src/jargon.ts',
                        `${commentLine}\nconst a = 1;\n`,
                        options,
                    ),
                )
                .some((issue) => issue.rule === 'HYG-STB-002');

        expect(hasJargon('// sprint 4 shipped', {})).toBe(false);
        expect(hasJargon('// sprint 4 shipped', { jargonPatterns: ['sprint[\\s_]*[0-9]+'] })).toBe(
            true,
        );
        expect(hasJargon('// phase 1 shipped', { jargonPatterns: ['sprint[\\s_]*[0-9]+'] })).toBe(
            false,
        );
        expect(hasJargon('// phase 1 shipped', { jargonPatterns: ['('] })).toBe(true);
    });

    it('enforces Python builtin shadowing, single-letter, and exception variable rules without false positives', () => {
        const hyg = new HygieneAnalyzer();
        const defKw = 'def';
        const classKw = 'class';

        const probePy = [
            '"""Module docstring."""',
            'list = []',
            '',
            '',
            `${defKw} process(id, type, data):`,
            '    """Docstring."""',
            '    dict = {}',
            '    x = 1',
            '    for i in data:',
            '        pass',
            '    try:',
            '        pass',
            '    except ValueError as e:',
            '        pass',
            '    return x',
            '',
            '',
            `${classKw} Model:`,
            '    """Docstring."""',
            '',
            '    id = 1',
            '    type = "x"',
            '',
        ].join('\n');

        const pyRules = hyg
            .analyze(undefined, buildAnalyzerContext('app/probe.py', probePy, {}))
            .map((issue) => `${issue.rule}@${issue.location.start.line}`);

        expect(pyRules).toContain('HYG-BLT-001@2');
        expect(pyRules).toContain('HYG-BLT-001@7');
        expect(pyRules).toContain('HYG-SGL-001@8');
        expect(pyRules).toContain('HYG-EXC-001@13');
        expect(pyRules).not.toContain('HYG-BLT-001@21');
        expect(pyRules).not.toContain('HYG-SGL-001@9');

        const kwargsPy = [
            '"""Module docstring.',
            '',
            '    for t in items:',
            '        pass',
            '    try:',
            '        pass',
            '    except ValueError as e:',
            '        pass',
            '"""',
            '',
            'COMMANDS = [',
            '    Command(',
            '        type="login",',
            '        help="login help",',
            '    ),',
            ']',
            '',
        ].join('\n');

        const kwRules = hyg
            .analyze(undefined, buildAnalyzerContext('app/probe_kwargs.py', kwargsPy, {}))
            .map((issue) => issue.rule);
        expect(kwRules).not.toContain('HYG-BLT-001');
        expect(kwRules).not.toContain('HYG-SGL-001');
        expect(kwRules).not.toContain('HYG-EXC-001');
    });
});
