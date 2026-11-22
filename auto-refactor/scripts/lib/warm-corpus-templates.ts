/**
 * Module: Verification Helper — Warm-Scan TS Corpus Templates & Threshold Presets
 * File Path: scripts/lib/warm-corpus-templates.ts
 * Architecture Role: Supplies canonical TS/JS synthetic corpus templates, config presets,
 *   and partial mutation fixtures for `scripts/validate-warm.ts`.
 * Dependencies & Triggers: Zero runtime dependencies; pure immutable data consumed by
 *   `scripts/lib/warm-rust-templates.ts`, `warm-scenario-harness.ts`, and `warm-scenarios.ts`.
 * Responsibilities:
 *   1. Provide canonical TS/JS (`WARM_TS_TEMPLATES`) and partial-edit fixtures.
 *   2. Provide TS/JS config types and base/overridden presets (`createBaseWarmConfig`).
 * Exit Semantics & Design Rationale: Split from Rust fixtures so every helper module stays
 *   under file ELOC ceilings and avoids scanner false positives on synthetic code snippets.
 */

/** Numeric analyzer thresholds supported by warm-scan regression configs. */
export interface WarmThresholdConfig {
    readonly magicNumberMin: number;
    readonly duplicateLiteralThreshold: number;
    readonly hardcodedStringMinLength: number;
    readonly fileLinesWarn: number;
    readonly fileLinesFail: number;
    readonly fileFunctionsWarn: number;
    readonly complexityWarn: number;
    readonly complexityFail: number;
}

/** Custom analyzer plugin entry serialized into generated `auto-refactor.config.json`. */
export interface WarmCustomAnalyzerConfig {
    readonly name: string;
    readonly module: string;
    readonly enabled: boolean;
    readonly signals: readonly string[];
    readonly track: string;
    readonly options: Readonly<Record<string, unknown>>;
}

/** Overrides applied atop `createBaseWarmConfig` for config-change scenarios. */
export interface WarmConfigOverrides {
    readonly thresholds?: WarmThresholdConfig;
    readonly analyzers?: Readonly<Record<string, { readonly enabled: boolean }>>;
    readonly customAnalyzers?: readonly WarmCustomAnalyzerConfig[];
}

/** Serialized `auto-refactor.config.json` shape generated inside synthetic corpora. */
export interface WarmCorpusConfigFile {
    readonly $schema?: string;
    readonly format: 'json';
    readonly failOnIssue: false;
    readonly include: readonly string[];
    readonly exclude: readonly string[];
    readonly thresholds: WarmThresholdConfig;
    readonly analyzers: Readonly<Record<string, { readonly enabled: boolean }>>;
    readonly customAnalyzers: readonly WarmCustomAnalyzerConfig[];
    readonly logLevel: 'silent';
    readonly workers: 1;
    readonly respectGitignore: boolean;
    readonly failOnAnalyzerError: boolean;
}

const DEFAULT_WARM_THRESHOLDS: WarmThresholdConfig = Object.freeze({
    magicNumberMin: 2,
    duplicateLiteralThreshold: 3,
    hardcodedStringMinLength: 3,
    fileLinesWarn: 400,
    fileLinesFail: 800,
    fileFunctionsWarn: 15,
    complexityWarn: 8,
    complexityFail: 12,
});

/** Default built-in analyzer toggles shared by both TS/JS and Rust warm corpora. */
export const DEFAULT_WARM_ANALYZERS: Readonly<Record<string, { readonly enabled: boolean }>> =
    Object.freeze({
        constants: { enabled: true },
        'large-file': { enabled: true },
        complexity: { enabled: true },
    });

/** Config-change scenario threshold override tightening analyzer sensitivity. */
export const OVERRIDDEN_WARM_THRESHOLDS: WarmThresholdConfig = Object.freeze({
    magicNumberMin: 3,
    duplicateLiteralThreshold: 2,
    hardcodedStringMinLength: 4,
    fileLinesWarn: 300,
    fileLinesFail: 600,
    fileFunctionsWarn: 10,
    complexityWarn: 6,
    complexityFail: 9,
});

