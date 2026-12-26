/**
 * Module: Unit Tests — Regex Constant Catalogue Contract
 * File Path: tests/unit/core/regex-constants.test.ts
 * Architecture Role: Pins the behavior of the shared regular-expression catalogue across
 *   Rust, shell, data-query, and pattern-helper constants.
 * Dependencies & Triggers: Vitest unit suite; consumes `regex-rust`, `regex-shell`,
 *   `regex-data`, and `regex-patterns` from `src/core/constants`.
 * Responsibilities:
 *   1. Assert Rust patterns match unsafe blocks and SAFETY markers while rejecting look-alikes;
 *   2. Assert shell patterns match assignments and foreach loops while rejecting plain calls;
 *   3. Assert the data-query predicate accepts query calls and rejects unrelated text;
 *   4. Assert `regex-patterns` converters, scanners, and path normalizers behave deterministically.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import { isDataQueryCall } from '../../../src/core/constants/regex-data';
import {
    convertCamelToSnake,
    createIntLiteralScanner,
    createJsImportScanner,
    createRegexEscapeScanner,
    createSnakeCleanScanner,
    createStringLiteralScanner,
    createTrailingWhitespaceScanner,
    normalizePathSeparators,
} from '../../../src/core/constants/regex-patterns';
import {
    RUST_SAFETY_PROOF_COMMENT_PATTERN,
    RUST_UNSAFE_KEYWORD_PATTERN,
} from '../../../src/core/constants/regex-rust';
import {
    SHELL_ASSIGN_STATEMENT_PATTERN,
    SHELL_FOREACH_STATEMENT_PATTERN,
} from '../../../src/core/constants/regex-shell';

describe('Regex Constant Catalogue Contract', () => {
    it('matches Rust unsafe blocks and SAFETY proof markers while rejecting look-alikes', () => {
        expect(RUST_UNSAFE_KEYWORD_PATTERN.test('unsafe {')).toBe(true);
        expect(RUST_UNSAFE_KEYWORD_PATTERN.test('fn safe_call()')).toBe(false);

        expect(RUST_SAFETY_PROOF_COMMENT_PATTERN.test('// SAFETY: pointer is valid')).toBe(true);
        expect(RUST_SAFETY_PROOF_COMMENT_PATTERN.test('// just a note')).toBe(false);
    });

    it('matches shell assignment and foreach statements while rejecting plain prose/calls', () => {
        expect(SHELL_ASSIGN_STATEMENT_PATTERN.test('NAME=value')).toBe(true);
        expect(SHELL_ASSIGN_STATEMENT_PATTERN.test('just a comment')).toBe(false);

        expect(SHELL_FOREACH_STATEMENT_PATTERN.test('foreach ($item in $list)')).toBe(true);
        expect(SHELL_FOREACH_STATEMENT_PATTERN.test('Get-Item $path')).toBe(false);
    });

    it('accepts data query calls and rejects unrelated text', () => {
        expect(isDataQueryCall('db.findMany({})')).toBe(true);
        expect(isDataQueryCall('const label = "hello"')).toBe(false);
    });

    it('converts identifiers, strips underscores, scans literals/imports, and normalizes paths', () => {
        expect(convertCamelToSnake('testNameHelper')).toBe('test_name_helper');
        expect(convertCamelToSnake('already_snake')).toBe('already_snake');

        expect('__token_name__'.replace(createSnakeCleanScanner(), '')).toBe('token_name');
        expect(createJsImportScanner().test("import { foo } from 'bar';")).toBe(true);
        expect(createJsImportScanner().test("const x = require('baz');")).toBe(true);
        expect(createStringLiteralScanner().test('"hello world"')).toBe(true);
        expect(createIntLiteralScanner().test('12345')).toBe(true);
        expect(createRegexEscapeScanner().test('^[a-z]+$')).toBe(true);
        expect(normalizePathSeparators('path\\to\\file')).toBe('path/to/file');
        expect(createTrailingWhitespaceScanner().test('line with space   \n')).toBe(true);
    });
});
