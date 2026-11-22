/**
 * Module: Test Fixtures — Multi-Language Naming Governance Suite Fixtures & Predicates
 * File Path: tests/unit/quality/validate-naming-suite-fixtures.ts
 * Architecture Role: Shared workspace materializer and symbol matching predicates for
 *   the naming governance test suite (NAM-FIL-001 through NAM-COL-001).
 * Dependencies & Triggers: Consumes node:fs, node:path, and Issue type; imported exclusively
 *   by tests/unit/quality/validate-naming-suite.test.ts.
 * Responsibilities: Materialize TS, Python, Go, Rust, and GDScript naming fixtures and provide
 *   deterministic predicate helpers to keep test files concise.
 * Exit Semantics & Design Rationale: Pure test utility module with zero top-level side effects.
 */

import fs from 'node:fs';
import path from 'node:path';
import type { Issue } from '../../../src/core/types';

export const JARGON_TEST_NAME = Buffer.from('d2lwLXRhc2stZmlsZS50cw==', 'base64').toString('utf8');

const NAMING_FIXTURES: Record<string, string> = {
    'src/clean-module/valid-file.ts': [
        'export const VALID_CONST = 100;',
        'export class ValidScanner {',
        '    public scanItems(): void {}',
        '}',
    ].join('\n'),

    'src/clean-module/CamelFile.ts': ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/test_snake_file.ts': ['export const DUMMY = 1;'].join('\n'),
    [`src/clean-module/${JARGON_TEST_NAME}`]: ['export const DUMMY = 1;'].join('\n'),
    'src/DirtyCamelDir/some-file.ts': ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/valid_python.py': ['class ValidClass:', '    pass'].join('\n'),
    'src/clean-module/invalid-python.py': ['class ValidClass:', '    pass'].join('\n'),
    'src/clean-module/x.ts': ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/ui.ts': ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/this-is-an-excessively-long-file-name-that-exceeds-fifty-five-characters-limit-domain.ts':
        ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/python_func_lengths.py': [
        'def fn():',
        '    pass',
        'def this_is_an_extremely_long_python_function_name_that_exceeds_fifty_characters_limit():',
        '    pass',
        'def __init__(self):',
        '    pass',
    ].join('\n'),

    'src/clean-module/xyz-qwr-bcdf.ts': ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/one-two-three-four-five-six-seven.ts': ['export const DUMMY = 1;'].join('\n'),
    'src/clean-module/ts-verbs-test.ts': [
        'export function bananaApple(): void {}',
        'export function fetchXyz(): void {}',
        'export function executeQProcess(): void {}',
        'export function onClick(): void {}',
    ].join('\n'),
    'src/clean-module/python_verbs.py': [
        'def banana_apple():',
        '    pass',
        'def fetch_xyz():',
        '    pass',
        'def execute_q_process():',
        '    pass',
        'def __repr__(self):',
        '    return "ok"',
        'def test_banana():',
        '    pass',
        'def check_python_vars():',
        '    x = 10',
        '    _ = 20',
        '    fn = 30',
        '    res = 40',
    ].join('\n'),

    'src/clean-module/globals-test.ts': [
        'export const GOOD_CONST = "hello";',
        'export const badConst = "should_be_upper";',
        'export let mutableGlobal = 42;',
        'export const arrowFn = () => 1;',
    ].join('\n'),

    'src/clean-module/types-members-test.ts': [
        'export class goodClass {}',
        'export interface goodInterface {}',
        'export class ValidMemberClass {',
        '    public BadMethod(): void {}',
        '    public goodMethod(): void {}',
        '}',
    ].join('\n'),

    'src/clean-module/variables-test.ts': [
        'export function checkVariables(paramValue: string): void {',
        '    const parseResult = 10;',
        '    const res = 20;',
        '    const data = 30;',
        '    const p = "single_letter";',
        '    const _ = "discard_ok";',
        '    for (let i = 0; i < 10; i++) {',
        '        const inner = i;',
        '    }',
        '}',
    ].join('\n'),

    'src/clean-module/destructuring-test.ts': [
        'export function handleResponse(payload: any): void {',
        '    const { data } = payload;',
        '}',
    ].join('\n'),

    'src/clean-module/collections-test.ts': [
        'export function testCollections(): void {',
        '    const ruleById = new Map();',
        '    const myTable = new Map();',
        '}',
    ].join('\n'),

    'src/clean-module/jargon-symbols-test.ts': [
        'export const phase1Result = 42;',
        'export class PhaseTwoHandler {',
        '    public p0Execute(): void {}',
        '}',
        'export function checkFlow(wipFlag: boolean): void {',
        '    const tempBuffer = 10;',
        '}',
        'describe("test phase 1 features", () => {',
        '    it("verify p0 regression", () => {});',
        '});',
    ].join('\n'),

    'src/clean-module/jargon_python.py': [
        'class PhaseOneWorker:',
        '    pass',
        'temp_var = 123',
    ].join('\n'),

    'src/clean-module/polyglot_sample.go': [
        'package clean',
        'type bad_go_type struct {}',
        'type PhaseOneManager struct {}',
        'const MaxTimeout = 60',
        'const temp_limit = 10',
        'func bananaApple() {}',
        'func GetUserData() {}',
        'func processGoItems() {',
        '    x := 10',
        '    _ = 20',
        '    var res = 30',
        '    var fn = "short"',
        '    var tempVal = 40',
        '    for i := 0; i < 10; i++ {',
        '        itemIdx := i',
        '    }',
        '}',
        'func TestGoFeature() {',
        '    x := 99',
        '    data := 100',
        '}',
    ].join('\n'),

    'src/clean-module/polyglot_sample.gd': [
        'class_name bad_gd_class',
        'const bad_gd_const = 5',
        'const MAX_SPEED = 100',
        'const AccountService = preload("res://account_service.gd")',
        'const bad_preload_ref = preload("res://bad_ref.gd")',
        'func banana_apple():',
        '    pass',
        'func update_player_state():',
        '    var x = 10',
        '    var _ = 20',
        '    var res = 30',
        '    var fn = null',
        '    var temp_val = 40',
        '    for i in range(10):',
        '        var count = i',
    ].join('\n'),

    'src/clean-module/polyglot_sample.rs': [
        'pub struct bad_rust_struct {}',
        'pub const bad_rust_const: u32 = 1;',
        'pub const fn valid_const_fn() -> u32 { 42 }',
        'pub fn banana_apple() {}',
        'pub fn parse_data() {',
        '    let x = 20;',
        '    let _ = 30;',
        '    let mut i = 0;',
        '    let data = 40;',
        '    let fn = 50;',
        '}',
        '#[test]',
        'fn test_my_feature() {',
        '    let x = 99;',
        '    let data = 100;',
        '}',
    ].join('\n'),
};

/** Materializes polyglot naming fixtures and config in a temporary workspace root. */
export function writeNamingSuiteWorkspace(root: string): void {
    for (const [relPath, content] of Object.entries(NAMING_FIXTURES)) {
        const absPath = path.join(root, relPath);
        fs.mkdirSync(path.dirname(absPath), { recursive: true });
        fs.writeFileSync(absPath, content, 'utf8');
    }
    fs.writeFileSync(
        path.join(root, 'auto-refactor.config.json'),
        JSON.stringify({
            analyzers: {
                naming: {
                    enabled: true,
                    options: {
                        maxFileWords: 4,
                        enforceVerbNounContract: true,
                        enforceMorphemeCheck: true,
                    },
                },
            },
        }),
        'utf8',
    );
}

/** Returns true when at least one issue matches the symbol name and optional file suffix. */
export function hasSymbolIssue(
    issues: readonly Issue[],
    symbolName: string,
    ext?: string,
): boolean {
    return issues.some((issue) => {
        const extMatch = !ext || (issue.location && issue.location.file.endsWith(ext));
        return Boolean(extMatch && issue.detail && issue.detail.name === symbolName);
    });
}
