use super::triggers_core::ALL_PREFLIGHT_BITS;
use super::*;

#[test]
fn line_stats_parity_matches_linestats_ts_contract() {
    assert_eq!(
        scan_builtin_preflight(""),
        FilePreflightSummary {
            lines: 1,
            non_blank_lines: 0,
            trigger_bits: 0,
        }
    );

    assert_eq!(
        scan_builtin_preflight("const x = 1;"),
        FilePreflightSummary {
            lines: 1,
            non_blank_lines: 1,
            trigger_bits: 0,
        }
    );

    assert_eq!(
        scan_builtin_preflight("a\n\n"),
        FilePreflightSummary {
            lines: 3,
            non_blank_lines: 1,
            trigger_bits: 0,
        }
    );

    assert_eq!(
        scan_builtin_preflight("a\r\n   \t  \r\nb\r\n"),
        FilePreflightSummary {
            lines: 4,
            non_blank_lines: 2,
            trigger_bits: 0,
        }
    );

    // Lone CR does not split lines; Unicode trim whitespace lines count as blank.
    let unicode_ws = "\u{00A0}\u{1680}\u{2003}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";
    let sample = format!("alpha\rbeta\n{unicode_ws}\n\u{3000}z\n");
    let summary = scan_builtin_preflight(&sample);
    assert_eq!(summary.lines, 4);
    assert_eq!(summary.non_blank_lines, 2);
}

#[test]
fn trigger_bits_cover_every_builtin_category_and_ci_fallbacks() {
    // Plain code triggers zero bits.
    assert_eq!(
        scan_builtin_preflight("const add = (a, b) => a + b;\n").trigger_bits,
        0
    );

    // Secrets (ASCII case-insensitive)
    for sample in [
        "const API_TOKEN = 'abc';",
        "const secretKey = 'xyz';",
        "const pw = passwd;",
        concat!("const h = '-----BEGIN ", "RSA PRIVATE ", "KEY-----';"),
        "const t = 'ghp_123456';",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_SECRETS,
            0,
            "expected SECRETS bit for {sample}"
        );
    }

    // Comments
    for sample in [
        "// hi",
        "/* hi */",
        "# py",
        "\"\"\"doc\"\"\"",
        "export const x = 1;",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_COMMENTS,
            0,
            "expected COMMENTS bit for {sample}"
        );
    }

    // Complexity
    for sample in [
        "if (a) {}",
        "for (;;) {}",
        "a ? b : c",
        "a && b",
        "loop {}",
        "match x { _ => 0 }",
        "except Exception:",
        "elif cond:",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_COMPLEXITY,
            0,
            "expected COMPLEXITY bit for {sample}"
        );
    }

    // Concurrency
    for sample in [
        "async function f() { await g(); }",
        "emitter.addEventListener('x', cb);",
        "let m = Mutex::new(0);",
        "mu.LOCK();\nawait\tp();",
        "mu.LOCK();\nawait\u{00A0}p();",
        "mu.Acquire();",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_CONCURRENCY,
            0,
            "expected CONCURRENCY bit for {sample}"
        );
    }

    // Frontend
    for sample in [
        "const el = '<div></div>';",
        "interface ButtonProps {}",
        "const css = '@media (min-width: 10px) {}';",
        "const cssUpper = '@MEDIA (min-width: 10px) {}';",
        "if (e.key === 'Enter') {}",
        "if (e.key === 'ENTER') {}",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_FRONTEND,
            0,
            "expected FRONTEND bit for {sample}"
        );
    }

    // VS Code + CI fallback
    for sample in [
        "vscode.commands.registerCommand('x', cb);",
        "const html = '<DIV class=\"p\">hi</DIV>';",
        "const css = '.a:HOVER { TRANSITION: all 1s; }';",
        "fs.readFileSync(p, 'utf8');",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_VSCODE,
            0,
            "expected VSCODE bit for {sample}"
        );
    }

    // Client exposure + CI fallback
    for sample in [
        "fetch('/INTERNAL/metrics');",
        "if (FEATURE_FLAGS.beta) {}",
        "window.addEventListener('message', fn);",
        "const btn = '<BUTTON>Go</BUTTON>';",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_CLIENT_EXPOSURE,
            0,
            "expected CLIENT_EXPOSURE bit for {sample}"
        );
    }

    // Data architecture + CI fallback (including whitespace before `.`)
    for sample in [
        "JSON.parse(raw);",
        "DB\n  .query('SELECT 1');",
        "items.FindMany(q);",
        "register_resource('tex');",
        "validate(input);",
    ] {
        assert_ne!(
            scan_builtin_preflight(sample).trigger_bits & PREFLIGHT_BIT_DATA_ARCHITECTURE,
            0,
            "expected DATA_ARCHITECTURE bit for {sample}"
        );
    }
}

#[test]
fn all_bits_set_tail_still_counts_remaining_lines_accurately() {
    let header = concat!(
        "// token\n",
        "if (a) { await Promise.resolve(); }\n",
        "<DIV>vscode.window</DIV>\n",
        "window.addEventListener('message', () => JSON.parse('{}'));\n",
    );
    let tail = "const x = 1;\n   \nconst y = 2;\n";
    let full = format!("{header}{tail}");
    let summary = scan_builtin_preflight(&full);
    assert_eq!(summary.trigger_bits, u32::from(ALL_PREFLIGHT_BITS));
    assert_eq!(summary.lines, 8);
    assert_eq!(summary.non_blank_lines, 6);
}

#[test]
fn unicode_trim_whitespace_across_32_byte_simd_boundaries() {
    let trigger_header = concat!(
        "// token\n",
        "if (a) { await Promise.resolve(); }\n",
        "<DIV>vscode.window</DIV>\n",
        "window.addEventListener('message', () => JSON.parse('{}'));\n",
    );

    for offset in [31usize, 32, 33] {
        for ws in ["\u{00A0}", "\u{3000}", "\u{FEFF}"] {
            let pad = " ".repeat(offset);
            let blank_line_doc = format!("{pad}{ws}\n{pad}x\n");
            let preflight_only = scan_builtin_preflight(&blank_line_doc);
            assert_eq!(preflight_only.lines, 3, "offset={offset} ws={ws:?}");
            assert_eq!(
                preflight_only.non_blank_lines, 1,
                "offset={offset} ws={ws:?}"
            );

            let full_tail = format!("{trigger_header}{blank_line_doc}");
            let tail_summary = scan_builtin_preflight(&full_tail);
            assert_eq!(tail_summary.trigger_bits, u32::from(ALL_PREFLIGHT_BITS));
            assert_eq!(tail_summary.lines, 7, "tail offset={offset} ws={ws:?}");
            assert_eq!(
                tail_summary.non_blank_lines, 5,
                "tail offset={offset} ws={ws:?}"
            );
        }
    }
}
