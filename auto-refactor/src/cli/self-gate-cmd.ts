/**
 * Module: CLI — Self-Hosted Quality Ratchet Gate Runner
 * File Path: src/cli/self-gate-cmd.ts
 * Architecture Role: Top-level dispatcher for `auto-refactor self-gate <self|comments|slice>`
 *   and executor for the `self` baseline ratchet scan.
 * Dependencies & Triggers: Triggered by `src/index.ts`; consumes `scan` from `../api`, argument
 *   helpers from `./self-gate-args`, comments gate from `./self-gate-comments`, and slice gate
 *   from `./self-gate-slice-helper`.
 * Responsibilities:
 *   1. Validate subcommand and preconditions for `self` ratchet execution.
 *   2. Execute full `self` baseline scan and prevent unapproved baseline expansion.
 *   3. Dispatch `comments` and `slice` subcommands to their dedicated gate modules.
 * Exit Semantics & Design Rationale: Strictly async I/O; returns 0 on pass, 1 on new blocking
 *   findings or unapproved baseline growth, and 2 on usage or runtime errors.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { scan } from '../api';
import type { ScanReport, Severity } from '../core/types';
import {
    BASELINE_GROUPED,
    computeRatchetExitCode,
    countBaselineIssues,
    DIR_BASELINES,
    ENCODING_UTF8,
    EXIT_BLOCK,
    EXIT_PASS,
    EXIT_USAGE_ERROR,
    LOG_LEVEL_WARN,
    MAX_PREVIEW_ISSUES,
    parseSelfGateArgs,
    checkPathExists,
    SEVERITY_WEIGHT_MAP,
    type ParsedSelfGateArgs,
} from './self-gate-args';
import { runCommentsRatchetGate } from './self-gate-comments';
import { runSliceSelfGate } from './self-gate-slice-helper';

const VALID_SUBCOMMANDS = new Set<string>(['self', 'comments', 'slice']);
const SELF_INCLUDE_GLOBS = ['src/**/*.ts', 'scripts/**/*.ts', 'crates/**/*.rs'];

async function readBaselineIssueCount(filePath: string): Promise<number> {
    try {
        return countBaselineIssues(await fs.promises.readFile(filePath, ENCODING_UTF8));
    } catch {
        return 0;
    }
}

function reportSelfBlockingFindings(report: ScanReport, severity: string): number {
    const targetWeight = SEVERITY_WEIGHT_MAP[severity] ?? 2;
    const blocking = report.issues.filter(
        (issue) =>
            issue.isNew &&
            !issue.suppression &&
            !issue.clusteredInto &&
            (SEVERITY_WEIGHT_MAP[issue.severity] ?? 1) >= targetWeight,
    );
    for (const issue of blocking.slice(0, MAX_PREVIEW_ISSUES)) {
        const fix = issue.suggestion ? ` -> 建议: ${issue.suggestion}` : '';
        process.stdout.write(
            `[gate:self]   NEW ${issue.severity}: ${issue.analyzer}/${issue.rule} ` +
                `${issue.location.file}:${issue.location.start.line} — ${issue.message}${fix}\n`,
        );
    }
    if (blocking.length > MAX_PREVIEW_ISSUES) {
        process.stdout.write(
            `[gate:self]   … and ${blocking.length - MAX_PREVIEW_ISSUES} more new finding(s)\n`,
        );
    }
    process.stdout.write(
        `[gate:self] files=${report.summary.filesScanned} issues=${report.summary.issuesTotal} ` +
            `suppressed=${report.summary.suppressedCount ?? 0} ` +
            `newBlocking(${severity})=${blocking.length}\n`,
    );
    return blocking.length;
}

async function validateSelfPreconditions(
    options: ParsedSelfGateArgs,
    baselinePath: string,
): Promise<number | null> {
    const { severity, update, root } = options;
    if (!Object.prototype.hasOwnProperty.call(SEVERITY_WEIGHT_MAP, severity)) {
        process.stderr.write(`[gate:self] invalid --severity: ${severity}\n`);
        return EXIT_USAGE_ERROR;
    }
    if (!update && !(await checkPathExists(baselinePath))) {
        process.stderr.write(
            `[gate:self] baseline missing: ${path.relative(root, baselinePath)}\n` +
                '[gate:self] run "auto-refactor self-gate self --update" ' +
                'to freeze the current state first\n',
        );
        return EXIT_USAGE_ERROR;
    }
    return null;
}

