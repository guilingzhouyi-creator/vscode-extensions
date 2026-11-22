/**
 * Verifies the YAML structured-data adapter discovery, zero-AST-node invariant,
 * fail-closed guard compliance, raw-line rule scanning, and `.yml`/`.yaml` parity.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import type { ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { DEFAULT_EXT } = requireFromHere(
    '../../../dist/core/file-discovery',
) as typeof import('../../../src/core/file-discovery');
const { EXTENSION_ADAPTER_IDS } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');
const { DataAdapter } = requireFromHere(
    '../../../dist/core/ast/data-adapter',
) as typeof import('../../../src/core/ast/data-adapter');
const { NodeKind } = requireFromHere(
    '../../../dist/core/ast/multilang',
) as typeof import('../../../src/core/ast/multilang');

const RULE_UNSUPPORTED = 'LANG-UNSUPPORTED';
const RULE_SECRET = 'secret-detected';
const CREDENTIAL_LINE = 8;
const EXPECTED_YAML_FILES = 1;

const WORKFLOW_FIXTURE = [
    'name: fixture',
    'on: push',
    'jobs:',
    '  build:',
    '    runs-on: ubuntu-latest',
    '    steps:',
    '      - run: echo "Gate 3 passed"',
    '      - run: echo "' + ['AKIA', 'IOSFODNN7EXAMPLE'].join('') + '"',
    '',
].join('\n');

const createdRoots: string[] = [];

function scratchWithYaml(fileName: string): string {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-yaml-'));
    createdRoots.push(root);
    fs.writeFileSync(path.join(root, fileName), WORKFLOW_FIXTURE, 'utf8');
    return root;
}

function scanRoot(root: string): Promise<ScanReport> {
    return scan({
        root,
        include: ['**/*.yml', '**/*.yaml'],
        exclude: [],
        cache: false,
        daemon: 'off',
        logLevel: 'silent',
        respectGitignore: false,
        unsupportedLanguage: 'error',
    });
}

afterAll(() => {
    for (const root of createdRoots) {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('YAML structured-data adapter', () => {
    it('discovers both YAML extensions and maps both to the yaml adapter', () => {
        expect(DEFAULT_EXT).toContain('.yml');
        expect(DEFAULT_EXT).toContain('.yaml');
        expect(EXTENSION_ADAPTER_IDS['.yml']).toBe('yaml');
        expect(EXTENSION_ADAPTER_IDS['.yaml']).toBe('yaml');
    });

    it('exposes only a SourceFile root node and fabricates no child AST nodes', () => {
        const adapter = new DataAdapter();
        const ast = adapter.parse(WORKFLOW_FIXTURE, 'fixture.yml');
        const root = adapter.root(ast);

        expect(adapter.children(root)).toEqual([]);
        expect(root.kind).toBe(NodeKind.SourceFile);
    });

    it('scans a YAML workflow without emitting LANG-UNSUPPORTED', async () => {
        const root = scratchWithYaml('workflow.yml');
        const report = await scanRoot(root);
        const unsupported = report.issues.filter((issue) => issue.rule === RULE_UNSUPPORTED);

        expect(report.summary.filesScanned).toBe(EXPECTED_YAML_FILES);
        expect(unsupported).toEqual([]);
    });

    it('judges raw YAML text lines so text-oriented secret detection still fires', async () => {
        const root = scratchWithYaml('workflow.yml');
        const report = await scanRoot(root);
        const onCredentialLine = report.issues.filter(
            (issue) =>
                issue.location.file === 'workflow.yml' &&
                issue.location.start.line === CREDENTIAL_LINE,
        );

        expect(onCredentialLine.length).toBeGreaterThan(0);
        expect(onCredentialLine.some((issue) => issue.rule === RULE_SECRET)).toBe(true);
    });

    it('produces identical scan counts and issue totals for .yml and .yaml', async () => {
        const ymlRoot = scratchWithYaml('workflow.yml');
        const yamlRoot = scratchWithYaml('workflow.yaml');
        const [ymlReport, yamlReport] = await Promise.all([scanRoot(ymlRoot), scanRoot(yamlRoot)]);

        expect(ymlReport.summary.filesScanned).toBe(EXPECTED_YAML_FILES);
        expect(yamlReport.summary.filesScanned).toBe(EXPECTED_YAML_FILES);
        expect(ymlReport.issues.length).toBe(yamlReport.issues.length);
    });
});
