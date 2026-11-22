/**
 * Module: Unit Tests — Rust Modernization Rules
 * File Path: tests/unit/quality/lang-rust-modern.test.ts
 * Architecture Role: Regression and behavioral verification suite for `RustModernAnalyzer`.
 * Dependencies & Triggers: Vitest unit suite; consumes `RustModernAnalyzer` from
 *   `src/analyzers/rust-modern`.
 * Responsibilities:
 *   1. Assert positive firing for the 7 original RSM rules (`EXTERN`, `MACRO`, `STR`, `TRY`, `UNWRAP`, `CLONE`, `FORMAT`);
 *   2. Assert multiline formatting macros and multiline fn signatures anchor accurately while inline/struct/locals stay silent;
 *   3. Assert `RSM-CAST-001`, `RSM-ELSE-001`, `RSM-FIND-001`, and `RSM-LOCK-001` positive and negative cases;
 *   4. Assert raw string literal false-positive immunity (`r#"..."#`).
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import { RustModernAnalyzer } from '../../../src/analyzers/rust-modern';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

const analyzer = new RustModernAnalyzer();

function analyzeIssues(content: string): Issue[] {
    const ctx: AnalyzerContext = {
        filePath: 'test_fixture.rs',
        content,
        options: {},
        config: {} as AnalyzerContext['config'],
        root: undefined as unknown as AnalyzerContext['root'],
        adapter: undefined as unknown as AnalyzerContext['adapter'],
    };
    return analyzer.analyze(null, ctx);
}

function analyzeSnippet(content: string): string[] {
    return analyzeIssues(content).map((issue) => issue.rule);
}

describe('Rust Modernization Rules', () => {
    it('detects the original seven RSM rules precisely on the canonical snippet', () => {
        const source = [
            'extern crate serde;',
            '#[macro_use]',
            'mod macros;',
            'fn parse(input: &String) -> Result<u32, Error> {',
            '    let value = try!(input.trim().parse::<u32>());',
            '    let cached = cache.get(key).unwrap();',
            '    if a.clone() == b {',
            '        println!("{}", value);',
            '    }',
            '    Ok(value)',
            '}',
        ].join('\n');

        const rules = analyzeSnippet(source);
        const expected = [
            'RSM-EXTERN-001',
            'RSM-MACRO-001',
            'RSM-STR-001',
            'RSM-TRY-001',
            'RSM-UNWRAP-001',
            'RSM-CLONE-001',
            'RSM-FORMAT-001',
        ];
        const ruleSet = new Set(rules);
        for (const exp of expected) {
            expect(ruleSet.has(exp)).toBe(true);
        }
        expect(rules).toHaveLength(expected.length);
    });

    it('detects multiline formatting macros while leaving inline captures silent', () => {
        const multilinePos = [
            'fn log_message(val: i32) {',
            '    println!(',
            '        "hello {}",',
            '        val',
            '    );',
            '    format!(',
            '        "val = {}",',
            '        val',
            '    );',
            '}',
        ].join('\n');

        const formatIssues = analyzeIssues(multilinePos).filter((i) => i.rule === 'RSM-FORMAT-001');
        expect(formatIssues).toHaveLength(2);
        expect(formatIssues[0].location.start.line).toBe(2);
        expect(formatIssues[1].location.start.line).toBe(6);

        const multilineModern = [
            'fn log_modern(val: i32) {',
            '    println!(',
            '        "hello {val}",',
            '    );',
            '}',
        ].join('\n');
        expect(analyzeSnippet(multilineModern)).not.toContain('RSM-FORMAT-001');
    });

    it('anchors RSM-STR-001 on multiline fn params while keeping struct fields and locals silent', () => {
        const multilineFn = [
            'fn calculate_checksum(',
            '    prefix: u32,',
            '    data: &String,',
            ') -> u64 {',
            '    42',
            '}',
        ].join('\n');

        const strIssues = analyzeIssues(multilineFn).filter((i) => i.rule === 'RSM-STR-001');
        expect(strIssues).toHaveLength(1);
        expect(strIssues[0].location.start.line).toBe(3);

        const boundaryDefenses = [
            "struct UserRecord<'a> {",
            "    name: &'a String,",
            '    tag: &String,',
            '}',
            'fn compute() -> &String {',
            '    let local: &String = &DATA;',
            '    local',
            '}',
        ].join('\n');
        expect(analyzeSnippet(boundaryDefenses)).not.toContain('RSM-STR-001');
    });

    it('verifies positive and negative firing for RSM-CAST-001, RSM-ELSE-001, RSM-FIND-001, and RSM-LOCK-001', () => {
        const castPos = [
            'fn convert(n: u64) {',
            '    let a = n as u8;',
            '    let b = n as usize;',
            '    let c = n as i32;',
            '}',
        ].join('\n');
        expect(analyzeSnippet(castPos).filter((r) => r === 'RSM-CAST-001')).toHaveLength(3);

        const elsePos = [
            'fn test_let_else(opt: Option<u32>) -> u32 {',
            '    if let Some(x) = opt {',
            '        x + 1',
            '    } else {',
            '        return 0;',
            '    }',
            '}',
            'fn loop_break(opt: Option<u32>) {',
            '    loop {',
            '        if let Some(x) = opt {',
            '            println!("{x}");',
            '        } else {',
            '            break;',
            '        }',
            '    }',
            '}',
        ].join('\n');
        expect(analyzeSnippet(elsePos).filter((r) => r === 'RSM-ELSE-001')).toHaveLength(2);

        const elseNeg = [
            'fn normal_fallback(opt: Option<u32>) -> u32 {',
            '    if let Some(x) = opt {',
            '        x',
            '    } else {',
            '        calculate_default()',
            '    }',
            '}',
        ].join('\n');
        expect(analyzeSnippet(elseNeg)).not.toContain('RSM-ELSE-001');

        const findPos = [
            'fn search(items: &[Item], target: u32) -> Option<&Item> {',
            '    for item in items {',
            '        if item.id == target {',
            '            return Some(item);',
            '        }',
            '    }',
            '    None',
            '}',
        ].join('\n');
        expect(analyzeSnippet(findPos)).toContain('RSM-FIND-001');

        const findNeg = [
            'fn sum_all(items: &[u32]) -> u32 {',
            '    let mut total = 0;',
            '    for item in items {',
            '        total += item;',
            '    }',
            '    total',
            '}',
        ].join('\n');
        expect(analyzeSnippet(findNeg)).not.toContain('RSM-FIND-001');

        const lockPos = [
            'async fn handle_request(state: Arc<Mutex<State>>) {',
            '    let guard = state.lock().unwrap();',
            '    remote_fetch().await;',
            '}',
        ].join('\n');
        expect(analyzeSnippet(lockPos)).toContain('RSM-LOCK-001');

        const lockNegSync = [
            'fn sync_handle(state: Arc<Mutex<State>>) {',
            '    let guard = state.lock().unwrap();',
            '}',
        ].join('\n');
        expect(analyzeSnippet(lockNegSync)).not.toContain('RSM-LOCK-001');

        const lockNegTokio = [
            'async fn tokio_handle(state: Arc<tokio::sync::Mutex<State>>) {',
            '    let guard = state.lock().await;',
            '    remote_fetch().await;',
            '}',
        ].join('\n');
        expect(analyzeSnippet(lockNegTokio)).not.toContain('RSM-LOCK-001');
    });

    it('ignores code-like patterns inside raw string literals', () => {
        const rawStringFixture = [
            'fn compile_docs() {',
            '    let rust_code = r#"',
            '        extern crate bad;',
            '        #[macro_use]',
            '        fn bad_sig(s: &String) {}',
            '        println!("{}", 123);',
            '        if let Some(x) = opt { return; }',
            '        let x = y as u8;',
            '        for item in iter { if item == 1 { return true; } }',
            '        let g = lock.lock().unwrap();',
            '        await;',
            '    "#;',
            '}',
        ].join('\n');
        expect(analyzeSnippet(rawStringFixture)).toEqual([]);
    });
});
