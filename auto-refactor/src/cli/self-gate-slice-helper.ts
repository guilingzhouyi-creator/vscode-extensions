/**
 * Module: CLI — Incremental MoE AST Slice Self-Audit Helper
 * File Path: src/cli/self-gate-slice-helper.ts
 * Architecture Role: Orchestrates `auto-refactor self-gate slice` by resolving target files,
 *   enforcing admission turnover, extracting changed AST slices, routing MoE analyzers, and
 *   running a targeted baseline-ratcheted scan.
 * Dependencies & Triggers: Triggered by `self-gate-cmd` on `slice`; consumes `scan`,
 *   `ASTSliceExtractor`, `SparseMoEGateRouter`, `self-gate-slice-git`, and
 *   `self-gate-slice-admission`.
 * Responsibilities:
 *   1. Resolve target files via explicit args, `--smoke`, or async git discovery.
 *   2. Gate execution through `evaluateAdmissionTurnover` when turnover checks are enabled.
 *   3. Extract AST slices, route active analyzers, and run targeted `scan()`.
 * Exit Semantics & Design Rationale: Strictly async I/O; returns 0 on pass or clean-tree/
 *   zero-slice/zero-analyzer bypass, 1 on new blocking findings or turnover rejection, and 2 on
 *   invalid arguments or runtime errors.
 */

import * as path from 'node:path';
import { scan } from '../api';
import { ASTSliceExtractor } from '../core/router/slice-extractor';
import type { ASTSliceNode } from '../core/router/sliceTypes';
import { SparseMoEGateRouter } from '../core/router/sparseMoEGate';
import type { Issue, ScanReport, Severity } from '../core/types';
import {
    BASELINE_GROUPED,
    computeRatchetExitCode,
    DEFAULT_SEVERITY_WEIGHT,
    DIR_BASELINES,
    EXIT_BLOCK,
    EXIT_PASS,
    EXIT_USAGE_ERROR,
    LOG_LEVEL_WARN,
    checkPathExists,
    SEVERITY_WEIGHT_MAP,
} from './self-gate-args';
import { evaluateAdmissionTurnover } from './self-gate-slice-admission';
import {
    getChangedLineNumbers,
    getGitChangedFiles,
    getGitPrefix,
    getHeadContent,
    readFileIfExists,
} from './self-gate-slice-git';

/** Parsed options for executing the `slice` subcommand. */
export interface SliceGateOptions {
    readonly root: string;
    readonly severity: string;
    readonly explicitFiles: string[] | null;
    readonly isSmoke: boolean;
    readonly noTurnoverCheck: boolean;
}

const MAX_PREVIEW_ISSUES = 5;
const PERCENT_MULTIPLIER = 100;
const DEFAULT_PREVIEW_PRECISION = 1;
const TURNOVER_RATIO_PRECISION = 3;
const SMOKE_TARGET_SLICE = 'src/core/router/sparseMoEGate.ts';

function logSliceGate(message: string): void {
    process.stdout.write(`[gate:self:slice] ${message}\n`);
}

function logSliceGateError(message: string): void {
    process.stderr.write(`[gate:self:slice] ${message}\n`);
}

async function extractAllSlices(
    root: string,
    gitPrefix: string,
    targetFiles: readonly string[],
    extractor: ASTSliceExtractor,
): Promise<ASTSliceNode[]> {
    const allSlices: ASTSliceNode[] = [];
    for (const relPath of targetFiles) {
        const currentContent = await readFileIfExists(path.join(root, relPath));
        if (currentContent === null) continue;
        const [oldContent, changedLines] = await Promise.all([
            getHeadContent(root, gitPrefix, relPath),
            getChangedLineNumbers(root, gitPrefix, relPath, currentContent),
        ]);
        allSlices.push(
            ...extractor.extractSlices(relPath, oldContent, currentContent, changedLines),
        );
    }
    return allSlices;
}

async function resolveTargetFiles(options: SliceGateOptions, gitPrefix: string): Promise<string[]> {
    if (options.explicitFiles && options.explicitFiles.length > 0) return options.explicitFiles;
    if (options.isSmoke) {
        logSliceGate('--smoke mode: targeting default slice');
        return [SMOKE_TARGET_SLICE];
    }
    return getGitChangedFiles(options.root, gitPrefix);
}

function isIssueWithinSlices(issue: Issue, allSlices: readonly ASTSliceNode[]): boolean {
    if (allSlices.length === 0) return true;
    const issueFile = String(issue.location?.file || '').replace(/\\/g, '/');
    const issueLine = issue.location?.start?.line || 1;
    if (issueLine <= 1) return true;
    const matching = allSlices.filter(
        (s) => String(s.filePath || '').replace(/\\/g, '/') === issueFile,
    );
    if (matching.length === 0) return true;
    return matching.some((s) => issueLine >= s.startLine && issueLine <= s.endLine);
}

