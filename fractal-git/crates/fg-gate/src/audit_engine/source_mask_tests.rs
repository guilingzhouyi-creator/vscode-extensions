use super::*;

#[test]
fn masks_rust_comments_strings_raw_strings_and_char_literals_preserving_offsets() {
    let src = concat!(
        "// comment with unsafe { }\n",
        "let label = \"unsafe { } // not code\";\n",
        "let raw = r#\"multiline\n",
        "unsafe { } \"#;\n",
        "let ch = '{';\n",
        "fn ok<'a>(x: &'a str) -> usize { x.len() }\n",
    );
    let masked = mask_source(src, SourceLanguage::Rust);
    assert_eq!(masked.lines, 7);
    assert!(masked.is_blank_or_comment(0));
    assert_eq!(masked.masked_line(0).len(), masked.raw_line(0).len());

    let line1 = masked.masked_line(1);
    assert_eq!(line1.len(), masked.raw_line(1).len());
    assert!(!line1.contains("unsafe"));
    assert!(line1.starts_with("let label = "));
    assert!(line1.ends_with(';'));
    assert!(!masked.has_flag(1, LINE_HAS_BRACE));
    assert!(masked.has_flag(1, LINE_HAS_SEMICOLON));

    assert!(!masked.masked_line(2).contains("multiline"));
    assert!(!masked.masked_line(3).contains("unsafe"));
    assert!(!masked.has_flag(3, LINE_HAS_BRACE));

    assert!(!masked.has_flag(4, LINE_HAS_BRACE));
    assert!(masked.masked_line(5).contains("fn ok<'a>(x: &'a str)"));
    assert!(masked.has_flag(5, LINE_HAS_CALL_PAREN));
    assert!(masked.has_flag(5, LINE_HAS_BRACE));
}

#[test]
fn masks_ts_templates_regex_and_go_backtick_raw_strings() {
    let ts = "const re = /foo\\/{1}/gi;\nconst s = `a\n${b}`;\n";
    let ts_masked = mask_source(ts, SourceLanguage::TypeScript);
    assert!(!ts_masked.has_flag(0, LINE_HAS_BRACE));
    assert!(!ts_masked.masked_line(1).contains('`'));
    assert!(!ts_masked.has_flag(2, LINE_HAS_BRACE));

    let go = "const raw = `line1\\\nline2`;\nfmt.Println(raw)\n";
    let go_masked = mask_source(go, SourceLanguage::Go);
    assert!(!go_masked.masked_line(1).contains("line2"));
    assert!(go_masked.masked_line(2).contains("fmt.Println(raw)"));
}

#[test]
fn masks_python_triple_quotes_and_preserves_multibyte_byte_offsets() {
    let py = "x = \"\"\"hello\neval('bad')\"\"\"\ny = \"中文\" + foo()\n";
    let masked = mask_source(py, SourceLanguage::Python);
    assert!(!masked.masked_line(1).contains("eval"));
    let line2 = masked.masked_line(2);
    assert_eq!(line2.len(), masked.raw_line(2).len());
    assert!(line2.ends_with("+ foo()"));
    assert!(masked.has_flag(2, LINE_HAS_CALL_PAREN));
    assert!(masked.has_flag(2, LINE_HAS_NON_ASCII));
}
