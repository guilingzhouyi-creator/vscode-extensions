/**
 * Module: Unit Tests — TypeScript/JavaScript Modernization Pack
 * File Path: tests/unit/quality/lang-ts-modern.test.ts
 * Architecture Role: Key-point lock for the `ts-modern` language pack exercising `scan()` over
 *   synthetic TS, JS, and `.d.ts` fixtures.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` (`scan`).
 * Responsibilities:
 *   1. Assert all ten `TSM-*` rules fire on canonical shapes and stay silent on literals/comments/lookalikes;
 *   2. Assert type rules skip plain JS and `.d.ts` files are excluded;
 *   3. Assert `ts-modern` is opt-in (default-off);
 *   4. Assert `indexOf` boundary comparison (`>= 0` vs `=== 2`) and `TSM-TYPE-001` property exclusions.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` directories cleaned in `finally`.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());

const ALL_RULE_IDS = [
    'TSM-VAR-001',
    'TSM-REQUIRE-001',
    'TSM-CTOR-001',
    'TSM-ARGS-001',
    'TSM-SPREAD-001',
    'TSM-INCLUDES-001',
    'TSM-SUBSTR-001',
    'TSM-REPLACE-001',
    'TSM-ANY-001',
    'TSM-TYPE-001',
] as const;

const TYPED_RULE_IDS = ['TSM-ANY-001', 'TSM-TYPE-001'] as const;

const POSITIVE = [
    "import { Used, OnlyType, unused } from './helper';",
    '',
    'var legacy = 1;',
    "const loaded = require('./helper');",
    'const list = new Array();',
    'function total() {',
    '  return arguments.length;',
    '}',
    'const merged = Object.assign({}, { a: 1 });',
    "if (name.indexOf('x') !== -1) {",
    '  consume(name);',
    '}',
    'const head = name.substr(0, 2);',
    "const swapped = name.replace('a', 'b');",
    'const loose: any = 1;',
    'const used: Used = makeUsed();',
    'const onlyType: OnlyType = makeOnlyType();',
    'consume(loaded);',
    'consume(list);',
    'consume(merged);',
    'consume(head);',
    'consume(swapped);',
    'consume(loose);',
    'consume(used);',
    'consume(onlyType);',
    'consume(unused);',
    '',
].join('\n');

const NEGATIVE = [
    "import { formatValue, MAX_LIMIT, TierEnum } from './helper';",
    'const text = "var x = 1; // not code";',
    '// var legacy = 2;',
    "/* const loaded = require('helper'); */",
    'const template = `new Array()`;',
    "const regexReplace = name.replace(/a/g, 'b');",
    'const company = 1;',
    'const many = 2;',
    "const message = 'arguments.length and text.substr(0, 1)';",
    'export const entry = { label: formatValue(company), max: MAX_LIMIT, tier: TierEnum.Fast };',
    '',
].join('\n');

const BOUNDARY_FIRES = "const found = name.indexOf('x') >= 0;\n";
const BOUNDARY_SILENT = "const index = name.indexOf('x') === 2;\n";

async function scanFixture(
    files: Record<string, string>,
    analyzers: Record<string, unknown>,
): Promise<Issue[]> {
    const root = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-tsmod-'));
    try {
        for (const [rel, content] of Object.entries(files)) {
            const abs = path.join(root, rel);
            fs.mkdirSync(path.dirname(abs), { recursive: true });
            fs.writeFileSync(abs, content, 'utf8');
        }
        const configFile = path.join(root, 'auto-refactor.config.json');
        fs.writeFileSync(
            configFile,
            JSON.stringify({ include: ['**/*.ts', '**/*.js'], analyzers }, null, 2),
            'utf8',
        );
        const report = await scan({ root, configFile, logLevel: 'silent', cache: false });
        return report.issues.filter((issue) => issue.rule.startsWith('TSM-'));
    } finally {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
}

describe('TypeScript/JavaScript Modernization Pack', () => {
    it('fires all ten TSM rules on positive TS, stays silent on negative/d.ts/opt-out, and scopes JS', async () => {
        const packOn = { 'ts-modern': { enabled: true } };

        const hits = await scanFixture({ 'src/positive.ts': POSITIVE }, packOn);
        const hitIds = [...new Set(hits.map((issue) => issue.rule))].sort();
        expect(hitIds).toEqual([...ALL_RULE_IDS].sort());

        const silent = await scanFixture({ 'src/negative.ts': NEGATIVE }, packOn);
        expect(silent.map((issue) => `${issue.rule}:${issue.location.file}`)).toEqual([]);

        const jsHits = await scanFixture({ 'src/positive.js': POSITIVE }, packOn);
        const jsIdSet = new Set(jsHits.map((issue) => issue.rule));
        for (const typed of TYPED_RULE_IDS) {
            expect(jsIdSet.has(typed)).toBe(false);
        }
        expect([...jsIdSet]).toHaveLength(ALL_RULE_IDS.length - TYPED_RULE_IDS.length);

        const declaration = await scanFixture({ 'src/positive.d.ts': POSITIVE }, packOn);
        expect(declaration).toEqual([]);

        const off = await scanFixture({ 'src/positive.ts': POSITIVE }, {});
        expect(off).toEqual([]);
    });

    it('enforces indexOf >= 0 boundary and excludes runtime property values from TSM-TYPE-001', async () => {
        const packOn = { 'ts-modern': { enabled: true } };

        const boundary = await scanFixture(
            { 'src/boundary-fires.ts': BOUNDARY_FIRES, 'src/boundary-silent.ts': BOUNDARY_SILENT },
            packOn,
        );
        const files = [...new Set(boundary.map((i) => i.location.file.replace(/\\/g, '/')))].sort();
        expect(files).toEqual(['src/boundary-fires.ts']);

        const propValIssues = await scanFixture(
            {
                'src/prop-values.ts': [
                    "import { formatTime, MAX_ITEMS, CacheTier, UnusedType } from './helper';",
                    'export const item = { time: formatTime(10), limit: MAX_ITEMS, tier: CacheTier.Fast };',
                    'export const val: UnusedType = item;',
                ].join('\n'),
            },
            packOn,
        );
        const typeIssues = propValIssues.filter((issue) => issue.rule === 'TSM-TYPE-001');
        expect(typeIssues).toHaveLength(1);
        expect(typeIssues[0].message).toContain('UnusedType');
        expect(typeIssues[0].message).not.toContain('formatTime');
    });
});
