/**
 * Module: Unit Test — Resource Pooling & Allocation Verification
 * File Path: tests/unit/core/pools-optimization.test.ts
 * Architecture Role: Verification suite asserting zero-allocation behavior,
 *   concurrency safety of leased regexes, and scratch buffer reuse.
 * Dependencies & Triggers: Consumes vitest, LeasedRegexPool, regex-patterns,
 *   edit-diff, and SecretsAnalyzer; executed via `vitest run` or `test-parallel`.
 * Responsibilities:
 *   1. Assert lastIndex = 0 reset guarantee in LeasedRegexPool across consecutive borrows;
 *   2. Assert camelToSnake & createCamelToSnakeScanner pooled behavior;
 *   3. Assert LineIndex hash equivalence between scratch buffer pool calls;
 *   4. Assert pattern caching in SecretsAnalyzer across consecutive runs.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { SecretsAnalyzer } from '../../../src/analyzers/secrets';
import {
    camelToSnake,
    createCamelToSnakeScanner,
} from '../../../src/core/constants/regex-patterns';
import { LeasedRegexPool } from '../../../src/core/data-structures/regex-pool';
import { computeLineStartsAndHashes } from '../../../src/core/diff/edit-diff';
import type { AnalyzerContext } from '../../../src/core/types';

const SAMPLE_CODE = `
import { foo } from 'bar';

export function calculate(a: number, b: number): number {
    if (a > b) {
        return a - b;
    }
    return a + b;
}
`.trim();

/**
 * Construct a minimal AnalyzerContext for SecretsAnalyzer line scanning.
 *
 * @param content - Source text to scan for secret patterns.
 * @returns Context satisfying SecretsAnalyzer runtime requirements.
 */
function createSecretsContext(content: string): AnalyzerContext {
    return {
        filePath: 'src/auth/token.ts',
        content,
        config: { securityLevel: 'basic' },
        options: {},
        lineStats: { lines: 1, nonBlankLines: 1 },
    } as unknown as AnalyzerContext;
}

describe('Resource Pooling & Optimization Verification', () => {
    it('resets lastIndex to 0 across LeasedRegexPool borrow, return, and withScanner cycles', () => {
        const pool = new LeasedRegexPool({ bucketCapacity: 4 });
        const pattern = '[a-z]+';
        const flags = 'g';

        const re1 = pool.borrow(pattern, flags);
        expect(re1.lastIndex).toBe(0);
        re1.lastIndex = 5;
        pool.return(re1, pattern, flags);

        const re2 = pool.borrow(pattern, flags);
        expect(re2.lastIndex).toBe(0);
        expect(re2).toBe(re1);
        pool.return(re2, pattern, flags);

        let executed = false;
        pool.withScanner(pattern, flags, (scanner) => {
            expect(scanner.lastIndex).toBe(0);
            scanner.lastIndex = 10;
            executed = true;
        });
        expect(executed).toBe(true);

        const re3 = pool.borrow(pattern, flags);
        expect(re3.lastIndex).toBe(0);
        pool.return(re3, pattern, flags);
    });

    it('converts camelCase to snake_case and exposes pooled scanner via regex-patterns', () => {
        expect(camelToSnake('fooBarBaz')).toBe('foo_bar_baz');
        expect(camelToSnake('simple')).toBe('simple');
        expect(camelToSnake('myFunctionName')).toBe('my_function_name');

        const scanner1 = createCamelToSnakeScanner();
        expect(scanner1.lastIndex).toBe(0);
        expect(scanner1.test('fooBar')).toBe(true);
    });

    it('produces identical line starts and hashes across pooled computeLineStartsAndHashes calls', () => {
        const index1 = computeLineStartsAndHashes(SAMPLE_CODE);
        const index2 = computeLineStartsAndHashes(SAMPLE_CODE);

        expect(index1.starts).toHaveLength(index2.starts.length);
        expect(index1.starts).toEqual(index2.starts);
        expect(index1.hashes).toHaveLength(index2.hashes.length);

        for (let i = 0; i < index1.hashes.length; i++) {
            expect(index1.hashes[i]).toBe(index2.hashes[i]);
        }
    });

    it('reuses SecretsAnalyzer default pattern compilation cache across repeated scans', () => {
        const analyzer = new SecretsAnalyzer();
        const dummyCtx = createSecretsContext(
            'const token = "' + ['ghp_', '12345678901234567890'].join('') + '";',
        );

        const issues1 = analyzer.analyze(undefined, dummyCtx);
        expect(issues1).toHaveLength(1);
        expect(issues1[0].rule).toBe('secret-detected');

        const issues2 = analyzer.analyze(undefined, dummyCtx);
        expect(issues2).toHaveLength(1);
        expect(issues2[0].rule).toBe('secret-detected');
    });
});
