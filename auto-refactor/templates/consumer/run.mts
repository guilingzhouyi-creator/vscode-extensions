#!/usr/bin/env node
/**
 * Module: Consumer Runner Template — Project-Side Ratchet Wrapper for auto-refactor
 * File Path: templates/consumer/run.mts
 * Architecture Role: Standalone project-agnostic bridge compiled via `tsc` to
 *   `templates/consumer/run.mjs`; consumers copy it beside `.auto-refactor/config.json`.
 * Dependencies & Triggers: Node >= 18 built-ins only (`node:child_process`, `node:fs`,
 *   `node:path`, `node:process`, `node:url`) plus target engine (`<engine>/dist/index.js`).
 * Responsibilities: Resolve engine/root/config/report/baseline paths; check threshold parity;
 *   evaluate `--coupling-gate`; spawn engine `scan` with ratchet + `--engine-arg`; print summary.
 * Exit Semantics & Design Rationale: 0 = clean or `--allow-missing-engine`, 1 = blocking
 *   findings / coupling-gate rejection, 2 = usage, config, threshold, or engine error.
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const EXIT_PASS = 0;
export const EXIT_BLOCKING = 1;
export const EXIT_USAGE_ERROR = 2;

const PKG_NAME = 'auto-refactor';
const STATE_DIR = '.auto-refactor';
const MAX_ANCESTOR_DEPTH = 6;
const VALUE_FLAG_RE =
    /^--(root|config|engine|format|out|baseline|baseline-granularity|fail-on-severity|compare-before|compare-after|max-coupling-delta)$/;

type JsonMap = Record<string, unknown>;

/** Parsed CLI flags returned by `parseArgs`. */
export type ParsedRunnerArgs = { _: string[]; [flag: string]: unknown };

/** Minimal JSON scan report shape consumed by `summarize`. */
export type ConsumerJsonReport = {
    summary?: JsonMap;
    issues?: Array<{ isNew?: boolean; suppression?: unknown }>;
};

/** Injectable I/O and process hooks for isolated unit testing. */
export type RunnerIo = {
    readonly stdout?: (chunk: string) => void;
    readonly stderr?: (chunk: string) => void;
    readonly cwd?: string;
    readonly env?: NodeJS.ProcessEnv;
    readonly spawnEngine?: (
        execPath: string,
        args: readonly string[],
    ) => { readonly status: number | null; readonly error?: Error };
};

const optStr = (opts: ParsedRunnerArgs, key: string): string | undefined =>
    typeof opts[key] === 'string' ? (opts[key] as string) : undefined;
const say = (io: RunnerIo, msg: string): void =>
    void (io.stdout ?? ((s) => process.stdout.write(s)))(`[auto-refactor] ${msg}\n`);
const fail = (io: RunnerIo, msg: string, code = EXIT_USAGE_ERROR): number => {
    (io.stderr ?? ((s) => process.stderr.write(s)))(`[auto-refactor] ${msg}\n`);
    return code;
};

/**
 * Parse `--flag value` / `--flag` arguments into a plain options object.
 *
 * @param argv - Process arguments after the script name.
 * @returns Parsed options plus positional leftovers.
 */
export function parseArgs(argv: readonly string[]): ParsedRunnerArgs {
    const opts: ParsedRunnerArgs = { _: [] };
    for (let i = 0; i < argv.length; i++) {
        const arg = argv[i];
        const eq = arg.indexOf('=');
        const bare = eq >= 0 ? arg.slice(0, eq) : arg;
        if (bare === '--engine-arg' || VALUE_FLAG_RE.test(bare)) {
            const value = eq >= 0 ? arg.slice(eq + 1) : argv[++i];
            if (value === undefined) throw new Error(`missing value for ${bare}`);
            if (bare === '--engine-arg') ((opts['engine-arg'] ??= []) as string[]).push(value);
            else opts[bare.slice(2)] = value;
        } else if (bare === '--update-baseline') {
            const val =
                eq >= 0
                    ? arg.slice(eq + 1)
                    : argv[i + 1]?.startsWith('--') === false
                      ? argv[++i]
                      : '';
            opts['update-baseline'] = val || true;
        } else if (arg.startsWith('--')) opts[arg.slice(2)] = true;
        else opts._.push(arg);
    }
    return opts;
}

