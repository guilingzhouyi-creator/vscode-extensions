/**
 * Module: Unit Test — 9-Scenario Golden Engine Equivalence Suite
 * File Path: tests/unit/scanner/engine-equivalence.test.ts
 * Architecture Role: Verifies behavioral equivalence across samples, TS/Rust corpora,
 *   workers=1/4, and TypeScript vs Oxc parsers against committed golden baselines.
 * Dependencies & Triggers: Consumes vitest and dist/api; triggered by `npm run test:unit`,
 *   `npm test`, and `scripts/bench-baselines.ts`.
 * Responsibilities:
 *   1. Build deterministic TS and Rust equivalence corpora in isolated temp directories;
 *   2. Execute all 9 equivalence scenarios and assert byte-identical normalized JSON parity
 *      against `scripts/baselines/*.json`.
 * Exit Semantics & Design Rationale: Temp directories live in os.tmpdir() and are removed
 *   in afterAll so the repository worktree remains spotless.
 */

import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import type { ScanReport } from '../../../src/core/types';

const require = createRequire(import.meta.url);
const { scan } = require('../../../dist/api') as typeof import('../../../src/api');

const REPO_ROOT = path.resolve(__dirname, '..', '..', '..');
const SAMPLES_DIR = path.join(REPO_ROOT, 'samples');
const BASELINES_DIR = path.join(REPO_ROOT, 'scripts', 'baselines');

const TS_TEMPLATES: Readonly<Record<string, string>> = {
    magicNum: `export function clamp(v: number): number {
  if (v > 100) return 100;
  if (v < -100) return -100;
  return v;
}
/** Exported numeric boundary used by the magic-number fixture. */\
export const LIMIT = 100;
/** Exported scoring helper that repeats 100 for duplicate-literal detection. */\
export function rate(x: number): number {
  // 100 repeated several times -> duplicate-literal
  return x * 100 + 100 - 100;
}
`,
    hardStr: `export function greet(name: string): string {
  const msg = 'hello world';
  console.log('hello world');
  return 'hello world ' + name;
}
/** Exported no-argument helper returning the repeated hardcoded string. */\
export function bye(): string {
  return 'hello world';
}
`,
    i18n: `function t(s: string): string { return s; }
/** Exported page helper that concatenates two i18n strings through t(). */\
export function page(): string {
  const a = t('welcome message');
  const b = t('goodbye message');
  return a + b;
}
`,
    binding: `export const handler = () => {
  const self = () => { return 'inner'; };
  const obj = { onClick: () => { return self(); } };
  obj.onClick = () => 42;
  exports.foo = function () { return 7; };
  return obj.onClick();
};
`,
    cls: `export class Widget {
  private count = 0;
  inc(): void { this.count = this.count + 1; }
  dec(): void { this.count = this.count - 1; }
  get(): number { return this.count; }
  heavy(a: number, b: number, c: number): number {
    if (a > 0) { if (b > 0) { if (c > 0) return a + b + c; else return a + b; } else return a; }
    else if (a < 0) return -a;
    return 0;
  }
}
`,
    complex: `export function decide(x: number, y: number, z: number): string {
  let out = '';
  if (x === 1) out += 'a'; else if (x === 2) out += 'b'; else if (x === 3) out += 'c'; else out += 'd';
  if (y === 1) out += 'A'; else if (y === 2) out += 'B'; else if (y === 3) out += 'C'; else out += 'D';
  if (z === 1) out += '1'; else if (z === 2) out += '2'; else if (z === 3) out += '3'; else out += '4';
  switch (out.length) {
    case 1: return out + 'x';
    case 2: return out + 'y';
    case 3: return out + 'z';
    default: return out;
  }
}
`,
};

