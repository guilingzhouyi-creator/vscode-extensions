/**
 * Module: Verification Harness — Review Loop Closure
 * File Path: scripts/validate-review-loop.ts
 * Architecture Role: Assembly point verifying the human review verdict -> calibration corpus ->
 *   arbiter confidence closure end to end against compiled production modules.
 * Dependencies & Triggers: Loads `dist/cli/review-cmd`, `dist/core/reporting/review-queue-intake`,
 *   `dist/core/scoring/{review-verdict-ledger,calibration-corpus,finding-confidence-arbiter}`,
 *   `./lib/review-loop-fixtures`, and `./lib/review-loop-verifiers`.
 * Responsibilities:
 *   1. Load all production collaborators once from `<ROOT>/dist/`;
 *   2. Pass shared runtime to `runReviewLoopVerifications`;
 *   3. Exit 0 on closure success or 1 on the first failed assertion.
 * Exit Semantics & Design Rationale: Compiled executable entrypoint for `scripts/dist/` runner
 *   parity; isolates all file mutations in OS temp sandboxes cleaned up per stage.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type * as ReviewCmdModule from '../dist/cli/review-cmd';
import type * as IntakeModule from '../dist/core/reporting/review-queue-intake';
import type * as CorpusModule from '../dist/core/scoring/calibration-corpus';
import type * as ArbiterModule from '../dist/core/scoring/finding-confidence-arbiter';
import type * as LedgerModule from '../dist/core/scoring/review-verdict-ledger';
import { ROOT, buildFinding, createScratch, queueLine, run } from './lib/review-loop-fixtures';
import { runReviewLoopVerifications } from './lib/review-loop-verifiers';

const loadDistModule = createRequire(__filename);

const { reviewCommand } = loadDistModule(
    path.join(ROOT, 'dist', 'cli', 'review-cmd'),
) as typeof ReviewCmdModule;
const intake = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'reporting', 'review-queue-intake'),
) as typeof IntakeModule;
const ledger = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'scoring', 'review-verdict-ledger'),
) as typeof LedgerModule;
const corpusModule = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'scoring', 'calibration-corpus'),
) as typeof CorpusModule;
const { FindingConfidenceArbiter } = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'scoring', 'finding-confidence-arbiter'),
) as typeof ArbiterModule;

try {
    runReviewLoopVerifications({
        assert,
        fs,
        reviewCommand,
        intake,
        ledger,
        corpusModule,
        FindingConfidenceArbiter,
        queueLine,
        finding: buildFinding,
        scratch: createScratch,
        run,
    });
    console.log('\n✔ review loop closed end to end.');
} catch (error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    console.error(`\n✖ review loop closure failed: ${message}`);
    process.exit(1);
}