/**
 * Locate the engine CLI: `--engine` -> `$AUTO_REFACTOR_ENGINE` -> ancestor tree walk.
 *
 * @param explicit - `--engine` value, if any.
 * @param startDir - Directory to start the ancestor walk from.
 * @param env - Environment variables map; defaults to `process.env`.
 * @returns Absolute path to `<engine>/dist/index.js`, or null when unreachable.
 */
export function findEngineCli(
    explicit?: string,
    startDir: string = process.cwd(),
    env: NodeJS.ProcessEnv = process.env,
): string | null {
    const candidates = [explicit, env.AUTO_REFACTOR_ENGINE]
        .filter(Boolean)
        .map((v) => path.resolve(v as string));
    for (
        let d = path.resolve(startDir), depth = 0;
        depth < MAX_ANCESTOR_DEPTH;
        depth++, d = path.dirname(d)
    ) {
        candidates.push(path.join(d, PKG_NAME), d);
        if (path.dirname(d) === d) break;
    }
    for (const candidate of candidates) {
        const cli = path.join(candidate, 'dist', 'index.js');
        const pkg = path.join(candidate, 'package.json');
        if (!fs.existsSync(cli) || !fs.existsSync(pkg)) continue;
        try {
            if ((JSON.parse(fs.readFileSync(pkg, 'utf8')) as { name?: string }).name === PKG_NAME)
                return cli;
        } catch {
            // intentional: unreadable or malformed package.json — keep looking
        }
    }
    return null;
}

/**
 * Assert global thresholds and analyzer options declare identical values when both exist.
 *
 * @param configPath - Project config to inspect.
 * @returns Human-readable divergence descriptions (empty when consistent).
 */
export function thresholdDivergences(configPath: string): string[] {
    const cfg = JSON.parse(fs.readFileSync(configPath, 'utf8')) as {
        thresholds?: JsonMap;
        analyzers?: Record<string, { options?: JsonMap }>;
    };
    const globals = cfg.thresholds || {};
    const divergences: string[] = [];
    for (const [analyzer, decl] of Object.entries(cfg.analyzers || {})) {
        for (const [k, v] of Object.entries(decl?.options || {})) {
            if (k in globals && JSON.stringify(globals[k]) !== JSON.stringify(v))
                divergences.push(
                    `${k}: thresholds=${JSON.stringify(globals[k])} vs ${analyzer}.options=${JSON.stringify(v)}`,
                );
        }
    }
    return divergences;
}

/**
 * Render the post-scan summary block from a JSON report.
 *
 * @param report - Parsed JSON scan report.
 * @returns Formatted summary lines.
 */
export function summarize(report: ConsumerJsonReport): string[] {
    const s = report.summary || {};
    const sev = (s.bySeverity || {}) as JsonMap;
    const newIssues = (report.issues || []).filter((i) => i.isNew && !i.suppression).length;
    const lines = [
        `files=${s.filesScanned ?? '?'} issues=${s.issuesTotal ?? '?'} ` +
            `[error=${sev.error ?? '?'}, warning=${sev.warning ?? '?'}, info=${sev.info ?? '?'}] ` +
            `suppressed=${s.suppressedCount ?? 0} ratchetNew=${newIssues}`,
    ];
    if (Array.isArray(s.disabledAnalyzers) && s.disabledAnalyzers.length)
        lines.push(`skipped (disabled) analyzers: ${s.disabledAnalyzers.join(', ')}`);
    for (const w of (s.warnings as string[] | undefined) || []) lines.push(`note: ${w}`);
    return lines;
}

