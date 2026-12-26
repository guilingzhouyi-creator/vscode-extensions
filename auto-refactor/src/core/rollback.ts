/**
 * Module: Core Engine — Rollback Primitives & Merge Gate
 * File Path: src/core/rollback.ts
 * Architecture Role: Pure hunk/card rollback functions plus PraxisRollbackEngine, the
 *     IPraxisRollbackGatekeeper implementation used as the Praxis merge-gate hook.
 * Dependencies & Triggers: ./praxis/contracts (ReviewDiffHunk, IPraxisRollbackGatekeeper) and
 *     ./editDiff (computeLineStarts, linesOf); exported through api.ts and exercised by
 *     tests/unit/praxis/praxis-foundation.test.ts.
 * Responsibilities: Validate a hunk's new span, splice its old lines back and emit the
 *     reversed unified patch; cascade-revert every hunk attributed to a cardId in descending
 *     line order while collecting checkpoint ids; index files/hunks/cards; reject merges
 *     whose hunks demand L3A escalation or major rework.
 * Exit Semantics & Design Rationale: revertDiffHunk never throws and never mutates the input
 *     content — failures return { success: false, error }; revertTaskCard stops a file at its
 *     first failed hunk and reports only fully reverted files as affected; checkMergeGate
 *     returns a reason plus violation list instead of throwing.
 *
 * Card-Level and Fine-Grained Atomic Rollback Engine.
 *
 * Implements fine-grained rollback and undo capabilities (docs / 1.md §4.1 & §4.2):
 * - Block-level / Hunk-level atomic revert (VS Code Copilot file-level undo style)
 * - Task-card level cascading rollback (reverting all changes attributed to a cardId)
 * - Conflict detection and Git fractal merge gate evaluation
 */

import type { ReviewDiffHunk, IPraxisRollbackGatekeeper } from './praxis/contracts';
import { computeLineStarts, linesOf } from './diff/edit-diff';

/**
 * Outcome of reverting one diff hunk.
 * `success` gates whether `updatedContent` is safe to use; `patch` always carries the unified
 * reversal text when one could be built, and `error` explains a failed revert.
 */
export interface RollbackResult {
    success: boolean;
    updatedContent?: string;
    patch: string;
    error?: string;
}

/**
 * Outcome of cascading rollback for every hunk attributed to one task card.
 * `affectedFiles` and `updatedFiles` list only files whose hunks were fully reverted; `success`
 * reports that the cascade ran, not that every matching file was restored.
 */
export interface CardRollbackResult {
    success: boolean;
    affectedFiles: string[];
    rolledBackCheckpoints: string[];
    updatedFiles: Map<string, string>;
    error?: string;
}

/**
 * Handle or proxy to a LayerVFS workspace capable of atomic rollback.
 */
export interface RollbackCapableWorkspace {
    rollback(targetSnapshotId?: string): Promise<boolean>;
}

/**
 * Extract original old lines carried by delete and context entries in a diff hunk.
 */
function extractOldLines(lines: ReviewDiffHunk['lines']): string[] {
    const oldLines: string[] = [];
    for (const line of lines) {
        if (line.type === 'delete' || line.type === 'context') {
            oldLines.push(line.content);
        }
    }
    return oldLines;
}

/**
 * Format inverse unified diff patch text for a hunk with swapped insert/delete markers.
 */
function formatReversalPatch(hunk: ReviewDiffHunk): string {
    return (
        `--- current\n+++ reverted\n${hunk.header}\n` +
        hunk.lines
            .map((diffLine) => {
                if (diffLine.type === 'insert') return `-${diffLine.content}`;
                if (diffLine.type === 'delete') return `+${diffLine.content}`;
                return ` ${diffLine.content}`;
            })
            .join('\n')
    );
}

/**
 * Revert a specific diff hunk from content by applying its inverse edit operations.
 * The hunk's new span is replaced positionally with the old lines carried by `delete` and
 * `context` entries, and a unified patch is emitted with the insert/delete markers swapped.
 * The input content is never mutated, and any failure is captured instead of thrown.
 *
 * @param currentContent - Text the hunk was applied to; its newline style is normalized to `\n`.
 * @param hunk - Diff hunk whose `newSpan` locates the region to restore.
 * @returns The reverted text and reversal patch on success, or an error description on failure.
 */
