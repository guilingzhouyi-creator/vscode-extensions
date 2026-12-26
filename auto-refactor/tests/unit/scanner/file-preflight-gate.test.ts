/**
 * Module: Unit Test — 32-Bit AnalyzerBitmask & FilePreflightGate
 * File Path: tests/unit/scanner/file-preflight-gate.test.ts
 * Architecture Role: Verifies 32-bit AnalyzerBitmask bidirectional SSOT mapping, language
 *   extension pruning, domain path gating, Rust fused trigger masking, and safe fallbacks.
 * Dependencies & Triggers: Consumes vitest, analyzer-bitmask, file-preflight-gate, and
 *   rule-codes; executed via `vitest run` or `npm run validate-file-preflight-gate`.
 * Responsibilities:
 *   1. Assert 32-bit bitmask integrity across all 32 built-in analyzers;
 *   2. Assert language extension and domain path masking rules;
 *   3. Assert Rust fused content trigger masking and lineStats parity;
 *   4. Assert bypassPreflight escape hatch and unknown/custom analyzer safe fallback.
 * Exit Semantics & Design Rationale: Deterministic pure unit suite; zero disk writes.
 */

import { describe, expect, it } from 'vitest';
import {
    ALL_ANALYZERS_MASK,
    ANALYZER_NAME_TO_BIT,
    AnalyzerBit,
    BIT_TO_ANALYZER_NAME,
    analyzerMaskToNames,
    analyzerNameToBit,
    analyzerNamesToMask,
    hasAnalyzerBit,
} from '../../../src/core/constants/analyzer-bitmask';
import { BUILTIN_ANALYZERS } from '../../../src/core/constants/rule-codes';
import {
    evaluateFilePreflightMask,
    evaluateFilePreflightWithStats,
    isFileAnalyzerActive,
} from '../../../src/core/scanner/file-preflight-gate';
import type { ScanConfig } from '../../../src/core/types';

function makeConfig(overrides: Partial<ScanConfig> = {}): ScanConfig {
    return { targetDir: 'src', ...overrides } as ScanConfig;
}

