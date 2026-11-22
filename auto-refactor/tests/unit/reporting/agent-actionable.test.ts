/**
 * Module: Unit Test — Agent-Actionable Diagnostic Contract Verification
 * File Path: tests/unit/reporting/agent-actionable.test.ts
 * Architecture Role: Regression gate verifying primary analyzers emit structured
 *   `AgentActionablePayload` metadata (`action`, `code`, `targetSymbol`, `safeToAutomate`).
 * Dependencies & Triggers: Vitest; loads `dist/api` and `dist/core/ast/adapters` via
 *   `createRequire` alongside target analyzer classes.
 * Responsibilities:
 *   1. Assert `ConstantsAnalyzer` via `scan()` emits actionable payloads and suppresses
 *      patches/automation flags on `EXTRACTED_STRING` / `EXTRACTED_NUMBER` fallbacks;
 *   2. Assert `Stdlib`, `TsModern`, `Simplify`, `RustModern`, `PythonModern`, `Architecture`,
 *      `Performance`, and `ShellLint` analyzers emit expected codes and `templateSnippet`s.
 * Exit Semantics & Design Rationale: Pure in-memory analyzer calls plus deterministic scan.
 */

import { createRequire } from 'node:module';
import path from 'node:path';
import { expect, test } from 'vitest';
import type { AnalyzerContext } from '../../../src/api';
import { ArchitectureAnalyzer } from '../../../src/analyzers/architecture';
import { PerformanceAnalyzer } from '../../../src/analyzers/performance';
import { PythonModernAnalyzer } from '../../../src/analyzers/python-modern';
import { RustModernAnalyzer } from '../../../src/analyzers/rust-modern';
import { ShellLintAnalyzer } from '../../../src/analyzers/shell-lint';
import { SimplifyAnalyzer } from '../../../src/analyzers/simplify';
import { StdlibAnalyzer } from '../../../src/analyzers/stdlib';
import { TsModernAnalyzer } from '../../../src/analyzers/ts-modern';

const requireFromHere = createRequire(import.meta.url);
const { resolveConfig, scan } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');
const { adapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '..', '..', '..');
const DEFAULT_CONFIG = {
    ...resolveConfig({ root: AUTO_REFACTOR_ROOT }),
    profile: undefined,
};

function makeContext(filePath: string, content: string): AnalyzerContext {
    const adapter = adapterFor(filePath);
    return {
        filePath,
        content,
        adapter,
        root: adapter.parse(content, filePath).root,
        config: DEFAULT_CONFIG,
        options: {},
    };
}

test('ConstantsAnalyzer emits actionable payloads and blocks fallback-named patches', async () => {
    const report = await scan({
        root: AUTO_REFACTOR_ROOT,
        include: ['samples/sample.ts'],
        analyzers: ['constants'],
        cache: false,
        daemon: 'off',
        logLevel: 'silent',
    });

    const magicIssue = report.issues.find((i) => i.rule === 'magic-number' && i.actionable);
    expect(magicIssue).toBeDefined();
    expect(magicIssue?.actionable).toMatchObject({
        action: 'extract_constant',
        code: 'AR:CONST:002',
        targetScope: 'module_top_level',
        safeToAutomate: true,
    });
    expect(typeof magicIssue?.actionable?.targetSymbol).toBe('string');
    expect(magicIssue?.actionable?.patch).toBeDefined();

    const fallbackNamed = report.issues.filter(
        (i) =>
            i.actionable?.action === 'extract_constant' &&
            /EXTRACTED_(?:STRING|NUMBER)/.test(String(i.actionable.targetSymbol ?? '')),
    );
    const violating = fallbackNamed.filter(
        (i) => Boolean(i.actionable?.patch) || i.actionable?.safeToAutomate === true,
    );
    expect(violating).toHaveLength(0);

    const stringIssue = report.issues.find((i) => i.rule === 'hardcoded-string' && i.actionable);
    expect(stringIssue?.actionable).toMatchObject({
        action: 'extract_constant',
        code: 'AR:CONST:001',
        targetScope: 'module_top_level',
        safeToAutomate: true,
    });
});

