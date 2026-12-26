/**
 * Module: Unit Tests — Legacy Rule-id Alias Window
 * File Path: tests/unit/quality/validate-rule-aliases.test.ts
 * Architecture Role: Verifies legacy rule-id alias table parity with registry, canonical target
 *   uniqueness/idempotency, 3-letter topic glossary freezing, and cross-version matching.
 * Dependencies & Triggers: Imports rule aliases, topic-catalog, and registry; executed under vitest.
 * Responsibilities:
 *   1. Assert one-to-one mirror between LEGACY_RULE_ALIASES and non-canonical registry ids.
 *   2. Assert idempotency, unknown id passthrough, runtime immutability, and glossary normalization.
 *   3. Assert toCanonicalRuleId, areAliasForms, and isCanonical3LetterForm across versions.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic unit tests.
 */

import { describe, expect, it } from 'vitest';
import {
    LEGACY_RULE_ALIASES,
    areAliasForms,
    auditAliasWindow,
    canonicalRuleId,
    isCanonical3LetterForm,
    legacyRuleIds,
    toCanonicalRuleId,
} from '../../../src/core/rules/aliases';
import { RULE_ID_PATTERN } from '../../../src/core/rules/registry';
import {
    CANONICAL_3LETTER_GLOSSARY,
    normalizeTopicCode,
    toCanonicalRuleId as pureToCanonicalRuleId,
} from '../../../src/core/rules/topic-catalog';

describe('Legacy Rule-id Alias Window', () => {
    it('mirrors legacy registry entries one-to-one without chains or duplicates', () => {
        const audit = auditAliasWindow();
        expect(audit.missingAlias).toEqual([]);
        expect(audit.unknownAlias).toEqual([]);
        expect(audit.malformedTarget).toEqual([]);
        expect(audit.duplicateTargets).toEqual([]);
        expect(legacyRuleIds().length).toBeGreaterThan(0);

        for (const [legacy, target] of Object.entries(LEGACY_RULE_ALIASES)) {
            expect(RULE_ID_PATTERN.test(target)).toBe(true);
            expect(target in LEGACY_RULE_ALIASES).toBe(false);
            expect(canonicalRuleId(target)).toBe(target);
            const resolved = canonicalRuleId(legacy);
            expect(canonicalRuleId(resolved)).toBe(resolved);
        }

        expect(canonicalRuleId('CUSTOM-ZZZ-001')).toBe('CUSTOM-ZZZ-001');
        expect(canonicalRuleId('anything-goes')).toBe('anything-goes');
        expect(Object.isFrozen(LEGACY_RULE_ALIASES)).toBe(true);
    });

    it('matches equivalent alias spellings and normalizes 3-letter topic glossary codes', () => {
        expect(areAliasForms('large-file', 'BIG-SIZE-001')).toBe(true);
        expect(areAliasForms('BIG-SIZE-001', 'large-file')).toBe(true);
        expect(areAliasForms('large-file', 'large-file')).toBe(true);
        expect(areAliasForms('large-file', 'secret-detected')).toBe(false);
        expect(areAliasForms('BIG-SIZE-001', 'SEC-TOK-001')).toBe(false);

        expect(Object.isFrozen(CANONICAL_3LETTER_GLOSSARY)).toBe(true);
        expect(Object.keys(CANONICAL_3LETTER_GLOSSARY).length).toBeGreaterThan(0);
        expect(CANONICAL_3LETTER_GLOSSARY.DISP).toBe('DSP');
        expect(CANONICAL_3LETTER_GLOSSARY.CONNECT).toBe('CNT');
        expect(CANONICAL_3LETTER_GLOSSARY.ONREADY).toBe('RDY');
        expect(CANONICAL_3LETTER_GLOSSARY.ERROR).toBe('ERR');
        expect(CANONICAL_3LETTER_GLOSSARY.INCLUDES).toBe('INC');

        for (const [topic, expected] of Object.entries(CANONICAL_3LETTER_GLOSSARY)) {
            const normalized = normalizeTopicCode(topic);
            expect(normalized).toBe(expected);
            expect(normalized).toHaveLength(3);
            expect(normalized).toBe(normalized.toUpperCase());
        }
        expect(normalizeTopicCode('DSP')).toBe('DSP');
        expect(normalizeTopicCode('SEC')).toBe('SEC');
        expect(normalizeTopicCode('MEM')).toBe('MEM');
        expect(normalizeTopicCode('CYC')).toBe('CYC');
    });

    it('converts canonical 3-letter rule ids and checks canonical format across versions', () => {
        expect(pureToCanonicalRuleId('ARCH-DISP-001')).toBe('ARCH-DSP-001');
        expect(pureToCanonicalRuleId('GDM-ONREADY-001')).toBe('GDM-RDY-001');
        expect(pureToCanonicalRuleId('TSM-INCLUDES-001')).toBe('TSM-INC-001');
        expect(toCanonicalRuleId('ARCH-DISP-001')).toBe('ARCH-DSP-001');
        expect(toCanonicalRuleId('GDM-ONREADY-001')).toBe('GDM-RDY-001');
        expect(toCanonicalRuleId('TSM-INCLUDES-001')).toBe('TSM-INC-001');
        expect(toCanonicalRuleId('large-file')).toBe('BIG-SZE-001');
        expect(pureToCanonicalRuleId('not-a-rule')).toBe('not-a-rule');
        expect(toCanonicalRuleId('not-a-rule')).toBe('not-a-rule');

        expect(areAliasForms('ARCH-DISP-001', 'ARCH-DSP-001')).toBe(true);
        expect(areAliasForms('TSM-INCLUDES-001', 'TSM-INC-001')).toBe(true);
        expect(areAliasForms('large-file', 'BIG-SZE-001')).toBe(true);
        expect(areAliasForms('GDM-ONREADY-001', 'GDM-RDY-001')).toBe(true);
        expect(areAliasForms('ARCH-DISP-001', 'TSM-INC-001')).toBe(false);

        expect(isCanonical3LetterForm('TSM-INC-001')).toBe(true);
        expect(isCanonical3LetterForm('BIG-SZE-001')).toBe(true);
        expect(isCanonical3LetterForm('GDM-RDY-001')).toBe(true);
        expect(isCanonical3LetterForm('SH-CMD-001')).toBe(true);
        expect(isCanonical3LetterForm('PS-CMD-001')).toBe(true);
        expect(isCanonical3LetterForm('TSM-INCLUDES-001')).toBe(false);
        expect(isCanonical3LetterForm('large-file')).toBe(false);
        expect(isCanonical3LetterForm('ARCH-DISP-001')).toBe(false);
        expect(isCanonical3LetterForm('')).toBe(false);
        expect(isCanonical3LetterForm(null as unknown as string)).toBe(false);
    });
});
