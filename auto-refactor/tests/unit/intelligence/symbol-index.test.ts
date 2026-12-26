/**
 * Module: Unit Tests — Cross-File Symbol Index
 * File Path: tests/unit/intelligence/symbol-index.test.ts
 * Architecture Role: Verifies cross-file symbol collection and query resolution across
 *     TypeScript (TS + oxc adapters), Python, materialized vs. lazy-projection traversals,
 *     and top-level projection call capture.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); exercises
 *     `dist/api` (`scan`, `querySymbols`) over isolated temporary fixture trees.
 * Responsibilities:
 *     1. Assert TypeScript & Python scans collect definitions, calls, and cross-file refs;
 *     2. Assert projection mode reports `projection` provenance and captures top-level calls;
 *     3. Assert the oxc parser feeds the shared symbol index cleanly;
 *     4. Assert `querySymbols` resolves definitions and cross-file call sites in both languages.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` fixture roots cleaned in
 *     `afterAll`; invokes compiled `dist/api` via `createRequire` because parser adapters load
 *     native CJS addons dynamically.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';

const requireFromHere = createRequire(import.meta.url);
const { scan, querySymbols } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

type SymbolScanReport = Awaited<ReturnType<typeof scan>>;
type FixtureScanOverrides = Partial<Parameters<typeof scan>[0]> & {
    configOverride?: Record<string, unknown>;
};

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const NO_CONSOLE_PLUGIN = path.resolve(TEST_DIR, '../../../samples/dist/analyzers/no-console.js');
const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

const TS_FILES: Readonly<Record<string, string>> = {
    'src/helper.ts': [
        'export function computeTotal(values: number[]): number {',
        '  return values.reduce((sum, value) => sum + value, 0);',
        '}',
        'export function formatTotal(total: number): string {',
        '  return `total=${total}`;',
        '}',
        '',
    ].join('\n'),
    'src/main.ts': [
        "import { computeTotal, formatTotal } from './helper';",
        '',
        'export function report(values: number[]): string {',
        '  const total = computeTotal(values);',
        '  return formatTotal(total);',
        '}',
        '',
    ].join('\n'),
};

const PY_FILES: Readonly<Record<string, string>> = {
    'app/helper.py': [
        'def compute_total(values):',
        '    return sum(values)',
        '',
        'def format_total(total):',
        '    return f"total={total}"',
        '',
    ].join('\n'),
    'app/main.py': [
        'from app.helper import compute_total, format_total',
        '',
        'def report(values):',
        '    total = compute_total(values)',
        '    return format_total(total)',
        '',
    ].join('\n'),
};

const MATERIALIZED_CONFIG = {
    include: ['**/*.ts', '**/*.py'],
    analyzers: { 'no-console': { enabled: true } },
    customAnalyzers: [
        {
            name: 'no-console',
            module: NO_CONSOLE_PLUGIN,
            enabled: true,
            signals: ['LITERAL'],
            track: 'fast',
        },
    ],
};

/** Create a tracked sandbox directory under the canonical OS temp root. */
function makeSandboxDir(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(SANDBOX_BASE, prefix));
    createdSandboxes.push(dir);
    return dir;
}

/** Materialize fixture files + config into `root` and execute a quiet uncached `scan()`. */
async function runFixtureScan(
    root: string,
    files: Readonly<Record<string, string>>,
    overrides: FixtureScanOverrides = {},
): Promise<SymbolScanReport> {
    const { configOverride, ...scanOptions } = overrides;
    for (const [relPath, content] of Object.entries(files)) {
        const target = path.join(root, relPath);
        fs.mkdirSync(path.dirname(target), { recursive: true });
        fs.writeFileSync(target, content, 'utf8');
    }
    const configFile = path.join(root, 'auto-refactor.config.json');
    fs.writeFileSync(configFile, JSON.stringify(configOverride ?? MATERIALIZED_CONFIG, null, 2));
    return scan({
        root,
        configFile,
        logLevel: 'silent',
        cache: false,
        daemon: 'off',
        workers: 1,
        ...scanOptions,
    });
}

/** Normalize scanned TypeScript metric paths to POSIX separators. */
function collectScannedTsFiles(report: SymbolScanReport): Set<string> {
    return new Set(
        report.fileMetrics
            .map((metric) => metric.file.replace(/\\/g, '/'))
            .filter((filePath) => filePath.endsWith('.ts')),
    );
}

afterAll(() => {
    while (createdSandboxes.length > 0) {
        const dir = createdSandboxes.pop();
        if (!dir) continue;
        const resolved = path.resolve(dir);
        if (!resolved.startsWith(SANDBOX_BASE + path.sep)) continue;
        fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 3, retryDelay: 50 });
    }
});

