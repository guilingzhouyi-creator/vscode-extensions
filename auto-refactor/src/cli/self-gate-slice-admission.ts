/**
 * Module: CLI — Differential Bounds Admission Governor for Slice Self-Gate
 * File Path: src/cli/self-gate-slice-admission.ts
 * Architecture Role: Evaluates 5D ELOC differential bounds, semantic delta turnover, and
 *   Jeffreys empirical admission thresholds over changed files before AST slice routing.
 * Dependencies & Triggers: Consumes `diff-bounds-governor`, `semantic-delta-classifier`,
 *   `edit-diff`, `myers-algorithm`, and `self-gate-slice-git`; invoked by `self-gate-slice-helper`.
 * Responsibilities:
 *   1. Compute added/deleted diff lines and classify semantic vs cosmetic deltas per file.
 *   2. Evaluate per-file differential bounds and batch turnover against trajectory ledger runs.
 *   3. Append one admission-turnover NDJSON ledger record per evaluation.
 * Exit Semantics & Design Rationale: Strictly async I/O; fails closed when any file breaches
 *   differential bounds or batch semantic turnover falls below empirical admission threshold.
 */

import * as path from 'node:path';
import { fastDiff } from '../core/diff/edit-diff';
import { DIFF_OP_DELETE, DIFF_OP_INSERT } from '../core/diff/myers-algorithm';
import { classifySemanticDelta } from '../core/diff/semantic-delta-classifier';
import {
    appendAdmissionAuditRecord,
    calculateEmpiricalAdmissionThreshold,
    compute5dElocDelta,
    computeNetSemanticTurnover,
    DEFAULT_TRAJECTORY_WINDOW_SIZE,
    evaluateCommitBatchBounds,
    evaluateDifferentialBounds,
    type StagedFileDeltaItem,
    type TrajectoryRunPoint,
} from '../core/scoring/diff-bounds-governor';
import { LINE_SPLIT_RE } from './self-gate-args';
import { getHeadContent, readFileIfExists } from './self-gate-slice-git';

/** Outcome produced by `evaluateAdmissionTurnover`. */
export interface AdmissionVerdict {
    readonly passed: boolean;
    readonly verdictCode: string;
    readonly netSemanticTurnover: number;
    readonly admissionThreshold: number;
    readonly turnoverRatio: number;
    readonly reason?: string;
}

interface SemanticTotals {
    semanticAddedEloc: number;
    semanticDeletedEloc: number;
    relocatedEloc: number;
    cosmeticEloc: number;
    physicalAddedLines: number;
    physicalDeletedLines: number;
}

const DEFAULT_SLICE_COMPLEXITY_ESTIMATE = 10;

function parseTrajectoryLine(line: string): TrajectoryRunPoint | null {
    try {
        const ledgerEntry = JSON.parse(line) as {
            timestamp?: number;
            t?: number;
            netSemanticTurnover?: number;
            verdict?: string;
            gate?: { pass?: boolean };
        } | null;
        if (!ledgerEntry) return null;
        return {
            timestamp: ledgerEntry.timestamp || ledgerEntry.t || Date.now(),
            netSemanticTurnover: Number(ledgerEntry.netSemanticTurnover) || 0,
            gatePassed: ledgerEntry.verdict === 'ADMITTED' || Boolean(ledgerEntry.gate?.pass),
        };
    } catch {
        return null;
    }
}

async function loadRecentTrajectoryRuns(root: string): Promise<TrajectoryRunPoint[]> {
    const ledgerFile = path.join(root, '.auto-refactor-cache', 'admission-turnover-ledger.ndjson');
    const rawText = await readFileIfExists(ledgerFile);
    const trimmed = rawText ? rawText.trim() : '';
    if (!trimmed) return [];
    const records: TrajectoryRunPoint[] = [];
    for (const line of trimmed.split(LINE_SPLIT_RE).slice(-DEFAULT_TRAJECTORY_WINDOW_SIZE)) {
        const parsed = line ? parseTrajectoryLine(line) : null;
        if (parsed) records.push(parsed);
    }
    return records;
}

function extractFileDiffLines(
    oldContent: string,
    newContent: string,
): { addedLines: string[]; deletedLines: string[] } {
    const oldLines = oldContent.split(LINE_SPLIT_RE);
    const newLines = newContent.split(LINE_SPLIT_RE);
    const addedLines: string[] = [];
    const deletedLines: string[] = [];
    for (const operation of fastDiff(oldLines, newLines)) {
        if (operation.type === DIFF_OP_INSERT) addedLines.push(newLines[operation.bIdx] ?? '');
        else if (operation.type === DIFF_OP_DELETE)
            deletedLines.push(oldLines[operation.aIdx] ?? '');
    }
    return { addedLines, deletedLines };
}

