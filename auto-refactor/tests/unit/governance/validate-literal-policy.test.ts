/**
 * Module: Unit Tests — Literal Policy Layers (constants analyzer)
 * File Path: tests/unit/governance/validate-literal-policy.test.ts
 * Architecture Role: Verifies three-layer literal policy precedence: per-analyzer
 *   `ignoreLiterals`, global `thresholds.ignoreLiterals`, `duplicateLiteralThreshold`,
 *   and `classifyLiterals` / `classifyLiteral` delimiter exemptions.
 * Dependencies & Triggers: Imports scan (src/api) and classifyLiteral; executed under vitest.
 * Responsibilities:
 *   1. Assert baseline duplicate-literal reports both '/' and 'warning'.
 *   2. Assert per-analyzer, global threshold cascade, and per-analyzer override precedence.
 *   3. Assert duplicateLiteralThreshold, classifyLiterals, and classifyLiteral delimiters.
 * Exit Semantics & Design Rationale: Isolated os.tmpdir() sandbox cleaned in afterAll.
 */

import * as fs from 'fs';
import { createRequire } from 'node:module';
import * as os from 'os';
import * as path from 'path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { classifyLiteral } from '../../../src/core/governance/semantic-literals';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const FIXTURE_SOURCE = [
    'export function classify(mode: string): string {',
    "    if (mode === '/') return '/';",
    "    if (mode === 'warning') return 'warning';",
    "    if (mode === 'info') return 'warning';",
    "    return '/';",
    '}',
    '',
].join('\n');

function makeBaseConfig(): Record<string, unknown> {
    return {
        include: ['src/**/*.ts'],
        analyzers: {
            constants: { enabled: true },
            'large-file': { enabled: false },
            complexity: { enabled: false },
            governance: { enabled: false },
            comments: { enabled: false },
            security: { enabled: false },
            secrets: { enabled: false },
            architecture: { enabled: false },
            performance: { enabled: false },
            hygiene: { enabled: false },
            simplify: { enabled: false },
        },
    };
}

async function collectLiteralFindings(
    root: string,
    configName: string,
    config: Record<string, unknown>,
): Promise<string[]> {
    const configFile = path.join(root, configName);
    fs.writeFileSync(configFile, JSON.stringify(config, null, 2));
    const report = await scan({ root, configFile, logLevel: 'silent', cache: false });
    return report.issues
        .filter((issue) => issue.rule === 'duplicate-literal')
        .map((issue) => String(issue.detail?.value ?? ''))
        .sort();
}

describe('Literal Policy Layers (constants analyzer)', () => {
    let sandboxRoot = '';

    beforeAll(() => {
        sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-literal-policy-test-'));
        fs.mkdirSync(path.join(sandboxRoot, 'src'), { recursive: true });
        fs.writeFileSync(path.join(sandboxRoot, 'src', 'dup.ts'), FIXTURE_SOURCE);
    });

    afterAll(() => {
        if (!sandboxRoot) {
            return;
        }
        const resolvedTmp = path.resolve(os.tmpdir());
        const resolvedRoot = path.resolve(sandboxRoot);
        if (resolvedRoot.startsWith(resolvedTmp) && resolvedRoot !== resolvedTmp) {
            fs.rmSync(resolvedRoot, { recursive: true, force: true });
        }
    });

    it('honors baseline, per-analyzer, global threshold cascade, and override precedence', async () => {
        const baseline = await collectLiteralFindings(sandboxRoot, 'c1.json', makeBaseConfig());
        expect(baseline).toEqual(["'/'", "'warning'"]);

        const base = makeBaseConfig();
        const analyzersMap = base.analyzers as Record<string, unknown>;
        const perAnalyzer = await collectLiteralFindings(sandboxRoot, 'c2.json', {
            ...base,
            analyzers: {
                ...analyzersMap,
                constants: { enabled: true, options: { ignoreLiterals: ['/', "'warning'"] } },
            },
        });
        expect(perAnalyzer).toEqual([]);

        const globalLayer = await collectLiteralFindings(sandboxRoot, 'c3.json', {
            ...makeBaseConfig(),
            thresholds: { ignoreLiterals: ['warning'] },
        });
        expect(globalLayer).toEqual(["'/'"]);

        const precedenceBase = makeBaseConfig();
        const precedence = await collectLiteralFindings(sandboxRoot, 'c4.json', {
            ...precedenceBase,
            thresholds: { ignoreLiterals: ['/'] },
            analyzers: {
                ...(precedenceBase.analyzers as Record<string, unknown>),
                constants: { enabled: true, options: { ignoreLiterals: ['warning'] } },
            },
        });
        expect(precedence).toEqual(["'/'"]);
    });

    it('enforces duplicateLiteralThreshold and classifyLiterals delimiter exemptions', async () => {
        const threshold = await collectLiteralFindings(sandboxRoot, 'c5.json', {
            ...makeBaseConfig(),
            thresholds: { duplicateLiteralThreshold: 5 },
        });
        expect(threshold).toEqual([]);

        const classified = await collectLiteralFindings(sandboxRoot, 'c6.json', {
            ...makeBaseConfig(),
            classifyLiterals: true,
        });
        expect(classified).toEqual(["'warning'"]);

        for (const escape of ['\\n', '\\r', '\\t', '\\r\\n']) {
            expect(classifyLiteral(`'${escape}'`, false).isReasonable).toBe(true);
        }
        for (const fence of ['"""', "'''"]) {
            expect(classifyLiteral(`'${fence}'`, false).isReasonable).toBe(true);
        }
        expect(classifyLiteral("'warning'", false).isReasonable).toBe(false);
    });
});
