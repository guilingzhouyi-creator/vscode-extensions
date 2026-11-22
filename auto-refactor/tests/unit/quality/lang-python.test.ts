/**
 * Module: Unit Tests — Python Language Adapter Key Points
 * File Path: tests/unit/quality/lang-python.test.ts
 * Architecture Role: Integration suite over the built scanner stack locking the
 *   tree-sitter-python adapter contract (kinds, complexity, literals, metrics, governance).
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` (`scan`, `resolveConfig`).
 * Responsibilities:
 *   1. Assert `.py` files route to Python adapter without `LANG-UNSUPPORTED`;
 *   2. Assert cyclomatic complexity on methods and top-level functions (`Widget.render=5`, `classify=5`);
 *   3. Assert const-bound/trivial numbers stay silent while magic numbers & docstrings follow rules;
 *   4. Assert top-level/export metrics, threshold cascade, and Python governance rules.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` workspaces cleaned in `finally`.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const requireFromHere = createRequire(import.meta.url);
const { scan, resolveConfig } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());

const SAMPLE = `"""Module docstring."""
import os

MAX_RETRIES = 5


${'def'} _private_helper(value):
    """Docstring."""
    return value


${'class'} Widget:
    """Docstring."""

    ${'def'} render(self, items):
        """Docstring."""
        rows = []
        for i in items:
            if i > 0 and i < 10:
                rows.append(i * 2)
            elif i == 0:
                continue
        return rows


${'def'} classify(value, items):
    """Docstring."""
    total = 0
    for i in items:
        if i > value and i < 100:
            total += i * 2
        elif i == 0:
            total -= 1
        else:
            total += 3
    return total
`;

const LONG_MODULE = [
    '"""Long module docstring describing responsibility boundaries."""',
    'import os',
    '',
]
    .concat(Array.from({ length: 45 }, (_, i) => `CONST_${i} = ${i}`))
    .join('\n');

function writeWorkspace(root: string): string {
    fs.writeFileSync(path.join(root, 'sample.py'), SAMPLE, 'utf8');
    fs.writeFileSync(path.join(root, 'long_module.py'), LONG_MODULE, 'utf8');
    fs.mkdirSync(path.join(root, 'package'), { recursive: true });
    fs.writeFileSync(path.join(root, 'package', '__init__.py'), '"""Package marker."""\n', 'utf8');
    const configPath = path.join(root, 'ar.config.json');
    fs.writeFileSync(
        configPath,
        JSON.stringify({
            thresholds: { complexityWarn: 3, complexityFail: 10 },
            analyzers: { comments: { enabled: false } },
        }),
        'utf8',
    );
    return configPath;
}

describe('Python Language Adapter Key Points', () => {
    it('routes .py files, measures complexity/literals/metrics, cascades thresholds, and enforces governance', async () => {
        const root = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-python-'));
        try {
            const configFile = writeWorkspace(root);
            const report = await scan({
                root,
                configFile,
                include: ['sample.py'],
                analyzers: ['complexity', 'constants', 'large-file'],
                cache: false,
                daemon: 'off',
                logLevel: 'silent',
                respectGitignore: false,
                workers: 1,
            });

            expect(report.issues.filter((i) => i.rule === 'LANG-UNSUPPORTED')).toHaveLength(0);

            const complexity = report.issues.filter((i) => i.rule === 'high-complexity');
            const byName = new Map<string, number>(
                complexity.map((i) => [
                    String(i.detail.function),
                    Number(i.detail.cyclomaticComplexity),
                ]),
            );
            expect(byName.get('Widget.render')).toBe(5);
            expect(byName.get('classify')).toBe(5);

            const magicSet = new Set(
                report.issues
                    .filter((i) => i.rule === 'magic-number')
                    .map((i) => String(i.detail.value)),
            );
            for (const expected of ['10', '100', '2', '3']) {
                expect(magicSet.has(expected)).toBe(true);
            }
            expect(magicSet.has('5')).toBe(false);
            expect(magicSet.has('0')).toBe(false);
            expect(magicSet.has('1')).toBe(false);

            expect(report.issues.filter((i) => i.rule === 'duplicate-literal')).toHaveLength(0);
            expect(report.issues.filter((i) => i.rule === 'hardcoded-string')).toHaveLength(0);

            const metric = (report.fileMetrics ?? []).find((m) => m.file === 'sample.py');
            expect(metric).toBeDefined();
            expect(metric?.topLevelDeclarations).toBe(4);
            expect(metric?.exportedSymbols).toBe(3);

            const resolved = resolveConfig({ root, configFile });
            expect(resolved.analyzers.complexity.options?.complexityWarn).toBe(3);
            expect(resolved.analyzers.constants.options?.magicNumberMin).toBe(2);

            const governance = await scan({
                root,
                configFile,
                include: ['package/__init__.py', 'long_module.py'],
                analyzers: ['governance'],
                cache: false,
                daemon: 'off',
                logLevel: 'silent',
                respectGitignore: false,
                workers: 1,
            });
            expect(
                governance.issues.filter(
                    (i) => i.rule === 'GOV-FIL-001' && i.location.file.endsWith('__init__.py'),
                ),
            ).toHaveLength(0);
            expect(
                governance.issues.filter(
                    (i) => i.rule === 'GOV-FIL-002' && i.location.file === 'long_module.py',
                ),
            ).toHaveLength(0);
        } finally {
            fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    });
});
