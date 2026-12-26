/**
 * Module: Verification Harness — Review Loop Stages
 * File Path: scripts/lib/review-loop-verifiers.ts
 * Architecture Role: Executes the seven closure stages verifying that human review verdicts
 *   persist into the verdict ledger, write the calibration corpus, and adjust arbiter scores.
 * Dependencies & Triggers: Receives compiled engine collaborators from `validate-review-loop.ts`
 *   via `ReviewLoopRuntime` so every assertion observes the exact same loaded module instances.
 * Responsibilities:
 *   1. Stages 1–3: record verdict -> corpus -> arbiter calibration, idempotency, replacement;
 *   2. Stages 4–5: fail closed on corrupt/missing ledgers/queues and separate usage exit 2;
 *   3. Stages 6–7: verify closed verdict union, occurrence identity, cross-rule refusal, dry run.
 * Exit Semantics & Design Rationale: Throws on first failed assertion so caller handles process
 *   exit without masking partial failures.
 */

import type * as assertModule from 'node:assert';
import type * as fsModule from 'node:fs';
import type * as IntakeModule from '../../dist/core/reporting/review-queue-intake';
import type * as CorpusModule from '../../dist/core/scoring/calibration-corpus';
import type * as ArbiterModule from '../../dist/core/scoring/finding-confidence-arbiter';
import type * as LedgerModule from '../../dist/core/scoring/review-verdict-ledger';
import type { Issue } from '../../dist/core/types';
import type {
    QueueLineOverrides,
    ReviewCommandOutcome,
    ReviewScratchSandbox,
} from './review-loop-fixtures';

const VERDICT_FALSE_POSITIVE = 'false-positive';
const RULE_HARDCODED_STRING = 'hardcoded-string';
const RULE_MAGIC_NUMBER = 'magic-number';

interface CorpusJsonDocument {
    readonly schema: string;
    readonly rules: Array<{
        readonly rule: string;
        readonly truePositives: number;
        readonly falsePositives: number;
    }>;
}

/** Collaborators injected by `scripts/validate-review-loop.ts`. */
export interface ReviewLoopRuntime {
    readonly assert: typeof assertModule;
    readonly fs: typeof fsModule;
    readonly reviewCommand: (args: readonly string[]) => ReviewCommandOutcome;
    readonly intake: typeof IntakeModule;
    readonly ledger: typeof LedgerModule;
    readonly corpusModule: typeof CorpusModule;
    readonly FindingConfidenceArbiter: typeof ArbiterModule.FindingConfidenceArbiter;
    readonly queueLine: (overrides?: QueueLineOverrides) => string;
    readonly finding: (overrides?: Partial<Issue>) => Issue;
    readonly scratch: () => ReviewScratchSandbox;
    readonly run: (
        dir: ReviewScratchSandbox,
        verdict: string,
        extra?: readonly string[],
    ) => ReviewCommandOutcome;
}

function verifyVerdictReachesArbiter(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { fs, corpusModule, FindingConfidenceArbiter, queueLine, finding, scratch, run } =
        runtime;
    console.log('\n1. Verifying a recorded verdict reaches the corpus and the arbiter...');
    const dir = scratch();
    try {
        fs.writeFileSync(dir.queue, `${queueLine()}\n`);
        const before = new FindingConfidenceArbiter().arbitrateFinding(finding());
        assert.strictEqual(before.confidenceSource, 'uncalibrated');

        const outcome = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(outcome.code, 0, outcome.text);
        assert.ok(fs.existsSync(dir.corpus));
        assert.ok(fs.existsSync(dir.ledger));

        const body = JSON.parse(fs.readFileSync(dir.corpus, 'utf8')) as CorpusJsonDocument;
        assert.strictEqual(body.schema, corpusModule.CALIBRATION_CORPUS_SCHEMA);
        assert.deepStrictEqual(body.rules, [
            { rule: RULE_HARDCODED_STRING, truePositives: 0, falsePositives: 1 },
        ]);

        const { stats } = corpusModule.parseCalibrationCorpus(body);
        const after = new FindingConfidenceArbiter({
            ruleCalibrationStats: stats,
        }).arbitrateFinding(finding());
        assert.strictEqual(after.confidenceSource, 'calibrated');
        assert.ok(
            after.confidence < before.confidence,
            `a single false positive must lower confidence: ${after.confidence} < ${before.confidence}`,
        );
        console.log(
            `  ✔ verdict recorded, corpus written, arbiter ${before.confidence} -> ${after.confidence}.`,
        );
    } finally {
        dir.cleanup();
    }
}

