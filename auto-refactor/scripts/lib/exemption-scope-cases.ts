/**
 * Module: Verification Harness — Exemption Scope, Quota & Ledger Failure Clauses
 * File Path: scripts/lib/exemption-scope-cases.ts
 * Architecture Role: Registers the 7 refusal, scope-contract, streak-clearing, and corrupt-ledger
 *   clauses for `scripts/validate-diff-exemption.ts`.
 * Dependencies & Triggers: Consumes `./exemption-clause-runtime`; called by
 *   `scripts/lib/exemption-clause-cases.ts`.
 * Responsibilities:
 *   1. Assert streak threshold, short-new-file scope, and batch quota refusals;
 *   2. Assert below-relaxed-line refusal and streak clearing on recovery;
 *   3. Assert corrupt ledger JSON fails closed to zero streak and cleans temp dirs.
 * Exit Semantics & Design Rationale: Pure clause registration; keeps function count per module
 *   well under the strict 20-function threshold.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { ledgerLib, policy, type ExemptionClauseHarness } from './exemption-clause-runtime';

const TARGET_DEFICIT = 'SUBSTANTIVE_TARGET_DEFICIT';
const TEST_FILE = 'src/example-short-module.ts';

function registerScopeClauses(harness: ExemptionClauseHarness): void {
    const { check, freshLedger, buildEligibleRequest } = harness;
    check('a block below the rigid streak threshold is refused', () => {
        const ledger = freshLedger();
        const outcome = ledger.requestExemption(
            buildEligibleRequest({ streak: policy.EXEMPTION_POLICY.minStreak - 1 }),
        );
        assert.strictEqual(outcome.outcome, ledgerLib.GRANT_INELIGIBLE);
        assert.ok(outcome.reasons.some((reason) => reason.includes('streak')));
    });

    check('the exemption scope is a fixed short-new-file contract', () => {
        assert.strictEqual(policy.EXEMPTION_POLICY.maxNewFilePhysAdd, 60);
        assert.strictEqual(policy.EXEMPTION_POLICY.maxPerBatch, 1);
        assert.strictEqual(policy.EXEMPTION_POLICY.maxDrop, 0.15);
    });

    check('an existing file and a long file are both refused', () => {
        const ledger = freshLedger();
        const notNew = ledger.requestExemption(buildEligibleRequest({ isNew: false }));
        assert.strictEqual(notNew.outcome, ledgerLib.GRANT_INELIGIBLE);
        assert.ok(notNew.reasons.some((reason) => reason.includes('newly added')));

        const tooLong = ledger.requestExemption(
            buildEligibleRequest({ physAdd: policy.EXEMPTION_POLICY.maxNewFilePhysAdd }),
        );
        assert.strictEqual(tooLong.outcome, ledgerLib.GRANT_INELIGIBLE);
        assert.ok(tooLong.reasons.some((reason) => reason.includes('physical lines')));
    });

    check('a second identifier beyond the batch quota is refused', () => {
        const ledger = freshLedger();
        const first = ledger.requestExemption(buildEligibleRequest({ batchGrantedCount: 0 }));
        assert.strictEqual(first.outcome, ledgerLib.GRANT_GRANTED);
        const second = ledger.requestExemption(
            buildEligibleRequest({
                file: 'src/second-short-module.ts',
                batchGrantedCount: policy.EXEMPTION_POLICY.maxPerBatch,
            }),
        );
        assert.strictEqual(second.outcome, ledgerLib.GRANT_QUOTA_EXHAUSTED);
    });
}

function registerStreakClauses(harness: ExemptionClauseHarness): void {
    const { check, freshLedger, buildEligibleRequest } = harness;
    check('a measurement below the relaxed line is refused even with a full streak', () => {
        const ledger = freshLedger();
        const belowVal = (policy.SUBSTANTIVE_RATIO_BAND.floor ?? 0) - 0.02;
        const outcome = ledger.requestExemption(
            buildEligibleRequest({ measured: belowVal, eligibilityValue: belowVal }),
        );
        assert.strictEqual(outcome.outcome, ledgerLib.GRANT_INELIGIBLE);
        assert.ok(outcome.reasons.some((reason) => reason.includes('relaxed line')));
    });

    check('a streak clears when its identifier stops failing', () => {
        const ledger = freshLedger();
        for (let i = 0; i < 4; i += 1) {
            ledger.recordRunStreaks([{ file: TEST_FILE, type: TARGET_DEFICIT }]);
        }
        const key = ledgerLib.streakKey(TEST_FILE, TARGET_DEFICIT);
        assert.strictEqual(ledger.loadStreaks().get(key), 4);
        ledger.recordRunStreaks([{ file: 'src/other.ts', type: TARGET_DEFICIT }]);
        assert.strictEqual(ledger.loadStreaks().get(key), undefined);
    });

    check('an unreadable ledger degrades to no grant rather than an exception', () => {
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-exemption-bad-'));
        try {
            const streakFile = path.join(dir, 'streaks.json');
            const exemptionFile = path.join(dir, 'exemptions.json');
            fs.writeFileSync(streakFile, '{ this is not json', 'utf8');
            fs.writeFileSync(exemptionFile, '{ neither is this', 'utf8');
            const ledger = ledgerLib.createLedger({ streakFile, exemptionFile });
            assert.strictEqual(ledger.loadStreaks().size, 0);
            assert.strictEqual(ledger.loadExemptions().size, 0);
            assert.strictEqual(
                ledger.requestExemption(buildEligibleRequest({ streak: 1 })).outcome,
                ledgerLib.GRANT_INELIGIBLE,
            );
            assert.strictEqual(
                ledger.requestExemption(buildEligibleRequest()).outcome,
                ledgerLib.GRANT_GRANTED,
            );
        } finally {
            fs.rmSync(dir, { recursive: true, force: true });
        }
    });
}

/**
 * Registers the 7 refusal, scope-contract, and corrupt-ledger clauses on the harness.
 *
 * @param harness - Harness primitives supplied by `scripts/validate-diff-exemption.ts`.
 */
export function registerExemptionScopeCases(harness: ExemptionClauseHarness): void {
    registerScopeClauses(harness);
    registerStreakClauses(harness);
}
