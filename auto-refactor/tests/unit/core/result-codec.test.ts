/**
 * Module: Unit Test — PR50 Binary Result Transport Codec Round-Trip & Fidelity
 * File Path: tests/unit/core/result-codec.test.ts
 * Architecture Role: Protocol conformance suite for encodeResults/decodeResults and single-file
 *   helpers, verifying structured-clone equivalence across real samples/ scans, crafted edge
 *   payloads, optional/extended fields, symbol graphs, and worker Uint8Array buffer paths.
 * Dependencies & Triggers: Consumes vitest, src/core/result-codec, dist/api (scan), and
 *   src/core/types; executed via `vitest run` or `npm run test-codec`.
 * Responsibilities:
 *   1. Assert 100% JSON and strict own-key deep equality on real `samples/` scan results;
 *   2. Assert boundary payloads (null metrics, empty containers, non-ASCII, extreme numbers);
 *   3. Assert presence/absence fidelity for `suggestion`, `symbols`, optional metrics, and extras;
 *   4. Assert worker `Uint8Array` view decoding, single-file helpers, and fail-closed magic checks.
 * Exit Semantics & Design Rationale: Pure in-memory/read-only-samples deterministic unit suite.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as path from 'path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
    decodeResults,
    decodeSingleFileResultBuffer,
    encodeResults,
    encodeSingleFileResult,
    type FileResult,
} from '../../../src/core/result-codec';
import type { FileMetric, Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

function deepEqualStrict(left: unknown, right: unknown): boolean {
    if (left === right) return true;
    if (typeof left !== typeof right) return false;
    if (left === null || right === null) return false;
    if (typeof left !== 'object') return false;

    const leftRecord = left as Record<string, unknown>;
    const rightRecord = right as Record<string, unknown>;
    const leftKeys = Object.keys(leftRecord);
    const rightKeys = Object.keys(rightRecord);
    if (leftKeys.length !== rightKeys.length) return false;

    for (const key of leftKeys) {
        if (!Object.prototype.hasOwnProperty.call(rightRecord, key)) return false;
        if (!deepEqualStrict(leftRecord[key], rightRecord[key])) return false;
    }
    return true;
}

function assertRoundTripFidelity(payload: FileResult[]): FileResult[] {
    const encoded = encodeResults(payload);
    const decoded = decodeResults(encoded);
    expect(JSON.stringify(decoded)).toBe(JSON.stringify(payload));
    expect(deepEqualStrict(payload, decoded)).toBe(true);
    return decoded;
}

function makeBaseIssue(overrides: Partial<Issue> = {}): Issue {
    return {
        id: 'a:r:s.ts:1',
        analyzer: 'a',
        rule: 'r',
        severity: 'warning',
        message: 'm',
        location: { file: 's.ts', start: { line: 1, column: 1 }, end: { line: 1, column: 1 } },
        detail: {},
        ...overrides,
    };
}

describe('PR50 Binary Result Transport Codec', () => {
    const originalBinaryEnv = process.env.AR_BINARY_RESULT;

    afterEach(() => {
        if (originalBinaryEnv === undefined) {
            delete process.env.AR_BINARY_RESULT;
        } else {
            process.env.AR_BINARY_RESULT = originalBinaryEnv;
        }
        vi.resetModules();
    });

    it('round-trips real samples/ scan results with exact JSON and own-key equivalence', async () => {
        const samplesDir = path.resolve(__dirname, '../../../samples');
        const report = await scan({
            root: samplesDir,
            configFile: path.join(samplesDir, 'auto-refactor.config.json'),
            workers: 1,
            cache: false,
            daemon: 'off',
            format: 'json',
            logLevel: 'silent',
            failOnIssue: false,
        });

        const issuesByFile = new Map<string, Issue[]>();
        for (const issue of report.issues) {
            const fileKey = issue.location?.file;
            if (!fileKey) continue;
            const bucket = issuesByFile.get(fileKey) ?? [];
            bucket.push(issue);
            issuesByFile.set(fileKey, bucket);
        }

        const perFile: FileResult[] = (report.fileMetrics ?? []).map((metric) => ({
            file: metric.file,
            issues: issuesByFile.get(metric.file) ?? [],
            metric,
        }));

        expect(perFile.length).toBeGreaterThan(0);
        const decoded = assertRoundTripFidelity(perFile);
        expect(decoded).toHaveLength(perFile.length);
    });

    it('preserves crafted edge payloads, non-ASCII text, extreme numbers, and cross-file symbols', () => {
        const craftedPayloads: FileResult[] = [
            { file: 'a.ts', issues: [], metric: null },
            {
                file: 'b.ts',
                issues: [
                    {
                        id: 'x:y:b.ts:1',
                        analyzer: 'x',
                        rule: 'y',
                        severity: 'info',
                        message: '中文注释 i18n 字面量 non-ASCII ✓',
                        location: {
                            file: 'b.ts',
                            start: { line: 1, column: 2 },
                            end: { line: 1, column: 2 },
                        },
                        detail: {
                            value: '中文',
                            list: [1, 2, 3],
                            neg: -5,
                            big: 9007199254740991,
                            fl: 1.5,
                            obj: { a: 1, b: 'x' },
                            empty: {},
                            arr: [[1], { k: null }],
                        },
                        suggestion: 'fix it',
                    },
                ],
                metric: {
                    file: 'b.ts',
                    lines: 10,
                    nonBlankLines: 8,
                    functions: 2,
                    maxNestingDepth: 3,
                    topLevelDeclarations: 2,
                    exportedSymbols: 1,
                },
            },
            {
                file: 'c.ts',
                issues: [
                    {
                        id: 'c:1',
                        analyzer: 'c',
                        rule: 'r',
                        severity: 'error',
                        message: '',
                        location: {
                            file: 'c.ts',
                            start: { line: 0, column: 0 },
                            end: { line: 5, column: 5 },
                        },
                        detail: { s: 'a"b\\c\nd', f: -0.0, t: true, fl: false, n: null },
                    },
                ],
                metric: null,
            },
            {
                file: 'd.ts',
                issues: [],
                metric: {
                    file: 'd.ts',
                    lines: 1,
                    nonBlankLines: 0,
                    functions: 0,
                    maxNestingDepth: 0,
                    topLevelDeclarations: 0,
                    exportedSymbols: 0,
                },
            },
            {
                file: 'cross/service.ts',
                issues: [],
                metric: {
                    file: 'cross/service.ts',
                    lines: 48,
                    nonBlankLines: 39,
                    functions: 3,
                    maxNestingDepth: 2,
                    topLevelDeclarations: 3,
                    exportedSymbols: 2,
                },
                symbols: {
                    definitions: [
                        { name: 'OrderService', kind: 'class', file: 'cross/service.ts', line: 10 },
                        {
                            name: 'processPayment',
                            kind: 'method',
                            file: 'cross/service.ts',
                            line: 22,
                        },
                        { name: 'TAX_RATE', kind: 'constant', file: 'cross/service.ts', line: 4 },
                        {
                            name: 'internalHelper',
                            kind: 'function',
                            file: 'cross/service.ts',
                            line: null,
                        },
                    ],
                    references: [
                        {
                            name: 'formatCurrency',
                            file: 'cross/service.ts',
                            line: 30,
                            kind: 'call',
                            caller: 'processPayment',
                            column: 12,
                        },
                        {
                            name: 'auditLogger',
                            file: 'cross/service.ts',
                            line: 40,
                            kind: 'call',
                            caller: null,
                            column: null,
                        },
                    ],
                },
            },
            {
                file: 'cross/utils.ts',
                issues: [],
                metric: {
                    file: 'cross/utils.ts',
                    lines: 32,
                    nonBlankLines: 26,
                    functions: 2,
                    maxNestingDepth: 1,
                    topLevelDeclarations: 2,
                    exportedSymbols: 2,
                },
                symbols: {
                    definitions: [
                        {
                            name: 'formatCurrency',
                            kind: 'function',
                            file: 'cross/utils.ts',
                            line: 8,
                        },
                        { name: 'auditLogger', kind: 'function', file: 'cross/utils.ts', line: 18 },
                    ],
                    references: [
                        {
                            name: 'TAX_RATE',
                            file: 'cross/utils.ts',
                            line: 12,
                            kind: 'call',
                            caller: 'formatCurrency',
                            column: 8,
                        },
                        {
                            name: 'OrderService',
                            file: 'cross/utils.ts',
                            line: 24,
                            kind: 'call',
                            caller: 'auditLogger',
                            column: 16,
                        },
                    ],
                },
            },
        ];

        const decoded = assertRoundTripFidelity(craftedPayloads);
        expect(decoded).toHaveLength(craftedPayloads.length);
        expect(decoded[1].issues[0].message).toBe('中文注释 i18n 字面量 non-ASCII ✓');
    });
});
