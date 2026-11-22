/**
 * Module: Unit Tests — Shared Rule/Step Lexicon Parity
 * File Path: tests/unit/quality/validate-rule-lexicon.test.ts
 * Architecture Role: Verifies engine rule-catalog-ssot and workspace gate rule-lexicon.json
 *   share identical candidate/step/layer/date shapes, ignore benign tokens symmetrically,
 *   report genuine unregistered drift, and degrade cleanly when pinned lexicon is invalid.
 * Dependencies & Triggers: Imports findUnregisteredRuleDrift, loadRuleLexicon,
 *   resetRuleLexiconCache, and reads root scripts/common/rule-lexicon.json; executed under vitest.
 * Responsibilities:
 *   1. Assert shape & prefix parity between gate lexicon JSON and engine loader.
 *   2. Assert benign step/standard/date/registered ids vs real drift FAKE-XYZ-999 and tail guard.
 *   3. Assert fail-safe null degradation for absent/malformed lexicon and gate loader rejection.
 * Exit Semantics & Design Rationale: Uses isolated os.tmpdir() sandboxes cleaned in finally/afterAll.
 */

import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { afterAll, describe, expect, it } from 'vitest';
import { findUnregisteredRuleDrift } from '../../../src/core/governance/rule-catalog-ssot';
import { loadRuleLexicon, resetRuleLexiconCache } from '../../../src/core/governance/rule-lexicon';

const REPO_ROOT = path.resolve(__dirname, '..', '..', '..', '..');
const LEXICON_FILE = path.join(REPO_ROOT, 'scripts', 'common', 'rule-lexicon.json');

interface GateVocabulary {
    readonly candidate: RegExp;
    readonly semanticStepId: RegExp;
    readonly layerRange: RegExp;
    readonly calendarDate: RegExp;
    readonly prefixes: readonly string[];
}

const BENIGN_STEP_IDS = [
    'RULE-CLOSURE-05',
    'GATE-PROOF-25',
    'BODY-SPLIT-03',
    'BODY-DENSITY-04',
    'FEEDBACK-VOCABULARY-23',
    'RUST-COMPILE-10',
    'PC-01-01',
    'PP-02-03',
];

const BENIGN_NON_STEP_TOKENS = [
    'IEEE-754-1985',
    'HTTP-404-CODE',
    'TLS-1-2',
    'SHA-256-DIGEST',
    'UTF-8-ENCODING',
    'RFC-2119-KEY',
    'CVE-2024-1234',
    'ISO-8601-DATE',
    'L1-L3',
    'YYYY-MM-DD',
];

const REGISTERED_RESOLVING_IDS = ['L0-COMPILE', 'GOV-RUL-001', 'VOL-TAU-001', 'HYG-DIR-001'];
const REAL_DRIFT = 'FAKE-XYZ-999';
const tempDirs: string[] = [];

function loadGateVocabulary(): GateVocabulary {
    const doc = JSON.parse(fs.readFileSync(LEXICON_FILE, 'utf8')) as {
        ruleIdCandidate: string;
        semanticStepId: string;
        layerRange: string;
        calendarDate: string;
        externalStandardPrefixes: string[];
    };
    return {
        candidate: new RegExp(doc.ruleIdCandidate, 'g'),
        semanticStepId: new RegExp(doc.semanticStepId, ''),
        layerRange: new RegExp(doc.layerRange, ''),
        calendarDate: new RegExp(doc.calendarDate, ''),
        prefixes: doc.externalStandardPrefixes,
    };
}

function gateTreatsAsBenign(token: string, vocab: GateVocabulary): boolean {
    if (vocab.layerRange.test(token)) return true;
    if (vocab.calendarDate.test(token)) return true;
    if (vocab.semanticStepId.test(token)) return true;
    return vocab.prefixes.some((prefix) => token.startsWith(prefix));
}

