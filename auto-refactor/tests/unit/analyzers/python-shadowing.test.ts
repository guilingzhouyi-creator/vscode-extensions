/**
 * Module: Unit Test — Python Outer-Scope Shadowing Rule (PYM-SHADOW-001)
 * File Path: tests/unit/analyzers/python-shadowing.test.ts
 * Architecture Role: Integration suite for the `python-modern` analyzer's outer-scope
 *   variable shadowing detection rule (`PYM-SHADOW-001`) via real `scan()`.
 * Dependencies & Triggers: Consumes vitest and dist/api (`scan`); executed via `vitest run`
 *   or `npm run validate-shadowing`.
 * Responsibilities:
 *   1. Assert `PYM-SHADOW-001` flags outer shadowing (params, for-loops, class attrs,
 *      module vars, with-as, except-as, nested functions, imports, async params);
 *   2. Assert zero false positives on if-block assignments, whitelisted names, same-scope
 *      reassignments, and top-level functions;
 *   3. Assert severity (`warning`), message format (`may shadow` / `line`), and `outerLine`.
 * Exit Semantics & Design Rationale: Uses an isolated `os.tmpdir()` workspace cleaned up
 *   unconditionally in `afterAll` with path-jail validation.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue, ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const FIXTURES: Readonly<Record<string, string>> = {
    'shadow_param.py': [
        'def outer():',
        '    value = 42',
        '    def inner(value):',
        '        return value * 2',
        '    return inner(10)',
        '',
    ].join('\n'),
    'shadow_for_loop.py': [
        'item = "module_level"',
        '',
        'def process(items):',
        '    result = []',
        '    for item in items:',
        '        result.append(item)',
        '    return result',
        '',
    ].join('\n'),
    'shadow_class_method.py': [
        'class Counter:',
        '    count = 0',
        '    name = "counter"',
        '',
        '    def update(self, name):',
        '        self.count += 1',
        '        return name',
        '',
    ].join('\n'),
    'shadow_module_var.py': [
        'config = {"debug": True}',
        '',
        'def load_config(path):',
        '    config = {}',
        '    with open(path) as fh:',
        '        config = ' + 'eval' + '(fh.read())',
        '    return config',
        '',
    ].join('\n'),
    'no_shadow_if_block.py': [
        'def check(flag):',
        '    result = "default"',
        '    if flag:',
        '        result = "enabled"',
        '    return result',
        '',
    ].join('\n'),
    'no_shadow_whitelist.py': [
        'def outer():',
        '    self = "something"',
        '    _ = "discard"',
        '    i = 0',
        '    e = None',
        '    f = "file"',
        '    def inner(self, _, i, e, f):',
        '        return self, _, i, e, f',
        '    return inner',
        '',
    ].join('\n'),
    'no_shadow_reassign.py': [
        'def compute():',
        '    total = 0',
        '    total = total + 1',
        '    total += 1',
        '    return total',
        '',
    ].join('\n'),
    'shadow_with_as.py': [
        'handle = "outer_handle"',
        '',
        'def read_files(paths):',
        '    results = []',
        '    for p in paths:',
        '        with open(p) as handle:',
        '            results.append(handle.read())',
        '    return results',
        '',
    ].join('\n'),
    'shadow_except_as.py': [
        'error = "module_error"',
        '',
        'def safe_div(a, b):',
        '    try:',
        '        return a / b',
        '    except ZeroDivisionError as error:',
        '        return str(error)',
        '',
    ].join('\n'),
    'shadow_nested_func.py': [
        'helper = "module_level"',
        '',
        'def outer():',
        '    def helper():',
        '        return 42',
        '    return helper()',
        '',
    ].join('\n'),
    'shadow_import_local.py': [
        'import json',
        '',
        'def parse(data):',
        '    json = "not the module"',
        '    return json',
        '',
    ].join('\n'),
    'no_shadow_top_level.py': [
        'def greet(name):',
        '    message = f"Hello, {name}"',
        '    return message',
        '',
    ].join('\n'),
    'shadow_async_param.py': [
        'async def fetch(session):',
        '    url = "https://api.example.com"',
        '    async def inner(url):',
        '        return await session.get(url)',
        '    return await inner(url)',
        '',
    ].join('\n'),
};

const EXPECTED_POSITIVE_SCENARIOS: ReadonlyArray<{
    file: string;
    shadowedName: string;
    expectedOuterLine?: number;
}> = [
    { file: 'shadow_param.py', shadowedName: 'value', expectedOuterLine: 2 },
    { file: 'shadow_for_loop.py', shadowedName: 'item' },
    { file: 'shadow_class_method.py', shadowedName: 'name' },
    { file: 'shadow_module_var.py', shadowedName: 'config' },
    { file: 'shadow_with_as.py', shadowedName: 'handle' },
    { file: 'shadow_except_as.py', shadowedName: 'error' },
    { file: 'shadow_nested_func.py', shadowedName: 'helper' },
    { file: 'shadow_import_local.py', shadowedName: 'json' },
    { file: 'shadow_async_param.py', shadowedName: 'url' },
];

async function scanShadowWorkspace(): Promise<{ sandboxDir: string; report: ScanReport }> {
    const baseDir = fs.realpathSync(os.tmpdir());
    const sandboxDir = fs.mkdtempSync(path.join(baseDir, 'ar-shadow-'));
    for (const [fileName, content] of Object.entries(FIXTURES)) {
        fs.writeFileSync(path.join(sandboxDir, fileName), content, 'utf8');
    }
    const configFile = path.join(sandboxDir, 'ar.config.json');
    fs.writeFileSync(configFile, JSON.stringify({}), 'utf8');

    const report = await scan({
        root: sandboxDir,
        configFile,
        include: ['**/*.py'],
        analyzers: ['python-modern'],
        cache: false,
        daemon: 'off',
        logLevel: 'silent',
        respectGitignore: false,
        workers: 1,
    });
    return { sandboxDir, report };
}