test('Stdlib, TsModern, Simplify, and RustModern emit replace_token actionable contracts', () => {
    const stdlibIssues = new StdlibAnalyzer().finalize(
        makeContext('src/lib.rs', 'pub fn dangerous_call() {\n    panic!("fatal escape");\n}\n'),
    );
    expect(stdlibIssues.find((i) => i.rule === 'STDLIB-PANIC-001')?.actionable).toMatchObject({
        action: 'replace_token',
        code: 'AR:STB:001',
        safeToAutomate: false,
    });

    const tsmIssues = new TsModernAnalyzer().finalize(
        makeContext('src/sample.ts', 'var legacyBinding = 42;\n'),
    );
    expect(tsmIssues.find((i) => i.rule === 'TSM-VAR-001')?.actionable).toMatchObject({
        action: 'replace_token',
        code: 'AR:TSM:001',
    });

    const commentPrefix = '//';
    const commentedCode = [
        `${commentPrefix} function oldUnusedCode() {`,
        `${commentPrefix}     const a = 1;`,
        `${commentPrefix}     return a + 2;`,
        `${commentPrefix} }`,
    ].join('\n');
    const simIssues = new SimplifyAnalyzer().analyze(
        null,
        makeContext('src/sample.ts', commentedCode),
    );
    expect(simIssues.find((i) => i.rule === 'SIM-COMC-001')?.actionable).toMatchObject({
        action: 'replace_token',
        code: 'AR:SIM:003',
    });

    const rsmIssues = new RustModernAnalyzer().finalize(
        makeContext(
            'src/sample.rs',
            'pub fn do_work() -> Result<(), String> {\n    try!(inner());\n    Ok(())\n}\n',
        ),
    );
    expect(rsmIssues.find((i) => i.rule === 'RSM-TRY-001')?.actionable).toMatchObject({
        action: 'replace_token',
        code: 'AR:RSM:001',
        templateSnippet: '$1?',
    });
});

test('PythonModern, Architecture, Performance, and ShellLint emit templateSnippet contracts', () => {
    const pyIssues = new PythonModernAnalyzer().finalize(
        makeContext(
            'src/sample.py',
            'import os\ndef get_path():\n    return os.path.join("a", "b")\n',
        ),
    );
    const pathIssue = pyIssues.find((i) => i.rule === 'PYM-PATH-001');
    expect(pathIssue?.actionable).toMatchObject({
        action: 'replace_token',
        code: 'AR:PYM:001',
    });
    expect(pathIssue?.actionable?.templateSnippet).toBeDefined();

    const archIssues = new ArchitectureAnalyzer().finalize(
        makeContext('src/domain/facade.ts', "export * from './internal-sub';\n"),
    );
    const archFacIssue = archIssues.find(
        (i) => i.rule === 'ARCH-FAC-001' || i.rule === 'facade-without-payload',
    );
    expect(archFacIssue?.actionable?.code).toBe('AR:ARC:001');
    expect(archFacIssue?.actionable?.templateSnippet).toBeDefined();

    const perfCode =
        'function processBatch(items: string[]) {\n    for (const item of items) {\n        const batchBuf = new Array(100);\n    }\n}\n';
    const perfIssues = new PerformanceAnalyzer().analyze(
        undefined,
        makeContext('src/batch.ts', perfCode),
    );
    const loopAllocIssue = perfIssues.find(
        (i) => i.rule === 'loop-transient-allocation' || i.rule === 'PRF-MEM-001',
    );
    expect(loopAllocIssue?.actionable?.code).toBe('AR:PRF:001');
    expect(loopAllocIssue?.actionable?.templateSnippet).toBeDefined();

    const shIssues = new ShellLintAnalyzer().finalize(
        makeContext('scripts/run.sh', '#!/bin/bash\necho $UNQUOTED_VAR\n'),
    );
    expect(shIssues.find((i) => i.rule === 'SH-QUOTE-001')?.actionable).toMatchObject({
        action: 'replace_token',
        code: 'AR:SHL:002',
        templateSnippet: '"$VAR"',
    });
});