function verifyIdempotentRerun(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { fs, queueLine, scratch, run } = runtime;
    console.log('\n2. Verifying a repeated review does not inflate the evidence...');
    const dir = scratch();
    try {
        fs.writeFileSync(dir.queue, `${queueLine()}\n${queueLine({ line: 20 })}\n`);
        assert.strictEqual(run(dir, VERDICT_FALSE_POSITIVE).code, 0);
        const first = JSON.parse(fs.readFileSync(dir.corpus, 'utf8')) as CorpusJsonDocument;
        const second = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(second.code, 0);
        assert.ok(second.text.includes('Nothing to record'), second.text);
        const after = JSON.parse(fs.readFileSync(dir.corpus, 'utf8')) as CorpusJsonDocument;
        assert.deepStrictEqual(after, first, 'a second run must leave the corpus byte-identical');
        const ledgerBody = JSON.parse(fs.readFileSync(dir.ledger, 'utf8')) as {
            verdicts: unknown[];
        };
        assert.strictEqual(ledgerBody.verdicts.length, 2);
        console.log('  ✔ re-run recorded nothing and left the corpus byte-identical.');
    } finally {
        dir.cleanup();
    }
}

function verifyCorrectionReplaces(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { fs, queueLine, scratch, run } = runtime;
    console.log('\n3. Verifying a corrected verdict replaces rather than accumulates...');
    const dir = scratch();
    try {
        fs.writeFileSync(dir.queue, `${queueLine()}\n`);
        assert.strictEqual(run(dir, VERDICT_FALSE_POSITIVE).code, 0);
        const wrong = JSON.parse(fs.readFileSync(dir.corpus, 'utf8')) as CorpusJsonDocument;
        assert.deepStrictEqual(wrong.rules[0], {
            rule: RULE_HARDCODED_STRING,
            truePositives: 0,
            falsePositives: 1,
        });

        const corrected = run(dir, 'true-positive', ['--rule', RULE_HARDCODED_STRING]);
        assert.strictEqual(corrected.code, 0, corrected.text);
        const body = JSON.parse(fs.readFileSync(dir.corpus, 'utf8')) as CorpusJsonDocument;
        assert.deepStrictEqual(body.rules[0], {
            rule: RULE_HARDCODED_STRING,
            truePositives: 1,
            falsePositives: 0,
        });
        console.log('  ✔ correction flipped the count instead of adding to it.');
    } finally {
        dir.cleanup();
    }
}

function verifyMalformedInputRefused(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { fs, ledger, queueLine, scratch, run } = runtime;
    console.log('\n4. Verifying unusable input is refused rather than partially applied...');
    const dir = scratch();
    try {
        fs.writeFileSync(dir.queue, `${queueLine()}\n`);
        fs.writeFileSync(dir.ledger, '{ not json');
        const badLedger = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(badLedger.code, 1, badLedger.text);
        assert.ok(!fs.existsSync(dir.corpus), 'a refused run must not write a corpus');

        fs.unlinkSync(dir.ledger);
        fs.writeFileSync(
            dir.ledger,
            JSON.stringify({
                schema: ledger.REVIEW_VERDICT_LEDGER_SCHEMA,
                verdicts: [{ rule: 42 }],
            }),
        );
        const badEntry = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(badEntry.code, 1, badEntry.text);
        assert.ok(badEntry.text.includes('unusable'), badEntry.text);

        fs.unlinkSync(dir.ledger);
        fs.unlinkSync(dir.queue);
        const absent = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(absent.code, 1);
        assert.ok(absent.text.includes('not found'), absent.text);
        console.log('  ✔ unreadable ledger, bad entry and missing queue are all refused.');
    } finally {
        dir.cleanup();
    }
}