const RUST_TEMPLATES: Readonly<Record<string, string>> = {
    magic: 'pub fn clamp(v: i32) -> i32 {\n    if v > 100 { return 100; }\n    if v < -100 { return -100; }\n    v\n}\n\npub const LIMIT: i32 = 100;\n\n/** Public Rust scorer that repeats 100 for duplicate-literal coverage. */pub fn rate(x: i32) -> i32 {\n    x * 100 + 100 - 100\n}\n',
    greet: 'pub fn greet(name: &str) -> String {\n    let msg = "hello world";\n    println!("{} {}", msg, name);\n    format!("{} {}", msg, name)\n}\n\n/** Public Rust helper returning the shared hardcoded greeting. */pub fn bye() -> String {\n    "hello world".to_string()\n}\n',
    order: [
        'pub struct Order {',
        '    pub id: u64,',
        '    pub total: i64,',
        '}',
        '',
        'impl Order {',
        '    /** Constructs an Order with the given id and total for the method fixtures. */    pub fn new(id: u64, total: i64) -> Self {',
        '        Order { id, total }',
        '    }',
        '',
        '    /** Applies a percentage-based discount to the order total for complexity coverage. */    pub fn apply_discount(&self, rate: i64) -> i64 {',
        '        if rate > 50 { return self.total / 2; }',
        '        if rate > 20 { return self.total - rate; }',
        '        self.total',
        '    }',
        '',
        "    /** Classifies the order total relative to a threshold as large, ok, or empty. */    pub fn status(&self, threshold: i64) -> &'static str {",
        '        if self.total > threshold {',
        '            "large"',
        '        } else if self.total > 0 {',
        '            "ok"',
        '        } else {',
        '            "empty"',
        '        }',
        '    }',
        '}',
        '',
        '/** Public nesting-heavy helper that exercises Rust complexity measurement. */pub fn heavy(a: i32, b: i32, c: i32) -> i32 {',
        '    let mut out = 0;',
        '    if a > 0 {',
        '        if b > 0 {',
        '            if c > 0 {\n                out = a + b + c;\n            } else {\n                out = a + b;\n            }',
        '        } else {\n            out = a;\n        }',
        '    }',
        '    match out {\n        0 => 1,\n        1 => 2,\n        2 => 3,\n        _ => 0,\n    }',
        '}\n',
    ].join('\n'),
    legacy: 'fn compute(a: i32, b: i32) -> i32 {\n    if a > 5 {\n        return b * 100;\n    }\n    a + 100\n}\n\nfn main() {\n    let closure = |x: i32| x * 2;\n    println!("legacy start");\n    let name = "legacy name";\n    println!("{} {}", closure(21), name);\n}\n',
};

function normalizeEquivalenceReport(report: ScanReport): string {
    const byId = (a: { id: string }, b: { id: string }) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
    const byFile = (a: { file: string }, b: { file: string }) =>
        a.file < b.file ? -1 : a.file > b.file ? 1 : 0;
    const issues = report.issues
        .map(({ id, analyzer, rule, severity, message, location, detail }) => ({
            id,
            analyzer,
            rule,
            severity,
            message,
            location,
            detail,
        }))
        .sort(byId);
    const fileMetrics = report.fileMetrics.map((m) => ({ ...m })).sort(byFile);
    const { filesScanned, issuesTotal, byAnalyzer, bySeverity } = report.summary;
    return `${JSON.stringify({ filesScanned, issuesTotal, byAnalyzer, bySeverity, issues, fileMetrics }, null, 2)}\n`;
}

function createTsEquivalenceCorpus(dir: string): void {
    fs.mkdirSync(path.join(dir, 'src'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'ignored'), { recursive: true });
    const w = (rel: string, content: string) => fs.writeFileSync(path.join(dir, rel), content);
    for (const [name, content] of Object.entries(TS_TEMPLATES)) {
        for (let k = 0; k < 4; k++) w(`src/unit_${name}_${k}.ts`, content);
    }
    const bigFns = Array.from(
        { length: 12 },
        (_, n) =>
            `export function fn${n}(x: number): number {\n  let s = 0;\n  if (x > ${n}) s += ${n};\n  if (x < ${n}) s -= ${n};\n  return s + ${n};\n}\n`,
    ).join('');
    const bigTokens = Array.from(
        { length: 8 },
        (_, n) => `export const TOKEN${n} = 'shared token';\n`,
    ).join('');
    w('src/bigfile.ts', `${bigFns}export const TAG = 'shared token';\n${bigTokens}`);
    w(
        'src/legacy.js',
        `function compute(a, b) {\n  if (a > 5) { return b * 100; }\n  return a + 100;\n}\nconsole.log('legacy start');\nconst NAME = 'legacy name';\nmodule.exports = { compute };\n`,
    );
    w(
        'ignored/skip.ts',
        `export const SECRET = 'should not be scanned';\n/** Exported fixture in an ignored directory; proves gitignore excludes it. */\\\nexport function hidden(): number { return 999; }\n`,
    );
    w('.gitignore', 'ignored/\n');
    const constOpts = {
        magicNumberMin: 2,
        duplicateLiteralThreshold: 3,
        hardcodedStringMinLength: 3,
    };
    const noConsoleOpts = { severity: 'warning', allowed: ['error'] };
    const config = {
        $schema: './config.schema.json',
        format: 'json',
        failOnIssue: false,
        include: ['**/*.ts', '**/*.tsx', '**/*.js', '**/*.jsx'],
        exclude: ['node_modules', '.git', 'dist', 'build', 'out', 'coverage'],
        thresholds: {
            ...constOpts,
            fileLinesWarn: 400,
            fileLinesFail: 800,
            fileFunctionsWarn: 15,
            complexityWarn: 8,
            complexityFail: 12,
        },
        analyzers: {
            constants: { enabled: true, options: constOpts },
            'large-file': {
                enabled: true,
                options: { fileLinesWarn: 50, fileLinesFail: 100, fileFunctionsWarn: 5 },
            },
            complexity: { enabled: true, options: { complexityWarn: 5, complexityFail: 10 } },
            'no-console': { enabled: true, options: noConsoleOpts },
        },
        customAnalyzers: [
            {
                name: 'no-console',
                module: path.join(SAMPLES_DIR, 'dist', 'analyzers', 'no-console.js'),
                enabled: true,
                signals: ['LITERAL'],
                track: 'fast',
                options: noConsoleOpts,
            },
        ],
        logLevel: 'info',
        workers: 1,
        respectGitignore: true,
        failOnAnalyzerError: false,
    };
    w('auto-refactor.config.json', JSON.stringify(config, null, 2) + '\n');
}

