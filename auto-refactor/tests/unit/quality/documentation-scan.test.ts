/**
 * Module: Verification — Documentation Scan
 * File Path: tests/unit/quality/documentation-scan.test.ts
 * Architecture Role: Verifies Markdown adapter and analyzer integration via the compiled API.
 * Dependencies & Triggers: Vitest, compiled Auto scan API, and isolated Markdown fixtures.
 * Responsibilities: Check fences, relative links, repeated prose, and clean-document silence.
 * Exit Semantics & Design Rationale: Keep fixed diagnostic counts and remove the temporary root.
 */
import { mkdtemp, mkdir, rm, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, it } from 'vitest';

const { scan } = createRequire(import.meta.url)(
    '../../../dist/api.js',
) as typeof import('../../../src/api');

const CLEAN = [
    '# Clean guide',
    '',
    'See [notes](docs/notes.md) for details, and `docs/notes.md` in code form.',
    '',
    '```bash',
    'npm run gate',
    '```',
    '',
    'One prose sentence lives here and appears exactly once.',
    '',
].join('\n');

const BROKEN = [
    '# Broken guide',
    '',
    'See [gone](docs/missing.md) for details.',
    '',
    '```python',
    'print("never closed")',
    '',
    'This sentence explains the retry policy in one canonical place.',
    '',
    'This sentence explains the retry policy in one canonical place.',
    '',
].join('\n');

it('claims Markdown and detects documentation defects through scan', async () => {
    const root = await mkdtemp(join(tmpdir(), 'ar-docs-'));
    try {
        await mkdir(join(root, 'docs'));
        const configFile = join(root, 'ar.config.json');
        await Promise.all([
            writeFile(join(root, 'docs', 'notes.md'), '# Notes\n'),
            writeFile(join(root, 'clean.md'), CLEAN),
            writeFile(join(root, 'broken.md'), BROKEN),
            writeFile(configFile, '{}'),
        ]);
        const report = await scan({
            root,
            configFile,
            include: ['**/*.md'],
            analyzers: ['docs'],
            cache: false,
            daemon: 'off',
            logLevel: 'silent',
            respectGitignore: false,
            workers: 1,
        });
        expect(report.issues.some((issue) => issue.rule === 'LANG-UNSUPPORTED')).toBe(false);

        const rulesIn = (file: string): string[] =>
            report.issues
                .filter((issue) => issue.location.file === file)
                .map((issue) => issue.rule);
        const brokenRules = rulesIn('broken.md');
        for (const rule of ['DOC-FEN-001', 'DOC-LNK-001', 'DOC-DUP-001']) {
            expect(
                brokenRules.filter((id) => id === rule),
                rule,
            ).toHaveLength(1);
        }
        expect(rulesIn('clean.md')).toEqual([]);
        expect(rulesIn('docs/notes.md')).toEqual([]);
    } finally {
        await rm(root, { recursive: true, force: true, maxRetries: 5 });
    }
});
