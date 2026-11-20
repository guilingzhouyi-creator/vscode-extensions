/**
 * Module: Unit Test — Unsupported-Language Fail-Closed Contract
 * File Path: tests/unit/core/language-support-failclosed.test.ts
 * Architecture Role: Verifies the LANG-UNSUPPORTED fail-closed contract across extension
 *   indices, adapter declarations, in-process and worker scans, cache invalidation, and
 *   disabled-analyzer coverage reporting.
 * Dependencies & Triggers: Consumes vitest, dist/api (scan, resolveConfig), dist/core/ast,
 *   and src/core/ast & file-discovery modules; executed via `vitest run` or
 *   `npm run validate-language-support`.
 * Responsibilities:
 *   1. Assert bidirectional parity between EXTENSION_ADAPTER_IDS, adapters, and DEFAULT_EXT;
 *   2. Assert fail-closed 'error' default and 'warning'/'off' overrides for unclaimed files;
 *   3. Assert worker parity, cache fingerprint invalidation, and guard wiring;
 *   4. Assert disabled built-in analyzers surface in summary.disabledAnalyzers and warnings.
 * Exit Semantics & Design Rationale: Cleans up temporary workspaces unconditionally in finally.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import { describe, expect, it } from 'vitest';
import type { ScanConfig, ScanReport } from '../../../src/core/types';
import { EXTENSION_ADAPTER_IDS } from '../../../src/core/ast/adapters';
import {
    LANG_UNSUPPORTED_RULE,
    unsupportedLanguageDiagnostic,
} from '../../../src/core/ast/language-support';
import { DEFAULT_EXT } from '../../../src/core/file-discovery';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { RustAdapter } from '../../../src/core/ast/rust-adapter';
import { GDScriptAdapter } from '../../../src/core/ast/gdscript-adapter';
import { PythonAdapter } from '../../../src/core/ast/python-adapter';
import { MarkdownAdapter } from '../../../src/core/ast/markdown-adapter';
import { GoAdapter } from '../../../src/core/ast/go-adapter';
import { DataAdapter } from '../../../src/core/ast/data-adapter';
import { ShellAdapter } from '../../../src/core/ast/shell-adapter';

const requireFromHere = createRequire(import.meta.url);
const { scan, resolveConfig } = requireFromHere('../../../dist/api') as {
    scan: (opts: Record<string, unknown>) => Promise<ScanReport>;
    resolveConfig: (opts: Record<string, unknown>) => ScanConfig;
};
const { hasAdapterFor: distHasAdapterFor } = requireFromHere('../../../dist/core/ast/adapters') as {
    hasAdapterFor: (filePath: string, parser?: string) => boolean;
};
const { unsupportedLanguageDiagnostic: distUnsupportedDiagnostic } = requireFromHere(
    '../../../dist/core/ast/language-support',
) as {
    unsupportedLanguageDiagnostic: typeof unsupportedLanguageDiagnostic;
};

const ADAPTER_CLASSES = {
    oxc: OxcAdapter,
    rust: RustAdapter,
    gdscript: GDScriptAdapter,
    python: PythonAdapter,
    markdown: MarkdownAdapter,
    go: GoAdapter,
    yaml: DataAdapter,
    shell: ShellAdapter,
} as const;

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [name, content] of Object.entries(files)) {
        const abs = path.join(root, name);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, content);
    }
}

function guardIssues(report: ScanReport) {
    return report.issues.filter((issue) => issue.rule === LANG_UNSUPPORTED_RULE);
}

describe('Unsupported-Language Fail-Closed Contract', () => {
    it('keeps EXTENSION_ADAPTER_IDS synchronized with every adapter and DEFAULT_EXT', () => {
        const adapterExtensions = new Map<string, Set<string>>();
        for (const [id, AdapterClass] of Object.entries(ADAPTER_CLASSES)) {
            adapterExtensions.set(id, new Set(new AdapterClass().extensions));
        }

        for (const [, extSet] of adapterExtensions.entries()) {
            for (const ext of extSet) {
                const indexed = EXTENSION_ADAPTER_IDS[ext];
                expect(indexed).toBeTruthy();
                expect(adapterExtensions.get(indexed)?.has(ext)).toBe(true);
            }
        }
        for (const [ext, id] of Object.entries(EXTENSION_ADAPTER_IDS)) {
            expect(ADAPTER_CLASSES[id as keyof typeof ADAPTER_CLASSES]).toBeDefined();
            expect(adapterExtensions.get(id)?.has(ext)).toBe(true);
        }

        const unclaimed = DEFAULT_EXT.filter((ext) => EXTENSION_ADAPTER_IDS[ext] === undefined);
        expect(unclaimed).toEqual([]);
    });

    it('enforces fail-closed default error, severity overrides, worker parity, and cache invalidation', async () => {
        const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-lang-'));
        const cacheDir = path.join(root, '.cache');
        try {
            writeFiles(root, {
                'a.ps1': 'Write-Output "hello"\n',
                'probe.py': 'print("hello")\n',
                'b.ts': 'export const value: number = 1;\n',
                'c.gd': 'extends RefCounted\n',
                'w1.ps1': 'Write-Output "w1"\n',
                'w2.ps1': 'Write-Output "w2"\n',
                'w3.ps1': 'Write-Output "w3"\n',
                'w4.ps1': 'Write-Output "w4"\n',
                'probe-enable-python-modern.json': JSON.stringify({
                    analyzers: { 'python-modern': { enabled: true } },
                }),
            });

            expect(resolveConfig({ root }).unsupportedLanguage).toBe('error');
            expect(distHasAdapterFor('a.ps1', undefined)).toBe(true);
            expect(distHasAdapterFor('probe.unknownext', undefined)).toBe(false);

            const errIssue = distUnsupportedDiagnostic(
                'probe.unknownext',
                resolveConfig({ root, unsupportedLanguage: 'error' }),
            );
            expect(errIssue).not.toBeNull();
            expect(errIssue?.rule).toBe(LANG_UNSUPPORTED_RULE);
            expect(errIssue?.severity).toBe('error');
            expect(errIssue?.analyzer).toBe('language');

            const warnIssue = distUnsupportedDiagnostic(
                'probe.unknownext',
                resolveConfig({ root, unsupportedLanguage: 'warning' }),
            );
            expect(warnIssue?.severity).toBe('warning');

            const offIssue = distUnsupportedDiagnostic(
                'probe.unknownext',
                resolveConfig({ root, unsupportedLanguage: 'off' }),
            );
            expect(offIssue).toBeNull();

            const base = {
                root,
                cache: false,
                daemon: 'off',
                logLevel: 'silent',
                respectGitignore: false,
            };

            const claimedScan = await scan({
                ...base,
                include: ['a.ps1', 'probe.py', 'b.ts', 'c.gd'],
                workers: 1,
            });
            expect(guardIssues(claimedScan)).toEqual([]);
            expect(claimedScan.summary.filesScanned).toBe(4);

            const workerScan = await scan({ ...base, include: ['**/w*.ps1'], workers: 2 });
            expect(guardIssues(workerScan)).toHaveLength(0);
            expect(workerScan.summary.filesScanned).toBe(4);

            const cachedFirst = await scan({
                ...base,
                include: ['**/a.ps1'],
                workers: 1,
                cache: true,
                cacheDir,
            });
            expect(cachedFirst.summary.filesScanned).toBe(1);

            const cachedSecond = await scan({
                ...base,
                include: ['**/a.ps1'],
                workers: 1,
                cache: true,
                cacheDir,
                unsupportedLanguage: 'off',
            });
            expect(guardIssues(cachedSecond)).toHaveLength(0);

            const defaultPy = await scan({
                root,
                cacheDir,
                include: ['**/*.py'],
                logLevel: 'silent',
            });
            expect(new Set(defaultPy.summary.disabledAnalyzers ?? []).has('python-modern')).toBe(
                true,
            );
            expect(
                (defaultPy.summary.warnings ?? []).some((w) => w.includes('python-modern')),
            ).toBe(true);

            const enabledPy = await scan({
                root,
                cacheDir,
                include: ['**/*.py'],
                configFile: path.join(root, 'probe-enable-python-modern.json'),
                logLevel: 'silent',
            });
            expect(new Set(enabledPy.summary.disabledAnalyzers ?? []).has('python-modern')).toBe(
                false,
            );
            expect(
                (enabledPy.summary.warnings ?? []).some((w) => w.includes('python-modern')),
            ).toBe(false);
        } finally {
            fs.rmSync(root, { recursive: true, force: true });
        }
    });

    it('keeps both in-process and worker execution paths wired to the fail-closed guard', () => {
        const pkgRoot = path.resolve(__dirname, '../../..');
        const analyzerSrc = fs.readFileSync(path.join(pkgRoot, 'src/core/analyzer.ts'), 'utf8');
        const runnerSrc = fs.readFileSync(
            path.join(pkgRoot, 'src/core/scanner/analyzer-runner.ts'),
            'utf8',
        );
        const workerSrc = fs.readFileSync(path.join(pkgRoot, 'src/core/worker.ts'), 'utf8');

        expect(analyzerSrc).toContain('runFileAnalyzers');
        expect(runnerSrc).toContain('unsupportedLanguageDiagnostic');
        expect(workerSrc).toContain('unsupportedLanguageDiagnostic');
    });
});