describe('AnalyzerBitmask & FilePreflightGate', () => {
    it('maintains 32-bit taxonomy integrity and bidirectional lookup across all 32 analyzers', () => {
        expect(BUILTIN_ANALYZERS).toHaveLength(32);
        expect(ALL_ANALYZERS_MASK | 0).toBe(-1);
        expect(AnalyzerBit.CONSTANTS).toBe(1);
        expect(ANALYZER_NAME_TO_BIT.constants).toBe(1);
        expect(analyzerMaskToNames(ALL_ANALYZERS_MASK)).toHaveLength(32);
        expect(analyzerNamesToMask(BUILTIN_ANALYZERS) | 0).toBe(ALL_ANALYZERS_MASK | 0);

        for (let i = 0; i < BUILTIN_ANALYZERS.length; i++) {
            const name = BUILTIN_ANALYZERS[i];
            const bit = analyzerNameToBit(name);
            expect(bit).not.toBe(0);
            expect(bit).toBe((1 << i) | 0);
            expect(BIT_TO_ANALYZER_NAME[bit]).toBe(name);
            expect(hasAnalyzerBit(ALL_ANALYZERS_MASK, bit)).toBe(true);
        }
    });

    it('masks incompatible language-specific analyzers by file extension', () => {
        const pyMask = evaluateFilePreflightMask('x = 1', 'src/model.py');
        expect(isFileAnalyzerActive(pyMask, 'ts-modern')).toBe(false);
        expect(isFileAnalyzerActive(pyMask, 'rust-modern')).toBe(false);
        expect(isFileAnalyzerActive(pyMask, 'shell-lint')).toBe(false);
        expect(isFileAnalyzerActive(pyMask, 'python-modern')).toBe(true);

        const tsMask = evaluateFilePreflightMask('const x: number = 1;', 'src/model.ts');
        expect(isFileAnalyzerActive(tsMask, 'ts-modern')).toBe(true);
        expect(isFileAnalyzerActive(tsMask, 'python-modern')).toBe(false);
    });

    it('applies domain path masking for gate, test, extension, and script scopes', () => {
        const srcMask = evaluateFilePreflightMask('const a = 1;\n', 'src/math.ts');
        expect(isFileAnalyzerActive(srcMask, 'gate-architecture')).toBe(false);
        expect(isFileAnalyzerActive(srcMask, 'test-modernity')).toBe(false);

        const gateMask = evaluateFilePreflightMask('echo ok\n', 'scripts/audit.sh');
        expect(isFileAnalyzerActive(gateMask, 'gate-architecture')).toBe(true);

        const testMask = evaluateFilePreflightMask('const x = 1;\n', 'tests/unit/sample.test.ts');
        expect(isFileAnalyzerActive(testMask, 'test-modernity')).toBe(true);
        expect(isFileAnalyzerActive(testMask, 'vscode-extension')).toBe(false);
        expect(isFileAnalyzerActive(testMask, 'client-exposure')).toBe(false);

        const scriptDataMask = evaluateFilePreflightMask(
            'const row = JSON.parse(raw);\n',
            'scripts/migrate.ts',
        );
        expect(isFileAnalyzerActive(scriptDataMask, 'data-architecture')).toBe(false);
    });

    it('prunes and activates analyzers via Rust fused content triggers and returns lineStats', () => {
        const cleanMask = evaluateFilePreflightMask('const a = 1;\nconst b = 2;\n', 'src/math.ts');
        expect(isFileAnalyzerActive(cleanMask, 'secrets')).toBe(false);
        expect(isFileAnalyzerActive(cleanMask, 'comments')).toBe(true);

        const secretMask = evaluateFilePreflightMask(
            'const ghp_token = "ghp_1234567890abcdef";',
            'src/config.ts',
        );
        expect(isFileAnalyzerActive(secretMask, 'secrets')).toBe(true);

        const commentContent = '// This is an architectural comment\nconst x = 1;';
        const fused = evaluateFilePreflightWithStats(commentContent, 'src/lib.ts');
        expect(isFileAnalyzerActive(fused.mask, 'comments')).toBe(true);
        expect(fused.lineStats).toEqual({ lines: 2, nonBlankLines: 2 });
    });

    it('retains comment analysis for missing headers in standard and strict modes', () => {
        for (const commentLevel of ['standard', 'strict'] as const) {
            const config = makeConfig({ commentLevel });
            const mask = evaluateFilePreflightMask(
                'const value = 1;\n',
                'src/no_header.ts',
                config,
            );
            expect(isFileAnalyzerActive(mask, 'comments')).toBe(true);
            expect(
                isFileAnalyzerActive(
                    evaluateFilePreflightMask('', 'src/empty.ts', config),
                    'comments',
                ),
            ).toBe(false);
            expect(
                isFileAnalyzerActive(
                    evaluateFilePreflightMask('a document', 'README.md', config),
                    'comments',
                ),
            ).toBe(false);
        }
    });

    it('honors bypassPreflight escape hatch and defaults unknown analyzers to active', () => {
        const cleanCode = 'const a = 1;\nconst b = 2;\n';
        const bypassMask = evaluateFilePreflightMask(
            cleanCode,
            'src/math.ts',
            makeConfig({ bypassPreflight: true }),
        );
        expect(bypassMask).toBe(ALL_ANALYZERS_MASK);

        const bypassWithStats = evaluateFilePreflightWithStats(
            cleanCode,
            'src/math.ts',
            makeConfig({ bypassPreflight: true }),
        );
        expect(bypassWithStats.mask).toBe(ALL_ANALYZERS_MASK);

        expect(isFileAnalyzerActive(0, 'custom-plugin-analyzer')).toBe(true);
        expect(isFileAnalyzerActive(cleanCode.length, 'unregistered-rule-pack')).toBe(true);
    });
});
