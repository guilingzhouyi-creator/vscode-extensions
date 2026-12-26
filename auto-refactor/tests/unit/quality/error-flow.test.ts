/**
 * Module: Verification — Error Propagation Chains
 * File Path: tests/unit/quality/error-flow.test.ts
 * Architecture Role: Exercises the error-taxonomy pass through the compiled scan API.
 * Dependencies & Triggers: Vitest, isolated TypeScript fixtures, and the sample analyzer.
 * Responsibilities: Verify grouping, propagation evidence, and default opt-in behavior.
 * Exit Semantics & Design Rationale: Fail on incorrect diagnostics and clean temporary roots.
 */
import { mkdtemp, mkdir, rm, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const { scan } = createRequire(import.meta.url)(
    '../../../dist/api.js',
) as typeof import('../../../src/api');
const PLUGIN = fileURLToPath(new URL('../../../samples/dist/analyzers/no-console.js', import.meta.url));

const FIXTURE = {
    'a.ts': `import { b } from './b';
export function a(): void {
  b();
}
`,
    'b.ts': `import { c } from './c';
export function b(): void {
  if (ready()) {
    throw new Error('ERR_TIMEOUT');
  }
  c();
}
`,
    'c.ts': `import { d } from './d';
export function c(): void {
  d();
}
`,
    'd.ts': `export function d(): void {
  throw new Error('ERR_TIMEOUT');
}
`,
};

/**
 * Scan the same error-raising chain with the pass enabled or left at its default.
 *
 * @param enabled - Whether to enable error propagation explicitly.
 * @returns Findings for the error-propagation rule in the isolated scan report.
 */
async function scanErrorPropagation(enabled: boolean) {
    const root = await mkdtemp(join(tmpdir(), 'ar-errorflow-'));
    try {
        const sourceDir = join(root, 'src');
        await mkdir(sourceDir);
        await Promise.all(
            Object.entries(FIXTURE).map(([file, content]) =>
                writeFile(join(sourceDir, file), content),
            ),
        );
        const configFile = join(root, 'auto-refactor.config.json');
        await writeFile(
            configFile,
            JSON.stringify({
                include: ['**/*.ts'],
                analyzers: {
                    'no-console': { enabled: true },
                    hygiene: { enabled: true, options: enabled ? { errorPropagation: true } : {} },
                },
                customAnalyzers: [
                    {
                        name: 'no-console',
                        module: PLUGIN,
                        enabled: true,
                        signals: ['LITERAL'],
                        track: 'fast',
                    },
                ],
            }),
        );
        const report = await scan({
            root,
            configFile,
            logLevel: 'silent',
            cache: false,
            workers: 1,
        });
        return report.issues.filter((issue) => issue.rule === 'ERR-PRP-001');
    } finally {
        await rm(root, { recursive: true, force: true, maxRetries: 5 });
    }
}

describe('Error propagation', () => {
    it('reports two raisers and the deepest static chain as one finding', async () => {
        const findings = await scanErrorPropagation(true);
        expect(findings).toHaveLength(1);
        expect(findings[0].detail).toMatchObject({
            code: 'ERR_TIMEOUT',
            duplicate: true,
            raisers: ['b', 'd'],
            chain: ['d', 'c', 'b', 'a'],
            hops: 3,
            boundary: 'a',
            boundaryIsEntryPoint: true,
            staticOnly: true,
        });
        expect(findings[0].detail?.raiseSites).toHaveLength(2);
    });

    it('leaves error propagation disabled by default', async () => {
        expect(await scanErrorPropagation(false)).toHaveLength(0);
    });
});
