/**
 * Module: Unit Test — Open-Source Corpus Policy & Constants Regression Suite
 * File Path: tests/unit/scoring/mit-corpus.test.ts
 * Architecture Role: Validates root-anchored gitignore matching, constant-module exemption rules,
 *   multi-language constant extraction syntax, safe digit-prefix naming, and idiom tolerations.
 * Dependencies & Triggers: Vitest; imports policy, file-role, AST, and `ConstantsAnalyzer` modules.
 * Responsibilities:
 *   1. Assert leading-slash gitignore rules anchor strictly at repository root;
 *   2. Assert `inferFineGrainedFileRole` classifies singular/plural constant modules;
 *   3. Assert dedicated constant files exempt constant arithmetic from `magic-number`;
 *   4. Assert Python vs TS suggestion syntax, non-digit identifier safety, and idiom toleration.
 * Exit Semantics & Design Rationale: Pure in-memory unit checks replacing `validate-mit-corpus.js`.
 */

import { createRequire } from 'node:module';
import { expect, test } from 'vitest';
import type { AnalyzerContext } from '../../../src/api';
import { ConstantsAnalyzer } from '../../../src/analyzers/constants';
import { runStreaming } from '../../../src/core/ast/traverse';
import { inferFineGrainedFileRole } from '../../../src/core/intelligence/file-role-inference';
import { parseGitignoreLines } from '../../../src/core/policy/gitignore';
import { createSourceFile } from '../../../src/utils/ast';

const requireFromHere = createRequire(import.meta.url);
const { resolveConfig } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { adapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');

const BASE_CONFIG = resolveConfig({});

function buildContext(
    filePath: string,
    content: string,
    options: Record<string, unknown>,
): AnalyzerContext {
    const adapter = adapterFor(filePath);
    return {
        filePath,
        content,
        adapter,
        root: adapter.parse(content, filePath).root,
        config: BASE_CONFIG,
        options,
    };
}

function containsConstKeyword(suggestion: string | undefined): boolean {
    if (!suggestion) return false;
    if (suggestion.startsWith('const ')) return true;
    const tokens = new Set(suggestion.trim().split(/\s+/));
    return tokens.has('const');
}

test('anchors leading-slash gitignore entries strictly to repository root', () => {
    const isIgnored = parseGitignoreLines(['/locale', '/plugin', 'dist/', 'node_modules/']);

    expect(isIgnored('locale')).toBe(true);
    expect(isIgnored('locale/zh-cn.js')).toBe(true);
    expect(isIgnored('plugin/custom.js')).toBe(true);

    expect(isIgnored('src/locale/zh-cn.js')).toBe(false);
    expect(isIgnored('src/plugin/custom.js')).toBe(false);
    expect(isIgnored('packages/dayjs/src/locale/en.js')).toBe(false);
});

test('recognizes singular and plural constant modules and exempts constant arithmetic', () => {
    expect(inferFineGrainedFileRole('src/constant.js').role).toBe('config_constant');
    expect(inferFineGrainedFileRole('src/constants.ts').role).toBe('config_constant');
    expect(inferFineGrainedFileRole('lib/configs/app.json').role).toBe('config_constant');
    expect(inferFineGrainedFileRole('src/locale/zh-cn.js').role).toBe('config_constant');

    const constantModuleText = [
        'export const SECONDS_A_MINUTE = 60;',
        'export const SECONDS_A_HOUR = SECONDS_A_MINUTE * 60;',
        'export const SECONDS_A_DAY = SECONDS_A_HOUR * 24;',
        'export const SECONDS_A_WEEK = SECONDS_A_DAY * 7;',
        'export const MILLISECONDS_A_SECOND = 1000;',
    ].join('\n');

    const analyzer = new ConstantsAnalyzer();
    const issues = analyzer.analyze(
        createSourceFile('src/constant.js', constantModuleText),
        buildContext('src/constant.js', constantModuleText, { magicNumberMin: 5 }),
    );
    expect(issues.filter((issue) => issue.rule === 'magic-number')).toHaveLength(0);
});

test('formats language-appropriate constant declaration syntax for Python and TypeScript', () => {
    const pyCode = 'def get_url():\n    return "http://localhost:8080/api/v1"\n';
    const pyContext = buildContext('app.py', pyCode, { hardcodedStringMinLength: 5 });
    const pyIssues = runStreaming(pyContext.adapter, pyContext.root, [
        { analyzer: new ConstantsAnalyzer(), ctx: pyContext },
    ]);
    const pyIssue = pyIssues.find((issue) => issue.rule === 'hardcoded-string');
    expect(pyIssue?.suggestion).toBeDefined();
    expect(containsConstKeyword(pyIssue?.suggestion)).toBe(false);
    expect(pyIssue?.suggestion?.endsWith(';')).toBe(false);
    expect(pyIssue?.suggestion?.includes('=')).toBe(true);

    const tsCode = 'function getUrl() {\n    return "http://localhost:8080/api/v1";\n}\n';
    const tsIssues = new ConstantsAnalyzer().analyze(
        createSourceFile('app.ts', tsCode),
        buildContext('app.ts', tsCode, { hardcodedStringMinLength: 5 }),
    );
    const tsIssue = tsIssues.find((issue) => issue.rule === 'hardcoded-string');
    expect(tsIssue?.suggestion).toBeDefined();
    expect(tsIssue?.suggestion?.startsWith('const ')).toBe(true);
    expect(tsIssue?.suggestion?.endsWith(';')).toBe(true);
});

test('exempts const bindings and prevents digit-prefixed duplicate literal constant names', () => {
    const analyzer = new ConstantsAnalyzer();
    const constCode = ['const a = "0";', 'const b = "0";', 'const c = "0";', 'const d = "0";'].join(
        '\n',
    );
    const constIssues = analyzer.analyze(
        createSourceFile('const-zero.js', constCode),
        buildContext('const-zero.js', constCode, { duplicateLiteralThreshold: 3 }),
    );
    expect(constIssues.filter((issue) => issue.rule === 'duplicate-literal')).toHaveLength(0);

    const callCode = ['fn("0");', 'fn("0");', 'fn("0");', 'fn("0");'].join('\n');
    const callIssues = analyzer.analyze(
        createSourceFile('test.js', callCode),
        buildContext('test.js', callCode, { duplicateLiteralThreshold: 3 }),
    );
    const duplicateIssue = callIssues.find((issue) => issue.rule === 'duplicate-literal');
    expect(duplicateIssue?.suggestion).toBeDefined();
    expect(/\bconst\s+[0-9]/.test(String(duplicateIssue?.suggestion))).toBe(false);
});

test('tolerates typeof checks and relative import specifiers without hardcoded-string false positives', () => {
    const code = [
        "import '../vanilla';",
        "const isFunc = typeof x === 'function';",
        "const isStr = typeof y === 'string';",
        "const isNum = typeof z === 'number';",
        "const isObj = typeof w === 'object';",
        "const isBool = typeof a === 'boolean';",
        "const isUndef = typeof b === 'undefined';",
    ].join('\n');

    const issues = new ConstantsAnalyzer().analyze(
        createSourceFile('middleware.ts', code),
        buildContext('middleware.ts', code, {
            hardcodedStringMinLength: 4,
            classifyLiterals: true,
        }),
    );
    expect(issues.filter((issue) => issue.rule === 'hardcoded-string')).toHaveLength(0);
});