/** Inputs accepted by `runCouplingGate`. */
export interface CouplingGateInput {
    /** Compiled engine CLI path. */
    readonly engineCli: string;
    /** Path to baseline source file. */
    readonly beforeFile: string;
    /** Path to updated source file. */
    readonly afterFile: string;
    /** Optional coupling delta limit flag value. */
    readonly maxCouplingDelta?: string;
}

/**
 * Run coupling gate evaluation on two versions of a source file.
 *
 * @param input - Engine CLI path, before/after file paths, and optional max coupling delta.
 * @param io - Optional stdout/stderr writers for testing.
 * @returns Exit code 0 on pass, 1 on gate rejection, or 2 on missing input/engine API.
 */
export async function runCouplingGate(
    input: CouplingGateInput,
    io: RunnerIo = {},
): Promise<number> {
    if (!fs.existsSync(input.beforeFile))
        return fail(io, `compare-before file not found: ${input.beforeFile}`);
    if (!fs.existsSync(input.afterFile))
        return fail(io, `compare-after file not found: ${input.afterFile}`);
    const engineApi = path.join(path.dirname(input.engineCli), 'api.js');
    const mod = fs.existsSync(engineApi)
        ? ((await import(pathToFileURL(engineApi).href)) as Record<
              string,
              ((...args: unknown[]) => JsonMap) | undefined
          >)
        : undefined;
    if (typeof mod?.computeIncrementalMetrics !== 'function')
        return fail(io, 'engine api missing computeIncrementalMetrics');
    const m = mod.computeIncrementalMetrics(
        fs.readFileSync(input.beforeFile, 'utf8'),
        fs.readFileSync(input.afterFile, 'utf8'),
        { maxCouplingDelta: input.maxCouplingDelta ? Number(input.maxCouplingDelta) : undefined },
    );
    if (m.verdict === 'FAILED')
        return fail(io, `coupling-gate FAILED: ${m.rejectionRationale}`, EXIT_BLOCKING);
    say(
        io,
        `coupling-gate PASSED: locDelta=${m.effectiveLocDelta}, couplingDelta=${m.couplingDelta}`,
    );
    return EXIT_PASS;
}

function resolveScanSetup(
    opts: ParsedRunnerArgs,
    projectDir: string,
    configPath: string,
    io: RunnerIo,
): { args: string[]; baseline: string; out: string; format: string } | number {
    const format = optStr(opts, 'format') || 'json';
    const granularity = optStr(opts, 'baseline-granularity');
    const severity = optStr(opts, 'fail-on-severity') || 'warning';
    if (!/^(json|sarif|text|compact)$/.test(format))
        return fail(io, `unsupported --format: ${format}`);
    if (granularity && !/^(id|grouped)$/.test(granularity))
        return fail(io, `unsupported --baseline-granularity: ${granularity}`);
    if (!/^(info|warning|error)$/.test(severity))
        return fail(io, `unsupported --fail-on-severity: ${severity}`);
    const divs = opts['check-threshold-parity'] ? thresholdDivergences(configPath) : [];
    if (divs.length > 0) return fail(io, `threshold divergence: ${divs.join('; ')}`);
    const baseline = path.resolve(
        optStr(opts, 'update-baseline') ||
            optStr(opts, 'baseline') ||
            path.join(projectDir, STATE_DIR, 'baseline.json'),
    );
    const out = path.resolve(
        optStr(opts, 'out') || path.join(projectDir, STATE_DIR, `report.${format}`),
    );
    for (const d of [baseline, out]) fs.mkdirSync(path.dirname(d), { recursive: true });
    // Keep freeze/read granularity identical so exact-id and grouped baselines never mix.
    const args = ['scan', '--root', projectDir, '--config', configPath];
    args.push('--format', format, '--out', out, '--baseline-granularity', granularity || 'grouped');
    if (opts['update-baseline']) args.push('--update-baseline', baseline);
    else {
        if (fs.existsSync(baseline)) args.push('--baseline', baseline);
        if (!opts['report-only']) args.push('--fail-on-severity', severity);
    }
    args.push(...((opts['engine-arg'] as string[] | undefined) ?? []));
    return { args, baseline, out, format };
}