async function evaluateSingleFileDelta(
    root: string,
    gitPrefix: string,
    relPath: string,
    acc: { stagedFiles: StagedFileDeltaItem[]; totals: SemanticTotals },
): Promise<AdmissionVerdict | null> {
    const currentContent = await readFileIfExists(path.join(root, relPath));
    if (currentContent === null) return null;
    const oldContent = await getHeadContent(root, gitPrefix, relPath);
    if (currentContent === oldContent) return null;

    const { addedLines, deletedLines } = extractFileDiffLines(oldContent, currentContent);
    const deltaInput = {
        filePath: relPath,
        oldContent,
        newContent: currentContent,
        addedLines,
        deletedLines,
    };
    const boundsVerdict = evaluateDifferentialBounds(deltaInput);
    if (!boundsVerdict.isAllowed) {
        return {
            passed: false,
            verdictCode: boundsVerdict.verdictCode,
            netSemanticTurnover: 0,
            admissionThreshold: 0,
            turnoverRatio: 0,
            reason: `[${relPath}] ${boundsVerdict.reason || 'differential bounds violated'}`,
        };
    }

    const file5dDelta = compute5dElocDelta(deltaInput);
    acc.stagedFiles.push({
        filePath: relPath,
        eloc5dAdd: file5dDelta.eloc5dAdd,
        eloc5dDel: file5dDelta.eloc5dDel,
        net5dTurnover: file5dDelta.net5dTurnover,
        rawAdd: addedLines.length,
        rawDel: deletedLines.length,
        boundsVerdict,
    });

    const delta = classifySemanticDelta(relPath, oldContent, currentContent);
    acc.totals.semanticAddedEloc += delta.counters.added;
    acc.totals.semanticDeletedEloc += delta.counters.deleted;
    acc.totals.relocatedEloc += delta.counters.relocated;
    acc.totals.cosmeticEloc += delta.counters.cosmetic;
    acc.totals.physicalAddedLines += addedLines.length;
    acc.totals.physicalDeletedLines += deletedLines.length;
    return null;
}

async function finalizeBatchAdmission(
    root: string,
    stagedFiles: StagedFileDeltaItem[],
    totals: SemanticTotals,
): Promise<AdmissionVerdict> {
    const turnover = computeNetSemanticTurnover(totals);
    const recentRuns = await loadRecentTrajectoryRuns(root);
    const currentEloc = Math.max(1, totals.semanticAddedEloc + totals.semanticDeletedEloc);
    const thresholdInput = {
        recentRuns,
        currentComplexity: DEFAULT_SLICE_COMPLEXITY_ESTIMATE,
        currentEloc,
    };
    const batchVerdict = evaluateCommitBatchBounds({ stagedFiles, ...thresholdInput });
    const admission = calculateEmpiricalAdmissionThreshold(thresholdInput);

    await appendAdmissionAuditRecord(
        {
            timestamp: Date.now(),
            commitStagingDigest: `scan-${process.pid}`,
            lAdd: batchVerdict.total5dAdd,
            lDel: batchVerdict.total5dDel,
            netSemanticTurnover: batchVerdict.total5dTurnover,
            admissionThreshold: batchVerdict.admissionThreshold,
            turnoverRatio: turnover.turnoverRatio,
            verdict: batchVerdict.verdictCode,
            factors: {
                rollingMean: admission.rollingMean,
                rollingStdDev: admission.rollingStdDev,
                noisePenalty: admission.noiseFactor,
                confidence: admission.posteriorConfidence,
            },
        },
        root,
    );

    return {
        passed: batchVerdict.passed,
        verdictCode: batchVerdict.verdictCode,
        netSemanticTurnover: batchVerdict.total5dTurnover,
        admissionThreshold: batchVerdict.admissionThreshold,
        turnoverRatio: turnover.turnoverRatio,
        reason: batchVerdict.passed ? undefined : batchVerdict.reason,
    };
}

/**
 * Evaluates differential bounds and empirical semantic turnover across `targetFiles`.
 *
 * Concurrency: Reentrant async evaluator; appends one NDJSON ledger entry per invocation.
 *
 * @param root - Repository or package root directory.
 * @param gitPrefix - Git subdirectory prefix from `getGitPrefix`.
 * @param targetFiles - Candidate modified/untracked source paths relative to `root`.
 * @returns Admission verdict indicating pass/reject and computed turnover metrics.
 */
export async function evaluateAdmissionTurnover(
    root: string,
    gitPrefix: string,
    targetFiles: readonly string[],
): Promise<AdmissionVerdict> {
    const stagedFiles: StagedFileDeltaItem[] = [];
    const totals: SemanticTotals = {
        semanticAddedEloc: 0,
        semanticDeletedEloc: 0,
        relocatedEloc: 0,
        cosmeticEloc: 0,
        physicalAddedLines: 0,
        physicalDeletedLines: 0,
    };

    for (const relPath of targetFiles) {
        const failure = await evaluateSingleFileDelta(root, gitPrefix, relPath, {
            stagedFiles,
            totals,
        });
        if (failure) return failure;
    }

    return finalizeBatchAdmission(root, stagedFiles, totals);
}