function verifyUsageAndEmpty(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { fs, reviewCommand, scratch, run } = runtime;
    console.log('\n5. Verifying usage errors are separate from an empty queue...');
    const dir = scratch();
    try {
        assert.strictEqual(reviewCommand([]).code, 2);
        assert.strictEqual(reviewCommand(['--queue', dir.queue]).code, 2);
        assert.strictEqual(
            reviewCommand(['--queue', dir.queue, '--corpus', dir.corpus, '--verdict', 'maybe'])
                .code,
            2,
        );
        fs.writeFileSync(dir.queue, '');
        const empty = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(empty.code, 0, empty.text);
        assert.ok(empty.text.includes('Nothing to record'), empty.text);
        console.log('  ✔ usage errors exit distinct from an empty queue, which writes nothing.');
    } finally {
        dir.cleanup();
    }
}

function verifyVocabulary(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { intake, ledger } = runtime;
    console.log('\n6. Verifying the vocabulary stays inside its declared union...');
    const kinds = new Set([ledger.VERDICT_TRUE_POSITIVE, ledger.VERDICT_FALSE_POSITIVE]);
    assert.strictEqual(kinds.size, 2);
    assert.notStrictEqual(ledger.VERDICT_TRUE_POSITIVE, ledger.VERDICT_FALSE_POSITIVE);
    assert.ok(intake.occurrenceKey({ rule: 'r', file: 'f', line: 1 }).includes('\u0000'));
    console.log('  ✔ two distinct verdicts, and one occurrence identity shape.');
}

function verifyBatchAndDryRun(runtime: ReviewLoopRuntime): void {
    const assert: typeof assertModule = runtime.assert;
    const { fs, queueLine, scratch, run } = runtime;
    console.log('\n7. Verifying a cross-rule batch is refused and a dry run writes nothing...');
    const dir = scratch();
    try {
        const three = [
            queueLine({ rule: 'large-file', file: 'a.ts', line: 1 }),
            queueLine({ rule: RULE_HARDCODED_STRING, file: 'b.ts', line: 5 }),
            queueLine({ rule: RULE_MAGIC_NUMBER, file: 'c.ts', line: 9 }),
        ].join('\n');
        fs.writeFileSync(dir.queue, `${three}\n`);

        const refused = run(dir, VERDICT_FALSE_POSITIVE);
        assert.strictEqual(refused.code, 2, refused.text);
        assert.ok(refused.text.includes('distinct rules'), refused.text);
        assert.ok(!fs.existsSync(dir.corpus), 'a refused batch must not write a corpus');
        assert.ok(!fs.existsSync(dir.ledger), 'a refused batch must not write a ledger');

        const preview = run(dir, VERDICT_FALSE_POSITIVE, ['--any-rule', '--dry-run']);
        assert.strictEqual(preview.code, 0, preview.text);
        assert.ok(preview.text.includes('Nothing was written'), preview.text);
        assert.ok(!fs.existsSync(dir.corpus), 'a dry run must not write a corpus');
        assert.ok(!fs.existsSync(dir.ledger), 'a dry run must not write a ledger');

        const narrowed = run(dir, VERDICT_FALSE_POSITIVE, [
            '--rule',
            RULE_MAGIC_NUMBER,
            '--dry-run',
        ]);
        assert.strictEqual(narrowed.code, 0, narrowed.text);
        assert.ok(narrowed.text.includes('1 verdict'), narrowed.text);
        assert.ok(
            narrowed.text.includes('queued record(s) would still need a decision'),
            narrowed.text,
        );

        const committed = run(dir, VERDICT_FALSE_POSITIVE, ['--rule', RULE_MAGIC_NUMBER]);
        assert.strictEqual(committed.code, 0, committed.text);
        const body = JSON.parse(fs.readFileSync(dir.corpus, 'utf8')) as CorpusJsonDocument;
        assert.deepStrictEqual(body.rules, [
            { rule: RULE_MAGIC_NUMBER, truePositives: 0, falsePositives: 1 },
        ]);
        console.log(
            '  ✔ cross-rule batch refused, flagged batch allowed, dry run silent, narrow run recorded.',
        );
    } finally {
        dir.cleanup();
    }
}

/**
 * Runs all seven review-loop closure stages in order.
 *
 * @param runtime - Collaborators assembled by `scripts/validate-review-loop.ts`.
 */
export function runReviewLoopVerifications(runtime: ReviewLoopRuntime): void {
    verifyVerdictReachesArbiter(runtime);
    verifyIdempotentRerun(runtime);
    verifyCorrectionReplaces(runtime);
    verifyMalformedInputRefused(runtime);
    verifyUsageAndEmpty(runtime);
    verifyVocabulary(runtime);
    verifyBatchAndDryRun(runtime);
}