/**
 * Execute the consumer runner workflow and return the resulting process exit code.
 *
 * @param argv - CLI arguments excluding node and script path.
 * @param io - Optional I/O, cwd, env, and process spawn hooks for testing.
 * @returns Exit code 0 (clean/allowed), 1 (blocking findings), or 2 (usage/engine/config error).
 */
export async function runConsumerRunner(
    argv: readonly string[] = process.argv.slice(2),
    io: RunnerIo = {},
): Promise<number> {
    let opts: ParsedRunnerArgs;
    try {
        opts = parseArgs(argv);
    } catch (error: unknown) {
        return fail(io, error instanceof Error ? error.message : String(error));
    }
    const projectDir = path.resolve(io.cwd ?? process.cwd(), optStr(opts, 'root') || '.');
    if (!fs.existsSync(projectDir)) return fail(io, `project root not found: ${projectDir}`);

    // Answer --coupling-gate first so CI diff checks need no `.auto-refactor/config.json`.
    if (opts['coupling-gate']) {
        const [before, after] = [optStr(opts, 'compare-before'), optStr(opts, 'compare-after')];
        if (!before || !after)
            return fail(
                io,
                '--coupling-gate requires --compare-before <file> and --compare-after <file>',
            );
        const gateCli = findEngineCli(optStr(opts, 'engine'), projectDir, io.env);
        return gateCli
            ? runCouplingGate(
                  {
                      engineCli: gateCli,
                      beforeFile: path.resolve(projectDir, before),
                      afterFile: path.resolve(projectDir, after),
                      maxCouplingDelta: optStr(opts, 'max-coupling-delta'),
                  },
                  io,
              )
            : fail(io, 'engine build not found for coupling-gate');
    }

    const configPath = path.resolve(
        optStr(opts, 'config') || path.join(projectDir, STATE_DIR, 'config.json'),
    );
    if (!fs.existsSync(configPath)) return fail(io, `config not found: ${configPath}`);
    const setup = resolveScanSetup(opts, projectDir, configPath, io);
    if (typeof setup === 'number') return setup;

    const engineCli = findEngineCli(optStr(opts, 'engine'), projectDir, io.env);
    if (!engineCli && opts['allow-missing-engine']) {
        say(io, 'engine not found — skipped (--allow-missing-engine)');
        return EXIT_PASS;
    }
    if (!engineCli)
        return fail(
            io,
            'engine build not found; pass --engine <dir>, set AUTO_REFACTOR_ENGINE, or --allow-missing-engine',
        );

    const spawnRunner =
        io.spawnEngine ?? ((bin, a) => spawnSync(bin, [...a], { stdio: 'inherit' }));
    const spawnResult = spawnRunner(process.execPath, [engineCli, ...setup.args]);
    if (spawnResult.error) return fail(io, `failed to spawn engine: ${spawnResult.error.message}`);
    const code = spawnResult.status ?? EXIT_USAGE_ERROR;
    if (code === EXIT_PASS && opts['update-baseline'])
        say(io, `baseline written: ${setup.baseline}`);
    if (!opts.quiet && setup.format === 'json' && fs.existsSync(setup.out)) {
        try {
            const rpt = JSON.parse(fs.readFileSync(setup.out, 'utf8')) as ConsumerJsonReport;
            for (const line of summarize(rpt)) say(io, line);
            say(io, `report: ${setup.out}`);
        } catch {
            // intentional: non-fatal — the engine verdict is already the source of truth
        }
    }
    return code;
}

const normEntry = (p: string): string => {
    const r = fs.existsSync(p) ? fs.realpathSync(p) : path.resolve(p);
    return process.platform === 'win32' ? r.toLowerCase() : r;
};
if (process.argv[1] && normEntry(process.argv[1]) === normEntry(fileURLToPath(import.meta.url)))
    process.exit(await runConsumerRunner(process.argv.slice(2)));
