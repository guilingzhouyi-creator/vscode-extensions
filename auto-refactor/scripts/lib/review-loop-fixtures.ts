/**
 * Module: Verification Harness — Review Loop Fixtures
 * File Path: scripts/lib/review-loop-fixtures.ts
 * Architecture Role: Builds the queue lines, findings, and scratch directory shared across
 *   review-loop closure assertions. Kept apart from assertions so inputs and command execution
 *   stay separate from verification logic.
 * Dependencies & Triggers: Node.js built-ins and compiled `dist/cli/review-cmd` loaded dynamically;
 *   consumed by `scripts/validate-review-loop.ts`.
 * Responsibilities:
 *   1. Resolve package `ROOT` cleanly from both `scripts/lib` and compiled `scripts/dist/lib`;
 *   2. Build NDJSON queue lines and minimal Issue records for the arbiter;
 *   3. Provision and clean temporary scratch directories and invoke `reviewCommand`.
 * Exit Semantics & Design Rationale: Pure builders and one command invocation helper; never calls
 *   `process.exit` and never mutates repository files outside `os.tmpdir()`.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import type * as ReviewCmdModule from '../../dist/cli/review-cmd';
import type { Issue } from '../../dist/core/types';

function resolvePackageRoot(startDir: string): string {
    let currentDir = startDir;
    for (let depth = 0; depth < 6; depth += 1) {
        if (fs.existsSync(path.join(currentDir, 'package.json'))) return currentDir;
        const parentDir = path.dirname(currentDir);
        if (parentDir === currentDir) break;
        currentDir = parentDir;
    }
    throw new Error(`Could not locate auto-refactor package root from ${startDir}`);
}

/** Package root (`auto-refactor/`) resolved cleanly in source and compiled layouts. */
export const ROOT = resolvePackageRoot(__dirname);

const loadDistModule = createRequire(__filename);

/** Optional field overrides for `queueLine`. */
export interface QueueLineOverrides {
    readonly category?: string;
    readonly rule?: string;
    readonly analyzer?: string;
    readonly file?: string;
    readonly line?: number;
    readonly severity?: string;
    readonly tier?: string;
    readonly conf?: number;
    readonly calibrationSampleSize?: number;
    readonly requiresRuntime?: boolean;
    readonly rationale?: string;
}

/** Scratch workspace paths created for a single review-loop stage. */
export interface ReviewScratchSandbox {
    readonly root: string;
    readonly queue: string;
    readonly corpus: string;
    readonly ledger: string;
    readonly cleanup: () => void;
}

/** Result returned by `reviewCommand`. */
export interface ReviewCommandOutcome {
    readonly code: number;
    readonly text: string;
}

/**
 * Builds one NDJSON review-queue record string.
 *
 * @param overrides - Fields overriding the default fixture values.
 * @returns Single-line JSON string.
 */
export function queueLine(overrides: QueueLineOverrides = {}): string {
    return JSON.stringify({
        category: 'needs-human',
        rule: 'hardcoded-string',
        analyzer: 'constants',
        file: 'src/a.ts',
        line: 10,
        severity: 'warning',
        tier: 'advisory',
        conf: 0.9,
        calibrationSampleSize: 0,
        requiresRuntime: true,
        rationale: 'no automated tier could settle it',
        ...overrides,
    });
}

/**
 * Builds a minimal finding record suitable for `FindingConfidenceArbiter`.
 *
 * @param overrides - Fields overriding the default issue values.
 * @returns Structured finding object.
 */
export function buildFinding(overrides: Partial<Issue> = {}): Issue {
    return {
        id: 'constants:hardcoded-string:src/a.ts:10',
        analyzer: 'constants',
        rule: 'hardcoded-string',
        severity: 'warning',
        message: 'Hardcoded string',
        location: {
            file: 'src/a.ts',
            start: { line: 10, column: 1 },
            end: { line: 10, column: 9 },
        },
        detail: {},
        evidence: { confidence: 0.9 },
        ...overrides,
    };
}

/**
 * Creates a temporary scratch directory and returns shared queue/corpus/ledger paths.
 *
 * @returns Scratch paths plus a recursive cleanup callback.
 */
export function createScratch(): ReviewScratchSandbox {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'auto-refactor-review-'));
    return {
        root,
        queue: path.join(root, 'queue.ndjson'),
        corpus: path.join(root, 'corpus.json'),
        ledger: path.join(root, 'review-verdicts.json'),
        cleanup: () => fs.rmSync(root, { recursive: true, force: true }),
    };
}

/**
 * Invokes `dist/cli/review-cmd`'s `reviewCommand` against a scratch directory.
 *
 * @param dir - Scratch sandbox paths.
 * @param verdict - Verdict flag value (`true-positive` or `false-positive`).
 * @param extra - Additional CLI tokens appended after `--verdict`.
 * @returns Command exit code and formatted output text.
 */
export function run(
    dir: ReviewScratchSandbox,
    verdict: string,
    extra: readonly string[] = [],
): ReviewCommandOutcome {
    const { reviewCommand } = loadDistModule(
        path.join(ROOT, 'dist', 'cli', 'review-cmd'),
    ) as typeof ReviewCmdModule;
    return reviewCommand([
        '--queue',
        dir.queue,
        '--corpus',
        dir.corpus,
        '--ledger',
        dir.ledger,
        '--verdict',
        verdict,
        ...extra,
    ]);
}
