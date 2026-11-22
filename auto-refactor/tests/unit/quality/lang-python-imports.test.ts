/**
 * Module: Unit Tests — Python Import Extraction & Circular-Import Detection
 * File Path: tests/unit/quality/lang-python-imports.test.ts
 * Architecture Role: Key-point suite for the dependency graph's Python branch verifying specifier
 *   resolution, lazy/docstring exclusion, end-to-end `import-cycle` detection, and TS/JS-only
 *   unused-export boundary.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` (`scanAndRender`) and
 *   `dist/core/dependency-graph` (`ModuleDependencyGraph`, `runCyclePass`).
 * Responsibilities:
 *   1. Assert absolute, relative, and package `__init__.py` resolution while ignoring stdlib/3p;
 *   2. Assert function-local lazy imports and docstring code blocks never create graph edges;
 *   3. Assert `scanAndRender` detects real Python cycles and stays silent on lazy/acyclic trees;
 *   4. Assert `runCyclePass` keeps `unused-export` / `unused-module` TS/JS-only.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` directories cleaned in `finally`.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import type { ScanConfig, ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scanAndRender } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { ModuleDependencyGraph, runCyclePass } = requireFromHere(
    '../../../dist/core/dependency-graph',
) as typeof import('../../../src/core/dependency-graph');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [name, content] of Object.entries(files)) {
        const abs = path.join(root, name);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, content, 'utf8');
    }
}

function edgesOf(file: string, content: string): Set<string> {
    const graph = new ModuleDependencyGraph();
    graph.registerFromContent(file, content);
    const entry = graph.getModules().find((mod) => mod.file === file);
    return new Set(entry ? entry.importedModules : []);
}

function moduleSource(symbol: string, importLine = ''): string {
    const head = importLine ? `${importLine}\n\n` : '';
    return `${head}def ${symbol}():\n    return 1\n`;
}

describe('Python Import Extraction & Circular-Import Detection', () => {
    it('resolves module/package specifiers and ignores stdlib, lazy imports, and docstrings', () => {
        const absolute = edgesOf('app/routes/x.py', 'import app.services.bar\n');
        expect(absolute.has('app/services/bar.py')).toBe(true);
        expect(absolute.has('app/services/bar/__init__.py')).toBe(true);

        const relative = edgesOf(
            'app/routes/x.py',
            'from . import local\nfrom ..utils import helper\n',
        );
        expect(relative.has('app/routes/local.py')).toBe(true);
        expect(relative.has('app/utils.py')).toBe(true);
        expect(relative.has('app/utils/helper.py')).toBe(true);

        const packageInit = edgesOf('app/services/__init__.py', 'from app.services import bar\n');
        expect(packageInit.has('app/services/bar.py')).toBe(true);

        const external = edgesOf('app/routes/x.py', 'import os, sys\nfrom flask import Flask\n');
        expect(external.size).toBe(0);

        const lazy = edgesOf(
            'app/lazy.py',
            'def handler():\n    import app.routes.x\n    from app import utils\n    return app.routes.x\n',
        );
        expect(lazy.size).toBe(0);

        const docstring = edgesOf(
            'app/doc.py',
            '"""Example:\n\nimport app.routes.x\nfrom .legacy import thing\n"""\n\nVALUE = 1\n',
        );
        expect(docstring.size).toBe(0);
    });

    it('detects Python import cycles end-to-end while keeping unused-export TS/JS-only', async () => {
        const root = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-pyimports-'));
        const configPath = path.join(root, 'auto-refactor.config.json');
        const reportPath = path.join(root, 'report.json');
        const scanCli = async (): Promise<ScanReport> => {
            const code = await scanAndRender({
                root,
                configFile: configPath,
                format: 'json',
                out: reportPath,
                logLevel: 'silent',
                cache: false,
            });
            expect(code).toBe(0);
            return JSON.parse(fs.readFileSync(reportPath, 'utf8')) as ScanReport;
        };

        try {
            writeFiles(root, {
                'auto-refactor.config.json': JSON.stringify(
                    {
                        include: ['**/*.py'],
                        analyzers: {
                            'dependency-graph': { enabled: true, options: { detectCycles: true } },
                            comments: { enabled: false },
                            governance: { enabled: false },
                        },
                    },
                    null,
                    2,
                ),
                'app/routes/x.py': moduleSource('route_handler', 'from app.utils import helper'),
                'app/utils.py': moduleSource('helper', 'from app.routes.x import route_handler'),
            });

            const cyclic = await scanCli();
            const cycles = cyclic.issues.filter((issue) => issue.rule === 'import-cycle');
            expect(cycles).toHaveLength(1);
            expect(cycles[0].message).toContain('app/routes/x.py');
            expect(cycles[0].message).toContain('app/utils.py');

            writeFiles(root, {
                'app/utils.py':
                    'def helper():\n    from app.routes.x import route_handler\n    return route_handler\n',
            });
            const lazyReport = await scanCli();
            expect(lazyReport.issues.filter((i) => i.rule === 'import-cycle')).toHaveLength(0);

            writeFiles(root, { 'app/utils.py': moduleSource('helper') });
            const acyclic = await scanCli();
            expect(acyclic.issues.filter((i) => i.rule === 'import-cycle')).toHaveLength(0);

            writeFiles(root, { 'app/orphan.py': moduleSource('never_imported') });
            const unusedPass = await runCyclePass(
                {
                    fileMetrics: [{ file: 'app/orphan.py' }, { file: 'app/utils.py' }],
                } as unknown as ScanReport,
                {
                    root,
                    analyzers: {
                        'dependency-graph': {
                            enabled: true,
                            options: { detectCycles: true, detectUnusedExports: true },
                        },
                    },
                } as unknown as ScanConfig,
                { info: () => {} },
            );
            expect(
                unusedPass.issues.filter(
                    (issue) => issue.rule === 'unused-export' || issue.rule === 'unused-module',
                ),
            ).toHaveLength(0);
        } finally {
            fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    });
});