async function executeSelfScan(
    options: ParsedSelfGateArgs,
    configPath: string,
    baselinePath: string,
): Promise<ScanReport | null> {
    const { severity, update, forceExpand, root } = options;
    const hasConfig = await checkPathExists(configPath);
    const modeOptions = update
        ? {
              updateBaseline: baselinePath,
              forceBaselineExpand: forceExpand,
              baselineRatchetDown: !forceExpand,
          }
        : { baseline: baselinePath, failOnSeverity: severity as Severity };
    try {
        return await scan({
            root,
            configFile: hasConfig ? configPath : undefined,
            include: SELF_INCLUDE_GLOBS,
            baselineGranularity: BASELINE_GROUPED,
            cache: false,
            daemon: 'off',
            logLevel: LOG_LEVEL_WARN,
            ...modeOptions,
        });
    } catch (error: unknown) {
        const message = error instanceof Error ? error.message : String(error);
        process.stderr.write(`[gate:self] failed to run scan: ${message}\n`);
        return null;
    }
}

async function checkBaselineExpansion(
    baselinePath: string,
    oldTotal: number,
    forceExpand: boolean,
): Promise<number> {
    const newTotal = await readBaselineIssueCount(baselinePath);
    const delta = newTotal - oldTotal;
    const deltaStr = delta <= 0 ? `${delta}` : `+${delta}`;
    process.stdout.write(
        `[gate:self] baseline count: ${oldTotal} -> ${newTotal} (delta: ${deltaStr})\n`,
    );
    if (!forceExpand && delta > 0) {
        process.stderr.write(
            `[gate:self] ERROR: Baseline expanded by +${delta} issues (${oldTotal} -> ${newTotal})!\n` +
                '[gate:self] Ratchet Principle Violation: baseline may only shrink ' +
                'or stay equal. Use --force-expand to override.\n',
        );
        return EXIT_BLOCK;
    }
    return EXIT_PASS;
}

async function runSelfRatchetGate(options: ParsedSelfGateArgs): Promise<number> {
    const { severity, update, forceExpand, root } = options;
    const configPath = path.join(root, 'auto-refactor.config.json');
    const baselinePath = path.join(root, DIR_BASELINES, 'self-scan.baseline.json');

    const preconditionExit = await validateSelfPreconditions(options, baselinePath);
    if (preconditionExit !== null) return preconditionExit;

    await fs.promises.mkdir(path.dirname(baselinePath), { recursive: true });
    const oldBaselineTotal = update ? await readBaselineIssueCount(baselinePath) : 0;

    const report = await executeSelfScan(options, configPath, baselinePath);
    if (!report) return EXIT_USAGE_ERROR;

    const newBlockingCount = reportSelfBlockingFindings(report, severity);
    if (update) {
        const expandExit = await checkBaselineExpansion(
            baselinePath,
            oldBaselineTotal,
            forceExpand,
        );
        if (expandExit !== EXIT_PASS) return expandExit;
    }

    const scanCode = update ? EXIT_PASS : computeRatchetExitCode(report, severity);
    const finalCode = !update && newBlockingCount > 0 ? Math.max(EXIT_BLOCK, scanCode) : scanCode;
    const label = update ? 'baseline updated' : `self-scan ratchet (severity=${severity})`;
    process.stdout.write(
        `[gate:self] ${label} → ${finalCode === EXIT_PASS ? '✔ PASS' : '✖ BLOCK'}\n`,
    );
    return finalCode;
}

/**
 * Executes `auto-refactor self-gate <self|comments|slice>` in-process and returns exit code.
 *
 * Concurrency: Reentrant async entry point; isolated per invocation root and baseline paths.
 *
 * @param args - CLI argument tokens following `self-gate`.
 * @returns Exit code 0 (pass), 1 (gate block), or 2 (usage/precondition/runtime error).
 */
export async function runSelfGateCommand(args: readonly string[]): Promise<number> {
    const parsed = parseSelfGateArgs(args);
    if (parsed.errorMessage) {
        process.stderr.write(`[gate:self] ${parsed.errorMessage}\n`);
        return EXIT_USAGE_ERROR;
    }
    if (!VALID_SUBCOMMANDS.has(parsed.subcommand)) {
        const label = parsed.subcommand || '(missing)';
        process.stderr.write(
            `[gate:self] invalid subcommand: ${label} (expected self|comments|slice)\n`,
        );
        return EXIT_USAGE_ERROR;
    }

    if (parsed.subcommand === 'self') return runSelfRatchetGate(parsed);
    if (parsed.subcommand === 'comments') return runCommentsRatchetGate(parsed);
    return runSliceSelfGate({
        root: parsed.root,
        severity: parsed.severity,
        explicitFiles: parsed.explicitFiles,
        isSmoke: parsed.smoke,
        noTurnoverCheck: parsed.noTurnoverCheck,
    });
}
