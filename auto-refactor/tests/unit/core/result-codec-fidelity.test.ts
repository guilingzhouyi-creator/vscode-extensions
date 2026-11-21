/**
 * Module: Unit Test — PR50 Binary Result Transport Codec Fidelity & Buffer Paths
 * File Path: tests/unit/core/result-codec-fidelity.test.ts
 * Architecture Role: Verifies optional field presence, symbol graphs, worker Uint8Array slicing,
 *   AR_BINARY_RESULT env activation, and fail-closed header validation for result-codec.
 * Dependencies & Triggers: Consumes vitest, src/core/result-codec, src/core/types, worker.ts,
 *   and worker-scheduler.ts; executed via `vitest run` or `npm run test-codec`.
 * Responsibilities:
 *   1. Assert absent vs present optional `suggestion`, `symbols`, `FileMetric`, and extra fields;
 *   2. Assert worker sub-array `Uint8Array` views and single-file encode/decode helpers;
 *   3. Assert fail-closed magic header rejection and AR_BINARY_RESULT module flag binding.
 * Exit Semantics & Design Rationale: Pure deterministic unit suite kept under ELOC envelope.
 */

import * as fs from 'fs';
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

describe('PR50 Binary Result Codec Optional Fidelity & Worker Paths', () => {
    const originalBinaryEnv = process.env.AR_BINARY_RESULT;

    afterEach(() => {
        if (originalBinaryEnv === undefined) {
            delete process.env.AR_BINARY_RESULT;
        } else {
            process.env.AR_BINARY_RESULT = originalBinaryEnv;
        }
        vi.resetModules();
    });

    it('keeps absent suggestion omitted and preserves present suggestion', () => {
        const payload: FileResult[] = [
            {
                file: 's.ts',
                issues: [
                    makeBaseIssue({ id: 'absent' }),
                    makeBaseIssue({ id: 'present', suggestion: 'extract constant' }),
                ],
                metric: null,
            },
        ];

        const decoded = decodeResults(encodeResults(payload));
        expect(JSON.stringify(decoded)).toBe(JSON.stringify(payload));
        expect('suggestion' in decoded[0].issues[0]).toBe(false);
        expect('suggestion' in decoded[0].issues[1]).toBe(true);
        expect(decoded[0].issues[1].suggestion).toBe('extract constant');
    });

    it('preserves symbol graph presence, absence, and deep structure', () => {
        const symbolGraph = {
            definitions: [{ name: 'entryPoint', kind: 'function', file: 'has-sym.ts', line: 1 }],
            references: [
                {
                    name: 'depCall',
                    file: 'has-sym.ts',
                    line: 5,
                    kind: 'call',
                    caller: 'entryPoint',
                    column: 2,
                },
            ],
        };
        const payload: FileResult[] = [
            { file: 'has-sym.ts', issues: [], metric: null, symbols: symbolGraph },
            { file: 'no-sym.ts', issues: [], metric: null },
        ];

        const decoded = decodeResults(encodeResults(payload));
        expect('symbols' in decoded[0]).toBe(true);
        expect(decoded[0].symbols).toEqual(payload[0].symbols);
        expect('symbols' in decoded[1]).toBe(false);
    });

    it('preserves optional FileMetric fields, issue actionable/extra fields, and file extras independently', () => {
        const denseMetric: FileMetric = {
            file: 'dense.ts',
            lines: 24,
            nonBlankLines: 18,
            functions: 2,
            maxNestingDepth: 2,
            topLevelDeclarations: 3,
            exportedSymbols: 1,
            effectiveDensity: 0.75,
            tspr: 0.625,
            por: 0.4,
            columnDensity: 18.25,
            compositeDensity: 0.8125,
            tokensPerEloc: 6.5,
        };
        const sparseMetric: FileMetric = {
            file: 'sparse.ts',
            lines: 5,
            nonBlankLines: 4,
            functions: 1,
            maxNestingDepth: 1,
            topLevelDeclarations: 1,
            exportedSymbols: 0,
        };

        const payload: FileResult[] = [
            {
                file: 'dense.ts',
                issues: [
                    makeBaseIssue({
                        id: 'ext-present',
                        actionable: {
                            action: 'extract_constant',
                            code: 'AR:CONST:001',
                            targetScope: 'module_top_level',
                            targetSymbol: 'RETRY_LIMIT',
                            safeToAutomate: true,
                        },
                        isNew: true,
                        suppression: { reason: 'suppressed-baseline', downgraded: true },
                        adjudicatedTier: 'T1',
                        adjudicatedConfidence: 0.96,
                        correlatedRules: ['NAM-VAG-001'],
                        clusteredInto: 'CONST-MAG-001',
                    }),
                ],
                metric: denseMetric,
                literals: [{ value: 'RETRY_LIMIT', line: 3 }],
                loopSites: [{ line: 10, kind: 'for-of' }],
                graphEdges: [{ from: 'a', to: 'b' }],
            },
            {
                file: 'sparse.ts',
                issues: [makeBaseIssue({ id: 'ext-absent' })],
                metric: sparseMetric,
            },
        ];

        const decoded = decodeResults(encodeResults(payload));
        expect(decoded).toStrictEqual(payload);

        expect(decoded[0].metric?.effectiveDensity).toBe(0.75);
        expect(decoded[0].metric?.tokensPerEloc).toBe(6.5);
        expect('effectiveDensity' in (decoded[1].metric ?? {})).toBe(false);
        expect('tokensPerEloc' in (decoded[1].metric ?? {})).toBe(false);

        expect('actionable' in decoded[0].issues[0]).toBe(true);
        expect(decoded[0].issues[0].isNew).toBe(true);
        expect(decoded[0].issues[0].adjudicatedTier).toBe('T1');
        expect('actionable' in decoded[1].issues[0]).toBe(false);
        expect('isNew' in decoded[1].issues[0]).toBe(false);

        expect('literals' in decoded[0]).toBe(true);
        expect('loopSites' in decoded[0]).toBe(true);
        expect('graphEdges' in decoded[0]).toBe(true);
        expect('literals' in decoded[1]).toBe(false);
        expect('loopSites' in decoded[1]).toBe(false);
        expect('graphEdges' in decoded[1]).toBe(false);
    });

    it('supports worker Uint8Array views, single-file buffers, AR_BINARY_RESULT flag, and invalid magic rejection', async () => {
        const singleFile: FileResult = {
            file: 'worker-item.ts',
            issues: [makeBaseIssue({ id: 'w:1', suggestion: 'inline helper' })],
            metric: null,
        };
        const singleBuffer = encodeSingleFileResult(singleFile);
        const paddedBuffer = Buffer.concat([
            Buffer.from([0xaa, 0xbb]),
            singleBuffer,
            Buffer.from([0xcc]),
        ]);
        const slicedUint8View = new Uint8Array(
            paddedBuffer.buffer,
            paddedBuffer.byteOffset + 2,
            singleBuffer.length,
        );

        expect(decodeResults(slicedUint8View)).toStrictEqual([singleFile]);
        expect(decodeSingleFileResultBuffer(slicedUint8View)).toStrictEqual(singleFile);

        expect(() => decodeResults(Buffer.from('NOPE0000'))).toThrow(/bad magic/);
        expect(() => decodeSingleFileResultBuffer(encodeResults([]))).toThrow(
            /empty single-file payload/,
        );

        process.env.AR_BINARY_RESULT = '1';
        vi.resetModules();
        const enabledCodec = await import('../../../src/core/result-codec');
        expect(enabledCodec.BINARY_RESULT_ENABLED).toBe(true);

        const pkgRoot = path.resolve(__dirname, '../../..');
        const workerSrc = fs.readFileSync(path.join(pkgRoot, 'src/core/worker.ts'), 'utf8');
        const schedulerSrc = fs.readFileSync(
            path.join(pkgRoot, 'src/core/scanner/worker-scheduler.ts'),
            'utf8',
        );
        expect(workerSrc).toContain('BINARY_RESULT_ENABLED');
        expect(workerSrc).toContain('encodeResults(results)');
        expect(schedulerSrc).toContain('decodeResults(');
    });
});
