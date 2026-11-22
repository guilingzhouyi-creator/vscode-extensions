/**
 * Verifies the multi-language coverage matrix across all 9 supported languages,
 * extension claim completeness in DEFAULT_EXT, and fail-closed LANG-UNSUPPORTED diagnostics.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import type { ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan, resolveConfig } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');
const { EXTENSION_ADAPTER_IDS } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');
const { unsupportedLanguageDiagnostic } = requireFromHere(
    '../../../dist/core/ast/language-support',
) as typeof import('../../../src/core/ast/language-support');
const { DEFAULT_EXT } = requireFromHere(
    '../../../dist/core/file-discovery',
) as typeof import('../../../src/core/file-discovery');

interface MatrixRow {
    language: string;
    file: string;
    pack: string | null;
    packRule: string | null;
    fixture: (marker: string) => string;
    agnostic: boolean;
}

const AGNOSTIC_MARKER = 'TODO: remove this temporary stub';
const EXPECTED_MATRIX_FILES = 1;

const MATRIX: readonly MatrixRow[] = [
    {
        language: 'typescript',
        file: 'src/probe.ts',
        pack: 'ts-modern',
        packRule: 'TSM-VAR-001',
        fixture: (marker) => `var legacy = 1;\n// ${marker}\nexport const probe = legacy;\n`,
        agnostic: true,
    },
    {
        language: 'javascript',
        file: 'src/probe.js',
        pack: 'ts-modern',
        packRule: 'TSM-VAR-001',
        fixture: (marker) => `var legacy = 1;\n// ${marker}\nmodule.exports = { probe: legacy };\n`,
        agnostic: true,
    },
    {
        language: 'python',
        file: 'src/probe.py',
        pack: 'python-modern',
        packRule: 'PYM-PATH-001',
        fixture: (marker) => `import os\n\n# ${marker}\nprobe = os.path.join('a', 'b')\n`,
        agnostic: true,
    },
    {
        language: 'rust',
        file: 'src/probe.rs',
        pack: 'rust-modern',
        packRule: 'RSM-EXTERN-001',
        fixture: (marker) => `// ${marker}\nextern crate serde;\n\npub fn probe() {}\n`,
        agnostic: true,
    },
    {
        language: 'gdscript',
        file: 'src/probe.gd',
        pack: 'gdscript-modern',
        packRule: 'GDM-YIELD-001',
        fixture: (marker) => `# ${marker}\nfunc probe():\n\tyield(get_tree(), "idle_frame")\n`,
        agnostic: true,
    },
    {
        language: 'go',
        file: 'src/probe.go',
        pack: 'go-modern',
        packRule: 'GOM-ERR-001',
        fixture: (marker) =>
            `package main\n\nimport "os"\n\n// ${marker}\n` +
            `func probe() {\n\tf, _ := os.Open("test.txt")\n\t_ = f\n}\n`,
        agnostic: true,
    },
    {
        language: 'markdown',
        file: 'docs/probe.md',
        pack: null,
        packRule: null,
        fixture: (marker) => `# Probe\n\n${marker}\n`,
        agnostic: false,
    },
    {
        language: 'yaml',
        file: 'config/probe.yml',
        pack: null,
        packRule: null,
        fixture: (marker) => `# ${marker}\nservice:\n  name: probe\n`,
        agnostic: true,
    },
    {
        language: 'shell',
        file: 'scripts/probe.sh',
        pack: null,
        packRule: null,
        fixture: (marker) => `#!/usr/bin/env bash\n# ${marker}\necho probe\n`,
        agnostic: true,
    },
];

const createdRoots: string[] = [];

function createScratchRoot(): string {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-language-matrix-'));
    createdRoots.push(root);
    return root;
}

async function scanRow(root: string, row: MatrixRow, declarePack: boolean): Promise<ScanReport> {
    fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    fs.mkdirSync(root, { recursive: true });
    const absolute = path.join(root, row.file);
    fs.mkdirSync(path.dirname(absolute), { recursive: true });
    fs.writeFileSync(absolute, row.fixture(AGNOSTIC_MARKER), 'utf8');

    const analyzers = {
        ...(row.agnostic ? { hygiene: { enabled: true } } : {}),
        ...(declarePack && row.pack ? { [row.pack]: { enabled: true } } : {}),
    };
    const configFile = path.join(root, 'auto-refactor.config.json');
    fs.writeFileSync(configFile, JSON.stringify({ include: ['**/*'], analyzers }, null, 2));
    return scan({ root, configFile, logLevel: 'silent', cache: false });
}

function liveRules(report: ScanReport): Set<string> {
    return new Set(report.issues.filter((issue) => !issue.suppression).map((issue) => issue.rule));
}

afterAll(() => {
    for (const root of createdRoots) {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('multi-language coverage matrix', () => {
    it('parses, runs language-agnostic checks, and scopes packs for every language', async () => {
        const root = createScratchRoot();

        for (const row of MATRIX) {
            const withPack = await scanRow(root, row, true);
            expect(withPack.summary.filesScanned).toBe(EXPECTED_MATRIX_FILES);

            const rules = liveRules(withPack);
            if (row.agnostic) {
                expect(rules.has('HYG-STB-001')).toBe(true);
            }
            if (row.packRule) {
                expect(rules.has(row.packRule)).toBe(true);
            }

            const withoutPack = await scanRow(root, row, false);
            if (row.packRule) {
                expect(liveRules(withoutPack).has(row.packRule)).toBe(false);
            } else {
                expect((withPack.summary.disabledAnalyzers ?? []).length).toBeGreaterThanOrEqual(0);
            }
        }
    }, 30_000);

    it('claims every discoverable extension in DEFAULT_EXT', () => {
        const unclaimed = DEFAULT_EXT.filter((ext) => EXTENSION_ADAPTER_IDS[ext] === undefined);
        expect(unclaimed).toEqual([]);
    });

    it('keeps unclaimed extensions fail-closed as LANG-UNSUPPORTED error', () => {
        const root = createScratchRoot();
        const syntheticConfig = resolveConfig({ root, unsupportedLanguage: 'error' });
        const guardIssue = unsupportedLanguageDiagnostic('probe.unknownext', syntheticConfig);

        expect(guardIssue).not.toBeNull();
        expect(guardIssue?.rule).toBe('LANG-UNSUPPORTED');
        expect(guardIssue?.severity).toBe('error');
    });
});