function cleanupShadowWorkspace(sandboxDir: string): void {
    if (!sandboxDir) return;
    const resolved = path.resolve(sandboxDir);
    const baseDir = fs.realpathSync(os.tmpdir());
    if (
        !resolved.trim() ||
        resolved === path.parse(resolved).root ||
        path.dirname(resolved) !== baseDir ||
        !path.basename(resolved).startsWith('ar-shadow-') ||
        fs.lstatSync(resolved).isSymbolicLink()
    ) {
        throw new Error(`Refusing unsafe fixture cleanup for ${resolved}`);
    }
    fs.rmSync(resolved, { recursive: true, force: true });
}

function findShadowIssuesIn(report: ScanReport, file: string): Issue[] {
    return report.issues.filter(
        (issue) => issue.rule === 'PYM-SHADOW-001' && issue.location.file === file,
    );
}

function assertPositiveScenarioHit(
    report: ScanReport,
    scenario: { file: string; shadowedName: string; expectedOuterLine?: number },
): number {
    const hits = findShadowIssuesIn(report, scenario.file);
    expect(hits.length).toBeGreaterThanOrEqual(1);
    const hitNames = new Set(hits.map((hit) => hit.detail.name));
    expect(hitNames.has(scenario.shadowedName)).toBe(true);
    if (scenario.expectedOuterLine !== undefined) {
        expect(hits[0].detail.outerLine).toBe(scenario.expectedOuterLine);
    }
    return hits.length;
}

describe('Python Outer-Scope Shadowing Rule (PYM-SHADOW-001)', () => {
    let sandboxDir = '';
    let report: ScanReport;

    beforeAll(async () => {
        const workspace = await scanShadowWorkspace();
        sandboxDir = workspace.sandboxDir;
        report = workspace.report;
    });

    afterAll(() => {
        cleanupShadowWorkspace(sandboxDir);
    });

    it('flags outer-scope shadowing across params, loops, classes, modules, bindings, imports, and async', () => {
        let totalMatched = 0;
        for (const scenario of EXPECTED_POSITIVE_SCENARIOS) {
            totalMatched += assertPositiveScenarioHit(report, scenario);
        }
        expect(totalMatched).toBeGreaterThanOrEqual(EXPECTED_POSITIVE_SCENARIOS.length);
    });

    it('suppresses non-shadowing patterns (if-block, whitelisted names, reassignments, top-level)', () => {
        expect(findShadowIssuesIn(report, 'no_shadow_if_block.py')).toHaveLength(0);
        expect(findShadowIssuesIn(report, 'no_shadow_whitelist.py')).toHaveLength(0);
        expect(findShadowIssuesIn(report, 'no_shadow_reassign.py')).toHaveLength(0);
        expect(findShadowIssuesIn(report, 'no_shadow_top_level.py')).toHaveLength(0);
    });

    it('emits warning severity and outer-line message metadata on shadowing findings', () => {
        const allShadow = report.issues.filter((issue) => issue.rule === 'PYM-SHADOW-001');
        expect(allShadow.length).toBeGreaterThan(0);
        const firstHit = allShadow[0];
        expect(firstHit.severity).toBe('warning');
        expect(firstHit.message).toContain('may shadow');
        expect(firstHit.message).toContain('line');
        expect(typeof firstHit.detail.outerLine).toBe('number');
        expect(firstHit.detail.outerLine).toBeGreaterThan(0);
    });
});
