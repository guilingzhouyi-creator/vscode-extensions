//! Module: fg-gate — Lexical Provenance Taint Analyzer Unit Tests
//! File Path: crates/fg-gate/src/audit_engine/polyglot_experts/shell_taint_tests.rs

#[cfg(test)]
mod tests {
    use super::super::shell_taint::scan_destructive_taint;

    #[test]
    fn detects_direct_and_multihop_tainted_deletes_plus_ps_readonly_shadow() {
        let ps_script = concat!(
            "$base = $HOME\n",
            "$target = Join-Path $base \"cache\"\n",
            "foreach ($item in $target) {\n",
            "    Remove-Item -Recurse -Force $item\n",
            "}\n",
            "$HOME = \"C:\\fake\"\n"
        );
        let ps_hits = scan_destructive_taint("scripts/bad.ps1", ps_script);
        assert!(ps_hits.iter().any(|(_, id, _)| *id == "GUARD-DESTR-001"));
        assert!(ps_hits.iter().any(|(_, id, _)| *id == "GUARD-VAR-001"));

        let sh_hits = scan_destructive_taint("scripts/bad.sh", concat!("rm -rf ", "/\n"));
        assert_eq!(sh_hits.len(), 1);
        assert_eq!(sh_hits[0].1, "GUARD-DESTR-001");
    }

    #[test]
    fn permits_legitimate_scratch_cleanup_without_false_positives() {
        let safe_ps = concat!(
            "$tmpDir = Join-Path $env:TEMP \"taxis_scratch\"\n",
            "Remove-Item $tmpDir -Recurse -Force\n",
            "if ($HOME -eq \"demo\") { Write-Output \"ok\" }\n"
        );
        let hits = scan_destructive_taint("scripts/safe.ps1", safe_ps);
        assert!(hits.is_empty(), "unexpected hits: {hits:?}");
    }
}