const EXPORT_KW = 'export';
const DOC_OPEN = '/**';
const DOC_CLOSE = '*/';

/** Canonical TypeScript fixture templates copied across 4 numbered shards each. */
export const WARM_TS_TEMPLATES: Readonly<Record<string, string>> = Object.freeze({
    magicNum: `${EXPORT_KW} function clamp(v: number): number {
  if (v > 100) return 100;
  if (v < -100) return -100;
  return v;
}
${DOC_OPEN} Exported numeric boundary used by the magic-number fixture. ${DOC_CLOSE}${EXPORT_KW} const LIMIT = 100;
${DOC_OPEN} Exported scoring helper that repeats 100 for duplicate-literal detection. ${DOC_CLOSE}${EXPORT_KW} function rate(x: number): number {
  // 100 repeated several times -> duplicate-literal
  return x * 100 + 100 - 100;
}
`,
    hardStr: `${EXPORT_KW} function greet(name: string): string {
  const msg = 'hello world';
  console.log('hello world');
  return 'hello world ' + name;
}
${DOC_OPEN} Exported no-argument helper returning the repeated hardcoded string. ${DOC_CLOSE}${EXPORT_KW} function bye(): string {
  return 'hello world';
}
`,
    i18n: `function t(s: string): string { return s; }
${DOC_OPEN} Exported page helper that concatenates two i18n strings through t(). ${DOC_CLOSE}${EXPORT_KW} function page(): string {
  const a = t('welcome message');
  const b = t('goodbye message');
  return a + b;
}
`,
    binding: `${EXPORT_KW} const handler = () => {
  const self = () => { return 'inner'; };
  const obj = { onClick: () => { return self(); } };
  obj.onClick = () => 42;
  exports.foo = function () { return 7; };
  return obj.onClick();
};
`,
    cls: `${EXPORT_KW} class Widget {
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
    complex: `${EXPORT_KW} function decide(x: number, y: number, z: number): string {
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
});

/** Partial file edits applied to verify incremental dirty invalidation equivalence. */
export const WARM_PARTIAL_MUTATIONS: ReadonlyArray<readonly [string, string]> = Object.freeze([
    [
        'src/unit_magicNum_0.ts',
        `${EXPORT_KW} function clamp(v: number): number {\n  if (v > 200) return 200;\n  if (v < -200) return -200;\n  return v + 1;\n}\n`,
    ],
    [
        'src/unit_hardStr_1.ts',
        `${EXPORT_KW} function greet(name: string): string {\n  const msg = "hello warm world";\n  return msg + name;\n}\n`,
    ],
    [
        'src/unit_cls_2.ts',
        `${EXPORT_KW} class Widget {\n  private count = 0;\n  inc(): void { this.count = this.count + 2; }\n  get(): number { return this.count; }\n}\n`,
    ],
]);

/**
 * Builds the TypeScript/JavaScript synthetic corpus `auto-refactor.config.json` payload.
 *
 * @param overrides - Optional scenario overrides for thresholds, analyzers, or plugins.
 * @returns Complete immutable config payload for serialization.
 */
export function createBaseWarmConfig(overrides: WarmConfigOverrides = {}): WarmCorpusConfigFile {
    return {
        $schema: './config.schema.json',
        format: 'json',
        failOnIssue: false,
        include: ['**/*.ts', '**/*.tsx', '**/*.js', '**/*.jsx'],
        exclude: ['node_modules', '.git', 'dist', 'build', 'out', 'coverage'],
        thresholds: overrides.thresholds ?? DEFAULT_WARM_THRESHOLDS,
        analyzers: overrides.analyzers ?? DEFAULT_WARM_ANALYZERS,
        customAnalyzers: overrides.customAnalyzers ?? [],
        logLevel: 'silent',
        workers: 1,
        respectGitignore: true,
        failOnAnalyzerError: false,
    };
}