describe('SymbolIndex multi-language and oxc scans', () => {
    it('collects TypeScript and Python declarations, calls, and cross-file references', async () => {
        const tsRoot = makeSandboxDir('ar-symbols-ts-');
        const pyRoot = makeSandboxDir('ar-symbols-py-');

        const tsReport = await runFixtureScan(tsRoot, TS_FILES);
        const tsIndex = tsReport.summary.symbolIndex;
        expect(tsIndex).toBeDefined();
        expect(tsIndex?.builtFrom).toBe('materialized');
        expect(tsIndex?.definitions).toBeGreaterThanOrEqual(3);
        expect(tsIndex?.references).toBeGreaterThanOrEqual(2);
        expect(tsIndex?.crossFileReferences).toBeGreaterThanOrEqual(2);
        expect(typeof tsIndex?.definitionNames).toBe('number');
        const scannedFiles = collectScannedTsFiles(tsReport);
        expect(scannedFiles.has('src/helper.ts')).toBe(true);
        expect(scannedFiles.has('src/main.ts')).toBe(true);

        const pyReport = await runFixtureScan(pyRoot, PY_FILES);
        expect(pyReport.summary.symbolIndex?.definitions).toBeGreaterThanOrEqual(2);
        expect(pyReport.summary.symbolIndex?.crossFileReferences).toBeGreaterThanOrEqual(2);
    });

    it('populates symbolIndex via the oxc parser adapter', async () => {
        const oxcRoot = makeSandboxDir('ar-symbols-oxc-');
        const oxcReport = await runFixtureScan(oxcRoot, TS_FILES, { parser: 'oxc' });
        const oxcIndex = oxcReport.summary.symbolIndex;
        expect(['materialized', 'projection']).toContain(oxcIndex?.builtFrom);
        expect(oxcIndex?.definitions).toBeGreaterThanOrEqual(3);
    });
});

describe('SymbolIndex projection provenance', () => {
    it('reports projection provenance and captures top-level calls (B2b lock)', async () => {
        const projRoot = makeSandboxDir('ar-symbols-proj-');
        const projReport = await runFixtureScan(projRoot, TS_FILES, {
            configOverride: { include: ['**/*.ts'], analyzers: {} },
        });
        expect(projReport.summary.symbolIndex?.builtFrom).toBe('projection');
        expect(projReport.summary.symbolIndex?.definitions).toBeGreaterThanOrEqual(3);
        expect(projReport.summary.symbolIndex?.references).toBeGreaterThanOrEqual(2);

        const topLevelRoot = makeSandboxDir('ar-symbols-top-');
        const topReport = await runFixtureScan(
            topLevelRoot,
            {
                'src/helper.ts': 'export function bootstrap(): void {}\n',
                'src/index.ts': "import { bootstrap } from './helper';\nbootstrap();\n",
            },
            { configOverride: { include: ['**/*.ts'], analyzers: {} } },
        );
        expect(topReport.summary.symbolIndex?.builtFrom).toBe('projection');
        expect(topReport.summary.symbolIndex?.references).toBeGreaterThanOrEqual(1);
        expect(topReport.summary.symbolIndex?.crossFileReferences).toBeGreaterThanOrEqual(1);
    });
});

describe('SymbolIndex querySymbols resolution API', () => {
    it('resolves definitions and cross-file callers via querySymbols in TS and Python', async () => {
        const tsRoot = makeSandboxDir('ar-qsym-ts-');
        const pyRoot = makeSandboxDir('ar-qsym-py-');
        const tsReport = await runFixtureScan(tsRoot, TS_FILES);
        const pyReport = await runFixtureScan(pyRoot, PY_FILES);

        const tsResolved = await querySymbols('computeTotal', {
            root: tsRoot,
            logLevel: 'silent',
            cache: false,
            workers: 1,
        });
        expect(tsResolved.definitions.map((def) => def.file.replace(/\\/g, '/'))).toContain(
            'src/helper.ts',
        );
        expect(tsResolved.references.map((ref) => ref.file.replace(/\\/g, '/'))).toContain(
            'src/main.ts',
        );
        expect(tsReport.summary.symbolIndex?.definitions).toBeGreaterThanOrEqual(
            tsResolved.definitions.length,
        );

        const pyResolved = await querySymbols('compute_total', {
            root: pyRoot,
            logLevel: 'silent',
            cache: false,
            workers: 1,
        });
        expect(pyResolved.definitions.map((def) => def.file.replace(/\\/g, '/'))).toContain(
            'app/helper.py',
        );
        expect(pyResolved.references.map((ref) => ref.file.replace(/\\/g, '/'))).toContain(
            'app/main.py',
        );
        expect(pyReport.summary.symbolIndex?.definitions).toBeGreaterThanOrEqual(
            pyResolved.definitions.length,
        );
    });
});