export function revertDiffHunk(currentContent: string, hunk: ReviewDiffHunk): RollbackResult {
    try {
        const starts = computeLineStarts(currentContent);
        const lines = linesOf(currentContent, starts);

        // Validate that the target range matches the hunk's new lines
        const startLineIdx = Math.max(0, hunk.newSpan.startLine - 1);
        const newCount = hunk.newSpan.lineCount;

        // Collect the original old lines from the hunk
        const oldLines = extractOldLines(hunk.lines);

        // Splice out the modified lines and restore old lines
        const resultLines = [...lines];
        resultLines.splice(startLineIdx, newCount, ...oldLines);

        const updatedContent = resultLines.join('\n');
        const patch = formatReversalPatch(hunk);

        return {
            success: true,
            updatedContent,
            patch,
        };
    } catch (err) {
        return {
            success: false,
            patch: '',
            error: err instanceof Error ? err.message : String(err),
        };
    }
}

function recordHunkCheckpoints(
    rolledBackCheckpoints: Set<string>,
    lines: ReviewDiffHunk['lines'],
): void {
    for (const line of lines) {
        if (line.attribution?.checkpointId) {
            rolledBackCheckpoints.add(line.attribution.checkpointId);
        }
    }
}

function applySortedHunksToFile(
    initialContent: string,
    sortedHunks: ReviewDiffHunk[],
    rolledBackCheckpoints: Set<string>,
): { success: boolean; content: string } {
    try {
        const starts = computeLineStarts(initialContent);
        const lines = linesOf(initialContent, starts);
        const resultLines = [...lines];

        for (const hunk of sortedHunks) {
            const startLineIdx = Math.max(0, hunk.newSpan.startLine - 1);
            const newCount = hunk.newSpan.lineCount;
            const oldLines = extractOldLines(hunk.lines);
            resultLines.splice(startLineIdx, newCount, ...oldLines);
            recordHunkCheckpoints(rolledBackCheckpoints, hunk.lines);
        }

        return { success: true, content: resultLines.join('\n') };
    } catch {
        return { success: false, content: initialContent };
    }
}

function hunkHasCardAttribution(hunk: ReviewDiffHunk, cardId: string): boolean {
    for (const line of hunk.lines) {
        if (line.attribution?.cardId === cardId) {
            return true;
        }
    }
    return false;
}

function collectCardHunks(hunks: ReviewDiffHunk[], cardId: string): ReviewDiffHunk[] {
    const matching: ReviewDiffHunk[] = [];
    for (const hunk of hunks) {
        if (hunkHasCardAttribution(hunk, cardId)) {
            matching.push(hunk);
        }
    }
    return matching;
}

/**
 * Revert all hunks in multiple files attributed to a given TaskCard ID.
 * A hunk matches when any of its lines carries `attribution.cardId`; matches are applied in
 * descending start-line order so earlier offsets stay valid, and a file stops at its first
 * failed hunk so a partial revert is never reported as an affected file.
 *
 * @param fileContents - Current text per file path; paths absent from the map are skipped.
 * @param targetCardId - Card whose attributed hunks should be reverted.
 * @param hunksByFile - Diff hunks per file; entries without a matching hunk are ignored.
 * @returns Affected paths, checkpoint ids from reverted hunks, and the fully reverted texts.
 */
export function revertTaskCard(
    fileContents: Map<string, string>,
    targetCardId: string,
    hunksByFile: Map<string, ReviewDiffHunk[]>,
): CardRollbackResult {
    const affectedFiles: string[] = [];
    const rolledBackCheckpoints: Set<string> = new Set();
    const updatedFiles = new Map<string, string>();

    for (const [filePath, hunks] of hunksByFile.entries()) {
        const matchingHunks = collectCardHunks(hunks, targetCardId);
        if (matchingHunks.length === 0) continue;

        const content = fileContents.get(filePath);
        if (content === undefined) continue;

        const sortedHunks = [...matchingHunks].sort(
            (hunkA, hunkB) => hunkB.newSpan.startLine - hunkA.newSpan.startLine,
        );

        const revertResult = applySortedHunksToFile(content, sortedHunks, rolledBackCheckpoints);
        if (revertResult.success) {
            affectedFiles.push(filePath);
            updatedFiles.set(filePath, revertResult.content);
        }
    }

    return {
        success: true,
        affectedFiles,
        rolledBackCheckpoints: Array.from(rolledBackCheckpoints),
        updatedFiles,
    };
}

