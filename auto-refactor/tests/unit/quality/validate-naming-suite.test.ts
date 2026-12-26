/**
 * Module: Unit Test — Multi-Language Naming Governance Suite
 * File Path: tests/unit/quality/validate-naming-suite.test.ts
 * Architecture Role: Integration suite covering naming rules NAM-FIL-001 through NAM-COL-001
 *   across TypeScript, Python, Go, Rust, and GDScript plus scaleTuner adaptive bounds.
 * Dependencies & Triggers: Consumes vitest, api scan, getTunedAnalyzerOptions, and
 *   validate-naming-suite-fixtures; executed via `vitest run` or `test-parallel` filter
 *   `validate-naming-suite`.
 * Responsibilities: Assert file/directory conventions, globals, types/members, variables,
 *   jargon detection, function length and verb-noun contracts, polyglot exemptions, and
 *   AAS v1.0 actionable rename payloads.
 * Exit Semantics & Design Rationale: Scans a single temp fixture workspace in beforeAll.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { getTunedAnalyzerOptions } from '../../../src/core/profiler/scale-tuner';
import type { Issue, ScaleGrade } from '../../../src/core/types';
import {
    hasSymbolIssue,
    JARGON_TEST_NAME,
    writeNamingSuiteWorkspace,
} from './validate-naming-suite-fixtures';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api.js') as typeof import('../../../src/api');

const SCALE_TIER_EXPECTATIONS: ReadonlyArray<
    [ScaleGrade, number, number, number, number, number, number, number, number]
> = [
    ['micro', 1, 3, 3, 35, 1, 3, 3, 35],
    ['medium', 2, 4, 4, 48, 2, 4, 4, 45],
    ['large', 2, 5, 4, 55, 2, 5, 4, 50],
];

describe('Polyglot Naming Governance Suite', () => {
    let tempRoot = '';
    let allIssues: Issue[] = [];

    const byRule = (rule: string): Issue[] => allIssues.filter((issue) => issue.rule === rule);

    beforeAll(async () => {
        tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-naming-vitest-'));
        writeNamingSuiteWorkspace(tempRoot);
        const report = await scan({
            root: tempRoot,
            include: ['src/**/*.ts', 'src/**/*.py', 'src/**/*.go', 'src/**/*.rs', 'src/**/*.gd'],
            analyzers: ['naming'],
            cache: false,
            daemon: 'off',
            logLevel: 'silent',
            respectGitignore: false,
            workers: 1,
        });
        allIssues = report.issues;
    });

    afterAll(() => {
        if (tempRoot) {
            fs.rmSync(tempRoot, { recursive: true, force: true });
        }
    });

    it('provides adaptive scaleTuner naming thresholds across micro, medium, and large tiers', () => {
        for (const [
            tier,
            minFW,
            maxFW,
            minFL,
            maxFL,
            minFnW,
            maxFnW,
            minFnL,
            maxFnL,
        ] of SCALE_TIER_EXPECTATIONS) {
            const opts = getTunedAnalyzerOptions(tier, 'naming', {});
            expect(opts.minFileWords).toBe(minFW);
            expect(opts.maxFileWords).toBe(maxFW);
            expect(opts.minFileLength).toBe(minFL);
            expect(opts.maxFileLength).toBe(maxFL);
            expect(opts.minFunctionWords).toBe(minFnW);
            expect(opts.maxFunctionWords).toBe(maxFnW);
            expect(opts.minFunctionLength).toBe(minFnL);
            expect(opts.maxFunctionLength).toBe(maxFnL);
            expect(opts.enforceVerbNounContract).toBe(true);
            expect(opts.enforceMorphemeCheck).toBe(true);
        }
    });

    it('verifies file (NAM-FIL-001) and directory (NAM-DIR-001) naming bounds and morphemes', () => {
        const filIssues = byRule('NAM-FIL-001');
        expect(filIssues.length).toBeGreaterThanOrEqual(5);

        const filFiles = filIssues.map((issue) => path.basename(issue.location.file));
        expect(filFiles).toContain('CamelFile.ts');
        expect(filFiles).toContain('test_snake_file.ts');
        expect(filFiles).toContain('invalid-python.py');
        expect(filFiles).toContain(JARGON_TEST_NAME);
        expect(filFiles).toContain('x.ts');
        expect(filFiles).not.toContain('ui.ts');
        expect(filFiles.some((file) => file.startsWith('this-is-an-excessively-long'))).toBe(true);

        expect(filIssues.some((issue) => issue.location.file.includes('xyz-qwr-bcdf'))).toBe(true);
        expect(
            filIssues.some((issue) =>
                issue.location.file.includes('one-two-three-four-five-six-seven'),
            ),
        ).toBe(true);

        expect(byRule('NAM-DIR-001').length).toBeGreaterThanOrEqual(1);
    });

    it('enforces NAM-GLB-001, NAM-GLB-002, NAM-TYP-001, and NAM-MBR-001 on TypeScript', () => {
        const glb1 = byRule('NAM-GLB-001');
        expect(hasSymbolIssue(glb1, 'badConst')).toBe(true);
        expect(hasSymbolIssue(glb1, 'GOOD_CONST')).toBe(false);
        expect(hasSymbolIssue(glb1, 'arrowFn')).toBe(false);

        const glb2 = byRule('NAM-GLB-002');
        expect(glb2).toHaveLength(1);

        const typ = byRule('NAM-TYP-001');
        expect(hasSymbolIssue(typ, 'goodClass')).toBe(true);
        expect(hasSymbolIssue(typ, 'goodInterface')).toBe(true);
        expect(hasSymbolIssue(typ, 'ValidScanner')).toBe(false);

        const mbr = byRule('NAM-MBR-001');
        expect(hasSymbolIssue(mbr, 'BadMethod')).toBe(true);
        expect(hasSymbolIssue(mbr, 'goodMethod')).toBe(false);
    });

    it('flags vague names, non-loop single letters, and weak map names while exempting destructuring', () => {
        const vag = byRule('NAM-VAG-001');
        expect(hasSymbolIssue(vag, 'res')).toBe(true);
        expect(hasSymbolIssue(vag, 'data')).toBe(true);
        expect(hasSymbolIssue(vag, 'parseResult')).toBe(false);
        expect(vag.some((issue) => issue.location.file.includes('destructuring-test.ts'))).toBe(
            false,
        );

        const sgl = byRule('NAM-SGL-001');
        expect(hasSymbolIssue(sgl, 'p')).toBe(true);
        expect(hasSymbolIssue(sgl, 'i')).toBe(false);
        expect(hasSymbolIssue(sgl, '_')).toBe(false);

        const col = byRule('NAM-COL-001');
        expect(hasSymbolIssue(col, 'myTable')).toBe(true);
        expect(hasSymbolIssue(col, 'ruleById')).toBe(false);
    });

    it('detects transient construction jargon (NAM-JRG-002) in TS and Python code and test titles', () => {
        const jrg = byRule('NAM-JRG-002');
        expect(jrg.length).toBeGreaterThanOrEqual(6);
        expect(hasSymbolIssue(jrg, 'phase1Result')).toBe(true);
        expect(hasSymbolIssue(jrg, 'PhaseTwoHandler')).toBe(true);
        expect(hasSymbolIssue(jrg, 'p0Execute')).toBe(true);
        expect(hasSymbolIssue(jrg, 'wipFlag')).toBe(true);
        expect(hasSymbolIssue(jrg, 'tempBuffer')).toBe(true);
        expect(jrg.some((issue) => issue.detail?.title === 'test phase 1 features')).toBe(true);
        expect(jrg.some((issue) => issue.detail?.title === 'verify p0 regression')).toBe(true);
        expect(hasSymbolIssue(jrg, 'PhaseOneWorker')).toBe(true);
        expect(hasSymbolIssue(jrg, 'temp_var')).toBe(true);
    });

    it('enforces NAM-LEN-002 function length bounds and verb-noun contracts across languages', () => {
        const lenIssues = byRule('NAM-LEN-002');
        expect(lenIssues.length).toBeGreaterThanOrEqual(2);
        expect(hasSymbolIssue(lenIssues, 'fn')).toBe(true);
        expect(
            lenIssues.some(
                (issue) =>
                    typeof issue.detail?.name === 'string' &&
                    issue.detail.name.startsWith('this_is_an_extremely_long'),
            ),
        ).toBe(true);
        expect(hasSymbolIssue(lenIssues, '__init__')).toBe(false);

        expect(hasSymbolIssue(lenIssues, 'bananaApple')).toBe(true);
        expect(hasSymbolIssue(lenIssues, 'fetchXyz')).toBe(true);
        expect(hasSymbolIssue(lenIssues, 'executeQProcess')).toBe(true);
        expect(hasSymbolIssue(lenIssues, 'onClick')).toBe(false);

        expect(hasSymbolIssue(lenIssues, 'banana_apple', '.py')).toBe(true);
        expect(hasSymbolIssue(lenIssues, 'fetch_xyz', '.py')).toBe(true);
        expect(hasSymbolIssue(lenIssues, 'execute_q_process', '.py')).toBe(true);
        expect(hasSymbolIssue(lenIssues, '__repr__', '.py')).toBe(false);
        expect(hasSymbolIssue(lenIssues, 'test_banana', '.py')).toBe(false);

        expect(hasSymbolIssue(lenIssues, 'bananaApple', '.go')).toBe(true);
        expect(hasSymbolIssue(lenIssues, 'banana_apple', '.rs')).toBe(true);
    });

    it('verifies Rust, Go, and GDScript naming diagnostics and embedded test exemptions', () => {
        const typIssues = byRule('NAM-TYP-001');
        const glbIssues = byRule('NAM-GLB-001');
        const sglIssues = byRule('NAM-SGL-001');
        const vagIssues = byRule('NAM-VAG-001');
        const jrgIssues = byRule('NAM-JRG-002');

        expect(hasSymbolIssue(typIssues, 'bad_rust_struct', '.rs')).toBe(true);
        expect(hasSymbolIssue(glbIssues, 'bad_rust_const', '.rs')).toBe(true);
        expect(hasSymbolIssue(glbIssues, 'fn', '.rs')).toBe(false);
        expect(hasSymbolIssue(sglIssues, 'x', '.rs')).toBe(true);
        expect(hasSymbolIssue(sglIssues, '_', '.rs')).toBe(false);
        expect(hasSymbolIssue(sglIssues, 'i', '.rs')).toBe(false);
        expect(sglIssues.filter((issue) => issue.location.file.endsWith('.rs'))).toHaveLength(1);
        expect(hasSymbolIssue(vagIssues, 'data', '.rs')).toBe(true);
        expect(vagIssues.filter((issue) => issue.location.file.endsWith('.rs'))).toHaveLength(1);

        expect(hasSymbolIssue(typIssues, 'bad_go_type', '.go')).toBe(true);
        expect(hasSymbolIssue(jrgIssues, 'PhaseOneManager', '.go')).toBe(true);
        expect(hasSymbolIssue(jrgIssues, 'temp_limit', '.go')).toBe(true);
        expect(hasSymbolIssue(sglIssues, 'x', '.go')).toBe(true);
        expect(hasSymbolIssue(sglIssues, '_', '.go')).toBe(false);
        expect(hasSymbolIssue(sglIssues, 'i', '.go')).toBe(false);
        expect(sglIssues.filter((issue) => issue.location.file.endsWith('.go'))).toHaveLength(1);
        expect(hasSymbolIssue(vagIssues, 'res', '.go')).toBe(true);
        expect(vagIssues.filter((issue) => issue.location.file.endsWith('.go'))).toHaveLength(1);

        expect(hasSymbolIssue(typIssues, 'bad_gd_class', '.gd')).toBe(true);
        expect(hasSymbolIssue(glbIssues, 'bad_gd_const', '.gd')).toBe(true);
        expect(hasSymbolIssue(glbIssues, 'MAX_SPEED', '.gd')).toBe(false);
        expect(hasSymbolIssue(glbIssues, 'AccountService', '.gd')).toBe(false);
        expect(hasSymbolIssue(typIssues, 'bad_preload_ref', '.gd')).toBe(true);
        expect(hasSymbolIssue(sglIssues, 'x', '.gd')).toBe(true);
        expect(hasSymbolIssue(sglIssues, '_', '.gd')).toBe(false);
        expect(hasSymbolIssue(sglIssues, 'i', '.gd')).toBe(false);
        expect(hasSymbolIssue(vagIssues, 'res', '.gd')).toBe(true);
    });

    it('attaches AAS v1.0 actionable rename payloads on polyglot variable and casing diagnostics', () => {
        const len1Issues = byRule('NAM-LEN-001');
        expect(hasSymbolIssue(len1Issues, 'fn', '.go')).toBe(true);
        expect(hasSymbolIssue(len1Issues, 'fn', '.gd')).toBe(true);
        expect(hasSymbolIssue(len1Issues, 'fn', '.rs')).toBe(true);
        expect(hasSymbolIssue(len1Issues, 'fn', '.py')).toBe(true);

        const polyglotIssues = [
            ...len1Issues,
            ...byRule('NAM-TYP-001'),
            ...byRule('NAM-GLB-001'),
        ].filter((issue) => !issue.location.file.endsWith('.ts'));

        expect(polyglotIssues.length).toBeGreaterThanOrEqual(8);
        for (const issue of polyglotIssues) {
            expect(issue.actionable).toBeDefined();
            expect(issue.actionable?.action).toBe('replace_token');
            expect(issue.actionable?.taxonomy).toBe('GOV_NORM');
            expect(typeof issue.actionable?.targetSymbol).toBe('string');
        }
    });
});