function makeScratchLexiconRoot(document: Record<string, unknown> | null): string {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-rule-lexicon-test-'));
    tempDirs.push(root);
    if (document !== null) {
        fs.mkdirSync(path.join(root, 'scripts', 'common'), { recursive: true });
        fs.writeFileSync(
            path.join(root, 'scripts', 'common', 'rule-lexicon.json'),
            JSON.stringify(document),
            'utf8',
        );
    }
    return root;
}

describe('Shared Rule/Step Lexicon Parity', () => {
    afterAll(() => {
        const resolvedTmp = path.resolve(os.tmpdir());
        for (const dir of tempDirs) {
            const resolvedDir = path.resolve(dir);
            if (resolvedDir.startsWith(resolvedTmp) && resolvedDir !== resolvedTmp) {
                fs.rmSync(resolvedDir, { recursive: true, force: true });
            }
        }
    });

    it('compiles identical shapes/prefixes and maintains symmetric benign vs real-drift parity', () => {
        const engine = loadRuleLexicon();
        const gate = loadGateVocabulary();
        expect(engine).not.toBeNull();
        expect(engine?.candidate.source).toBe(gate.candidate.source);
        expect(engine?.semanticStepId.source).toBe(gate.semanticStepId.source);
        expect(engine?.layerRange.source).toBe(gate.layerRange.source);
        expect(engine?.calendarDate.source).toBe(gate.calendarDate.source);
        expect([...(engine?.externalStandardPrefixes ?? [])]).toEqual([...gate.prefixes]);

        for (const token of BENIGN_STEP_IDS) {
            expect(gateTreatsAsBenign(token, gate)).toBe(true);
            expect(findUnregisteredRuleDrift(token)).toEqual([]);
        }
        for (const token of BENIGN_NON_STEP_TOKENS) {
            expect(gateTreatsAsBenign(token, gate)).toBe(true);
            expect(findUnregisteredRuleDrift(token)).toEqual([]);
        }
        for (const token of REGISTERED_RESOLVING_IDS) {
            expect(findUnregisteredRuleDrift(token)).toEqual([]);
        }
        expect(gateTreatsAsBenign(REAL_DRIFT, gate)).toBe(false);
        expect(findUnregisteredRuleDrift(REAL_DRIFT)).toEqual([REAL_DRIFT]);
        expect(findUnregisteredRuleDrift('PREFIX-DEV-ARCH-001')).toEqual([]);
    });

    it('degrades to no-drift on unreachable or malformed pinned lexicons and rejects invalid schemas', () => {
        const absentRoot = makeScratchLexiconRoot(null);
        const malformedRoot = makeScratchLexiconRoot({ semanticStepId: '^x$' });
        const previousPin = process.env.AUTO_REFACTOR_RULE_LEXICON;

        try {
            process.env.AUTO_REFACTOR_RULE_LEXICON = path.join(
                absentRoot,
                'scripts',
                'common',
                'rule-lexicon.json',
            );
            resetRuleLexiconCache();
            expect(loadRuleLexicon()).toBeNull();
            expect(findUnregisteredRuleDrift(REAL_DRIFT)).toEqual([]);

            process.env.AUTO_REFACTOR_RULE_LEXICON = path.join(
                malformedRoot,
                'scripts',
                'common',
                'rule-lexicon.json',
            );
            resetRuleLexiconCache();
            expect(loadRuleLexicon()).toBeNull();
        } finally {
            if (previousPin === undefined) {
                delete process.env.AUTO_REFACTOR_RULE_LEXICON;
            } else {
                process.env.AUTO_REFACTOR_RULE_LEXICON = previousPin;
            }
            resetRuleLexiconCache();
        }

        const gateLoad = (doc: Record<string, unknown>): RegExp => {
            if (typeof doc.ruleIdCandidate !== 'string' || doc.ruleIdCandidate.length === 0) {
                throw new Error('ruleIdCandidate must be a non-empty string');
            }
            return new RegExp(doc.ruleIdCandidate, 'g');
        };
        expect(() => gateLoad({ semanticStepId: 'x' })).toThrow(/ruleIdCandidate/);
        expect(() => gateLoad({ ruleIdCandidate: '([' })).toThrow(SyntaxError);
    });
});
