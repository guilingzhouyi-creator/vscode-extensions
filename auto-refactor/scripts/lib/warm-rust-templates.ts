/**
 * Module: Verification Helper — Warm-Scan Rust Corpus Templates & Config Preset
 * File Path: scripts/lib/warm-rust-templates.ts
 * Architecture Role: Supplies canonical Rust synthetic corpus templates and config defaults
 *   for `scripts/validate-warm.ts`.
 * Dependencies & Triggers: Imports shared config types from `./warm-corpus-templates`; consumed
 *   by `scripts/lib/warm-scenario-harness.ts`.
 * Responsibilities:
 *   1. Provide canonical Rust fixture templates (`WARM_RUST_TEMPLATES`) for parity scans.
 *   2. Provide the default Rust `auto-refactor.config.json` preset (`DEFAULT_RUST_WARM_CONFIG`).
 * Exit Semantics & Design Rationale: Split from `warm-corpus-templates.ts` so every fixture
 *   module stays comfortably within the 240 weighted ELOC single-file ceiling.
 */

import {
    DEFAULT_WARM_ANALYZERS,
    type WarmCorpusConfigFile,
    type WarmThresholdConfig,
} from './warm-corpus-templates';

const DEFAULT_RUST_THRESHOLDS: WarmThresholdConfig = Object.freeze({
    magicNumberMin: 2,
    duplicateLiteralThreshold: 2,
    hardcodedStringMinLength: 3,
    fileLinesWarn: 40,
    fileLinesFail: 80,
    fileFunctionsWarn: 6,
    complexityWarn: 5,
    complexityFail: 10,
});

const DOC_OPEN = '/**';
const DOC_CLOSE = '*/';

/** Canonical Rust fixture templates for cross-language warm equivalence checks. */
export const WARM_RUST_TEMPLATES: Readonly<Record<string, string>> = Object.freeze({
    magic: `pub fn clamp(v: i32) -> i32 {
    if v > 100 { return 100; }
    if v < -100 { return -100; }
    v
}

pub const LIMIT: i32 = 100;

${DOC_OPEN} Public Rust scorer that repeats 100 for duplicate-literal coverage. ${DOC_CLOSE}pub fn rate(x: i32) -> i32 {
    x * 100 + 100 - 100
}
`,
    greet: `pub fn greet(name: &str) -> String {
    let msg = "hello world";
    println!("{} {}", msg, name);
    format!("{} {}", msg, name)
}

${DOC_OPEN} Public Rust helper returning the shared hardcoded greeting. ${DOC_CLOSE}pub fn bye() -> String {
    "hello world".to_string()
}
`,
    order: `pub struct Order {
    pub id: u64,
    pub total: i64,
}

impl Order {
    ${DOC_OPEN} Constructs an Order with the given id and total for the method fixtures. ${DOC_CLOSE}    pub fn new(id: u64, total: i64) -> Self {
        Order { id, total }
    }

    ${DOC_OPEN} Applies a percentage-based discount to the order total for complexity coverage. ${DOC_CLOSE}    pub fn apply_discount(&self, rate: i64) -> i64 {
        if rate > 50 { return self.total / 2; }
        if rate > 20 { return self.total - rate; }
        self.total
    }

    ${DOC_OPEN} Classifies the order total relative to a threshold as large, ok, or empty. ${DOC_CLOSE}    pub fn status(&self, threshold: i64) -> &'static str {
        if self.total > threshold {
            "large"
        } else if self.total > 0 {
            "ok"
        } else {
            "empty"
        }
    }
}

${DOC_OPEN} Public nesting-heavy helper that exercises Rust complexity measurement. ${DOC_CLOSE}pub fn heavy(a: i32, b: i32, c: i32) -> i32 {
    let mut out = 0;
    if a > 0 {
        if b > 0 {
            if c > 0 {
                out = a + b + c;
            } else {
                out = a + b;
            }
        } else {
            out = a;
        }
    }
    match out {
        0 => 1,
        1 => 2,
        2 => 3,
        _ => 0,
    }
}
`,
    legacy: `fn compute(a: i32, b: i32) -> i32 {
    if a > 5 {
        return b * 100;
    }
    a + 100
}

fn main() {
    let closure = |x: i32| x * 2;
    println!("legacy start");
    let name = "legacy name";
    println!("{} {}", closure(21), name);
}
`,
});

/** Static `auto-refactor.config.json` payload for the Rust warm-scan corpus. */
export const DEFAULT_RUST_WARM_CONFIG: WarmCorpusConfigFile = Object.freeze({
    format: 'json',
    failOnIssue: false,
    include: ['**/*.rs'],
    exclude: ['node_modules', 'target', '.git', 'dist'],
    thresholds: DEFAULT_RUST_THRESHOLDS,
    analyzers: DEFAULT_WARM_ANALYZERS,
    customAnalyzers: [],
    logLevel: 'silent',
    workers: 1,
    respectGitignore: false,
    failOnAnalyzerError: true,
});
