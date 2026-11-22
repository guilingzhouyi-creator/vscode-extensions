/**
 * Module: Unit Test — Standardized Regex Catalog (SSOT) & ReDoS Immunity Guard
 * File Path: tests/unit/governance/validate-regex-ssot.test.ts
 * Architecture Role: Architecture gate enforcing Single Source of Truth (SSOT),
 *   100% static ReDoS immunity, and zero-mutable-state discipline for regular expressions.
 * Dependencies & Triggers: Consumes vitest, REGEX from src/core/constants, and
 *   isRegexSafe/auditRegexSafety from src/utils/safe-regex; executed via `vitest run`.
 * Responsibilities:
 *   1. Assert 100% static ReDoS safety on all catalog patterns and scanner factories;
 *   2. Assert zero mutable state (/g or /y flags) on directly exported constant singletons;
 *   3. Assert deep immutability (Object.isFrozen) across all 12 semantic regex domains;
 *   4. Assert presence and naming consistency of scanner factory functions.
 * Exit Semantics & Design Rationale: Pure in-memory static catalog audit; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { REGEX } from '../../../src/core/constants';
import { auditRegexSafety, isRegexSafe } from '../../../src/utils/safe-regex';

const REQUIRED_DOMAINS = [
    'NAMING',
    'SYNTAX',
    'COMMENT',
    'LITERAL',
    'SHELL',
    'SECURITY',
    'PYTHON',
    'GDSCRIPT',
    'DATA',
    'GO',
    'RUST',
    'TEST',
] as const;

function validatePatternEntry(
    domainName: string,
    key: string,
    val: unknown,
): 'helper' | 'scanner' | 'pattern' | 'string' {
    if (typeof val === 'function') {
        if (!key.startsWith('create')) {
            return 'helper';
        }
        expect(key.endsWith('Scanner')).toBe(true);
        const scannerInstance: unknown = (val as () => unknown)();
        expect(scannerInstance).toBeInstanceOf(RegExp);

        const regex = scannerInstance as RegExp;
        expect(regex.lastIndex).toBe(0);

        const warnings = auditRegexSafety(regex.source);
        expect(isRegexSafe(regex.source)).toBe(true);
        expect(warnings).toEqual([]);
        return 'scanner';
    }

    if (val instanceof RegExp) {
        expect(val.global).toBe(false);
        expect(val.sticky).toBe(false);

        const warnings = auditRegexSafety(val.source);
        expect(isRegexSafe(val.source)).toBe(true);
        expect(warnings).toEqual([]);
        return 'pattern';
    }

    if (typeof val === 'string') {
        return 'string';
    }

    throw new Error(`Unexpected export type in REGEX.${domainName}.${key}: ${typeof val}`);
}

describe('Standardized Regex Catalog (SSOT) & ReDoS Immunity', () => {
    it('exports a deeply frozen REGEX facade across all 12 required domains', () => {
        expect(REGEX).toBeDefined();
        expect(Object.isFrozen(REGEX)).toBe(true);

        const domainMap = REGEX as Record<string, unknown>;
        for (const domain of REQUIRED_DOMAINS) {
            const domainObj = domainMap[domain];
            expect(domainObj).toBeDefined();
            expect(Object.isFrozen(domainObj)).toBe(true);
        }
    });

    it('enforces ReDoS immunity, stateless constants, and pristine scanner factories', () => {
        let testedPatternsCount = 0;
        let testedScannersCount = 0;

        for (const [domainName, domainObj] of Object.entries(REGEX)) {
            for (const [key, val] of Object.entries(domainObj as Record<string, unknown>)) {
                const entryType = validatePatternEntry(domainName, key, val);
                if (entryType === 'scanner') testedScannersCount += 1;
                if (entryType === 'pattern') testedPatternsCount += 1;
            }
        }

        expect(testedPatternsCount).toBeGreaterThanOrEqual(30);
        expect(testedScannersCount).toBeGreaterThanOrEqual(6);
    });
});