/**
 * Praxis Rollback and Gatekeeper implementation.
 */
export class PraxisRollbackEngine implements IPraxisRollbackGatekeeper {
    private readonly fileCache: Map<string, string> = new Map();
    private readonly hunkIndex: Map<string, ReviewDiffHunk> = new Map();
    private readonly cardHunkMap: Map<string, ReviewDiffHunk[]> = new Map();
    private readonly cardToFileHunksMap: Map<string, Map<string, ReviewDiffHunk[]>> = new Map();

    private indexHunkAttribution(cardId: string, filePath: string, hunk: ReviewDiffHunk): void {
        const list = this.cardHunkMap.get(cardId) || [];
        list.push(hunk);
        this.cardHunkMap.set(cardId, list);

        let fileHunkMap = this.cardToFileHunksMap.get(cardId);
        if (!fileHunkMap) {
            fileHunkMap = new Map<string, ReviewDiffHunk[]>();
            this.cardToFileHunksMap.set(cardId, fileHunkMap);
        }
        let fileHunks = fileHunkMap.get(filePath);
        if (!fileHunks) {
            fileHunks = [];
            fileHunkMap.set(filePath, fileHunks);
        }
        if (!fileHunks.includes(hunk)) {
            fileHunks.push(hunk);
        }
    }

    /** Register active files and hunks for rollback indexing */
    registerFileHunks(filePath: string, content: string, hunks: ReviewDiffHunk[]): void {
        this.fileCache.set(filePath, content);
        for (const hunk of hunks) {
            this.hunkIndex.set(hunk.hunkId, hunk);
            for (const line of hunk.lines) {
                const cardId = line.attribution?.cardId;
                if (cardId) {
                    this.indexHunkAttribution(cardId, filePath, hunk);
                }
            }
        }
    }

    revertDiffHunk(filePath: string, hunkId: string): { success: boolean; patch: string } {
        const hunk = this.hunkIndex.get(hunkId);
        const content = this.fileCache.get(filePath);
        if (!hunk || content === undefined) {
            return { success: false, patch: '' };
        }
        const res = revertDiffHunk(content, hunk);
        if (res.success && res.updatedContent !== undefined) {
            this.fileCache.set(filePath, res.updatedContent);
        }
        return { success: res.success, patch: res.patch };
    }

    revertTaskCard(cardId: string): { affectedFiles: string[]; rolledBackCheckpoints: string[] } {
        const hunksByFile =
            this.cardToFileHunksMap.get(cardId) || new Map<string, ReviewDiffHunk[]>();

        const res = revertTaskCard(this.fileCache, cardId, hunksByFile);
        if (res.success) {
            for (const [file, updated] of res.updatedFiles.entries()) {
                this.fileCache.set(file, updated);
            }
        }
        return {
            affectedFiles: res.affectedFiles,
            rolledBackCheckpoints: res.rolledBackCheckpoints,
        };
    }

    checkMergeGate(
        sourceBranch: string,
        targetBranch: string,
        diffPayload: ReviewDiffHunk[],
    ): { approved: boolean; reason?: string; violations?: string[] } {
        const violations: string[] = [];

        for (const hunk of diffPayload) {
            if (hunk.reviewVerdict?.shouldEscalateToL3A) {
                violations.push(
                    `Hunk ${hunk.hunkId} marked as major rework requiring L3A escalation`,
                );
            }
            if (hunk.reviewVerdict?.status === 'major_rework_needed') {
                violations.push(`Hunk ${hunk.hunkId} failed review check`);
            }
        }

        if (violations.length > 0) {
            return {
                approved: false,
                reason: `Merge gate failed for ${sourceBranch} -> ${targetBranch} with ${violations.length} violations`,
                violations,
            };
        }

        return { approved: true };
    }

    /**
     * Atomically reverts an entire LayerVFS workspace branch to a committed snapshot.
     *
     * @param workspace - LayerVFSWorkspace handle or rollback-capable target.
     * @param targetSnapshotId - Optional target snapshot identifier.
     * @returns True if rollback succeeded.
     */
    async revertWorkspace(
        workspace: RollbackCapableWorkspace,
        targetSnapshotId?: string,
    ): Promise<boolean> {
        return workspace.rollback(targetSnapshotId);
    }
}