function reportBlockingSummary(
    fileCount: number,
    severity: string,
    allSlices: readonly ASTSliceNode[],
    report: ScanReport,
): number {
    const exitCode = computeRatchetExitCode(report, severity);
    const targetWeight = SEVERITY_WEIGHT_MAP[severity] ?? DEFAULT_SEVERITY_WEIGHT;
    const blocking = (report.issues || []).filter(
        (issue) =>
            issue.isNew &&
            !issue.suppression &&
            !issue.clusteredInto &&
            isIssueWithinSlices(issue, allSlices) &&
            (SEVERITY_WEIGHT_MAP[issue.severity] ?? 1) >= targetWeight,
    );
    for (const issue of blocking.slice(0, MAX_PREVIEW_ISSUES)) {
        logSliceGate(
            `  NEW ${issue.severity}: ${issue.analyzer}/${issue.rule} ` +
                `${issue.location.file}:${issue.location.start.line} — ${issue.message}`,
        );
    }
    const verdict = exitCode === EXIT_PASS ? '✔ PASS' : '✖ BLOCK';
    logSliceGate(
        `targeted-scan (files=${fileCount} newBlocking(${severity})=${blocking.length}) → ${verdict}`,
    );
    return exitCode;
}

async function executeTargetedScan(
    options: SliceGateOptions,
    targetFiles: string[],
    activeAnalyzers: string[],
    allSlices: readonly ASTSliceNode[],
): Promise<number> {
    const configPath = path.join(options.root, 'auto-refactor.config.json');
    const baselinePath = path.join(options.root, DIR_BASELINES, 'self-scan.baseline.json');
    const hasConfig = await checkPathExists(configPath);

    try {
        const report = await scan({
            root: options.root,
            configFile: hasConfig ? configPath : undefined,
            include: targetFiles,
            analyzers: activeAnalyzers,
            baselineGranularity: BASELINE_GROUPED,
            baseline: baselinePath,
            failOnSeverity: options.severity as Severity,
            cache: false,
            daemon: 'off',
            logLevel: LOG_LEVEL_WARN,
        });
        return reportBlockingSummary(targetFiles.length, options.severity, allSlices, report);
    } catch (error: unknown) {
        const message = error instanceof Error ? error.message : String(error);
        logSliceGateError(`runtime error: ${message}`);
        return EXIT_USAGE_ERROR;
    }
}

/**
 * Executes the incremental MoE AST slice self-audit gate in-process.
 *
 * Concurrency: Reentrant and strictly async; performs read-only git inspection and writes at most
 * one admission-turnover NDJSON ledger record per invocation.
 *
 * @param options - Parsed slice gate options.
 * @returns Exit code 0 (pass/bypass), 1 (block/rejection), or 2 (usage/error).
 */
export async function runSliceSelfGate(options: SliceGateOptions): Promise<number> {
    if (!Object.prototype.hasOwnProperty.call(SEVERITY_WEIGHT_MAP, options.severity)) {
        logSliceGateError(`invalid --severity: ${options.severity}`);
        return EXIT_USAGE_ERROR;
    }

    const gitPrefix = await getGitPrefix(options.root);
    const targetFiles = await resolveTargetFiles(options, gitPrefix);
    if (targetFiles.length === 0) {
        logSliceGate('clean working tree: 0 changed files, 100% bypass → PASS');
        return EXIT_PASS;
    }

    if (!options.isSmoke && !options.noTurnoverCheck) {
        const verdict = await evaluateAdmissionTurnover(options.root, gitPrefix, targetFiles);
        if (!verdict.passed) {
            logSliceGateError(
                `✖ ${verdict.verdictCode}: ${verdict.reason || 'failed minimum admission criteria'}`,
            );
            return EXIT_BLOCK;
        }
        logSliceGate(
            `admission-turnover: net=${verdict.netSemanticTurnover.toFixed(1)} ` +
                `threshold=${verdict.admissionThreshold.toFixed(1)} ` +
                `ratio=${verdict.turnoverRatio.toFixed(TURNOVER_RATIO_PRECISION)} → ADMITTED`,
        );
    }

    const allSlices = await extractAllSlices(
        options.root,
        gitPrefix,
        targetFiles,
        new ASTSliceExtractor(),
    );
    if (allSlices.length === 0) {
        logSliceGate('no AST slices extracted from changes; 100% bypass → PASS');
        return EXIT_PASS;
    }

    const routingPlan = new SparseMoEGateRouter().routeCombinedSlices(allSlices);
    const active = routingPlan.activeAnalyzers;
    const ratioPct = (routingPlan.activationRatio * PERCENT_MULTIPLIER).toFixed(
        DEFAULT_PREVIEW_PRECISION,
    );
    logSliceGate(
        `slices=${allSlices.length} active=[${active.join(',')}] activation=${ratioPct}% bypass=${routingPlan.skippedAnalyzers.length} analyzers`,
    );
    if (active.length === 0) {
        logSliceGate('0 active analyzers required: 100% bypass → PASS');
        return EXIT_PASS;
    }

    return executeTargetedScan(options, targetFiles, active, allSlices);
}