function createRustEquivalenceCorpus(dir: string): void {
    fs.mkdirSync(path.join(dir, 'src'), { recursive: true });
    for (const [name, content] of Object.entries(RUST_TEMPLATES)) {
        fs.writeFileSync(path.join(dir, `src/${name}.rs`), content);
    }
    const config = {
        format: 'json',
        failOnIssue: false,
        include: ['**/*.rs'],
        exclude: ['node_modules', 'target', '.git', 'dist'],
        thresholds: {
            magicNumberMin: 2,
            duplicateLiteralThreshold: 2,
            hardcodedStringMinLength: 3,
            fileLinesWarn: 40,
            fileLinesFail: 80,
            fileFunctionsWarn: 6,
            complexityWarn: 5,
            complexityFail: 10,
        },
        analyzers: {
            constants: { enabled: true },
            'large-file': { enabled: true },
            complexity: { enabled: true },
        },
        logLevel: 'silent',
        workers: 1,
        respectGitignore: false,
        failOnAnalyzerError: true,
    };
    fs.writeFileSync(
        path.join(dir, 'auto-refactor.config.json'),
        JSON.stringify(config, null, 2) + '\n',
    );
}

describe('9-Scenario Equivalence Matrix (TS, Workers, Rust, Oxc)', () => {
    let tempRoot = '';
    let tsCorpusDir = '';
    let rustCorpusDir = '';

    beforeAll(() => {
        tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-equiv-suite-'));
        tsCorpusDir = path.join(tempRoot, 'ts-corpus');
        rustCorpusDir = path.join(tempRoot, 'rust-corpus');
        createTsEquivalenceCorpus(tsCorpusDir);
        createRustEquivalenceCorpus(rustCorpusDir);
    });

    afterAll(() => {
        if (tempRoot && fs.existsSync(tempRoot)) {
            fs.rmSync(tempRoot, { recursive: true, force: true });
        }
    });

    it('matches committed golden baselines across all 9 scenarios', async () => {
        const samplesCfg = path.join(SAMPLES_DIR, 'auto-refactor.config.json');
        const samplesCustomCfg = path.join(SAMPLES_DIR, 'auto-refactor.custom.config.json');
        const tsCfg = path.join(tsCorpusDir, 'auto-refactor.config.json');
        const rsCfg = path.join(rustCorpusDir, 'auto-refactor.config.json');
        const scenarios: Array<[string, string, string, number, 'oxc' | undefined, string]> = [
            ['samples-default', SAMPLES_DIR, samplesCfg, 1, undefined, 'samples-default'],
            ['samples-custom', SAMPLES_DIR, samplesCustomCfg, 1, undefined, 'samples-custom'],
            ['corpus-inproc', tsCorpusDir, tsCfg, 1, undefined, 'corpus-inproc'],
            ['corpus-workers', tsCorpusDir, tsCfg, 4, undefined, 'corpus-workers'],
            ['rust-inproc', rustCorpusDir, rsCfg, 1, undefined, 'rust-inproc'],
            ['rust-workers', rustCorpusDir, rsCfg, 4, undefined, 'rust-workers'],
            ['samples-default-oxc', SAMPLES_DIR, samplesCfg, 1, 'oxc', 'samples-default'],
            ['corpus-inproc-oxc', tsCorpusDir, tsCfg, 1, 'oxc', 'corpus-inproc'],
            ['corpus-workers-oxc', tsCorpusDir, tsCfg, 4, 'oxc', 'corpus-workers'],
        ];

        for (const [name, root, configFile, workers, parser, baseline] of scenarios) {
            const report = await scan({
                root,
                configFile,
                workers,
                format: 'json',
                logLevel: 'silent',
                parser,
            });
            const actualJson = normalizeEquivalenceReport(report).trimEnd();
            const baselinePath = path.join(BASELINES_DIR, `${baseline}.json`);
            expect(fs.existsSync(baselinePath)).toBe(true);
            const expectedJson = fs.readFileSync(baselinePath, 'utf8').trimEnd();
            expect(actualJson, `scenario ${name} drifted from baseline`).toBe(expectedJson);
        }
    }, 60_000);
});
