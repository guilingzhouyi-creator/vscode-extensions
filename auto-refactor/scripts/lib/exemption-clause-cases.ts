/**
 * Module: Verification Harness — Staged Differential Exemption Clause Cases
 * File Path: scripts/lib/exemption-clause-cases.ts
 * Architecture Role: Registers the 8 density-band, voucher, and grant lifecycle clauses and
 *   delegates the 7 refusal/scope/corrupt-ledger clauses to `exemption-scope-cases.ts`.
 * Dependencies & Triggers: Consumes `./exemption-clause-runtime` and `./exemption-scope-cases`;
 *   invoked by `scripts/validate-diff-exemption.ts`.
 * Responsibilities:
 *   1. Assert density band invariants and enum/table enumerability;
 *   2. Assert TSPR voucher bounds, non-exemptible violations, 3-streak grants, reuse, expiry;
 *   3. Invoke `registerExemptionScopeCases` so all 15 clauses execute in canonical order.
 * Exit Semantics & Design Rationale: Pure clause registration; never mutates repo grants.
 */

import * as assert from 'node:assert';
import { ledgerLib, policy, type ExemptionClauseHarness } from './exemption-clause-runtime';
import { registerExemptionScopeCases } from './exemption-scope-cases';

const TARGET_DEFICIT = 'SUBSTANTIVE_TARGET_DEFICIT';
const TEST_FILE = 'src/example-short-module.ts';

function registerBandClauses(harness: ExemptionClauseHarness): void {
    const { check } = harness;
    check('bands declare a floor below a target and a relaxed line strictly between them', () => {
        for (const band of [policy.SUBSTANTIVE_RATIO_BAND, policy.TSPR_BAND]) {
            const target = band.target ?? 0;
            const floor = band.floor ?? 0;
            assert.ok(target > floor, 'target must sit above the floor');
            const relaxed = ledgerLib.relaxedLineFor(band);
            assert.ok(relaxed >= floor, `relaxed line ${relaxed} undercut floor ${floor}`);
            assert.ok(relaxed < target, 'the relaxed line must stay below the target');
        }
        assert.strictEqual(
            ledgerLib.relaxedLineFor(policy.SUBSTANTIVE_RATIO_BAND),
            Math.max(
                policy.SUBSTANTIVE_RATIO_BAND.floor ?? 0,
                (policy.SUBSTANTIVE_RATIO_BAND.target ?? 0) - policy.EXEMPTION_POLICY.maxDrop,
            ),
        );
    });

    check('every declared band is internally coherent, and the table is enumerable', () => {
        assert.deepStrictEqual(policy.findBandIncoherence(), [], 'no band may contradict itself');
        const names = policy.listBands().map((entry) => entry.name);
        assert.ok(names.includes('substantiveRatio'), 'the substantive band must be enumerable');
        assert.ok(names.includes('tspr'), 'the payload band must be enumerable');
        for (const { name, band } of policy.listBands()) {
            assert.ok(policy.describeBand(band).length > 0, `${name} must render a readable range`);
        }
    });

    check('density classification separates a floor breach from a target deficit', () => {
        const floor = policy.SUBSTANTIVE_RATIO_BAND.floor ?? 0;
        const target = policy.SUBSTANTIVE_RATIO_BAND.target ?? 0;
        assert.strictEqual(
            policy.classifyDensity(floor - 0.01, policy.SUBSTANTIVE_RATIO_BAND),
            policy.DENSITY_FLOOR_BREACH,
        );
        assert.strictEqual(
            policy.classifyDensity(floor + 0.01, policy.SUBSTANTIVE_RATIO_BAND),
            policy.DENSITY_TARGET_DEFICIT,
        );
        assert.strictEqual(
            policy.classifyDensity(target, policy.SUBSTANTIVE_RATIO_BAND),
            policy.DENSITY_IN_BAND,
        );
        assert.strictEqual(policy.classifyBand(400, { ceiling: 360 }), policy.BAND_ABOVE_CEILING);
        assert.strictEqual(policy.classifyBand(200, { ceiling: 360 }), policy.BAND_IN_BAND);
    });
}

function registerVoucherClauses(harness: ExemptionClauseHarness): void {
    const { check } = harness;
    check('a high payload ratio lifts only the substantive target, never its floor', () => {
        assert.strictEqual(policy.TSPR_VOUCH_FOR_DENSITY, 0.85);
        assert.ok(policy.TSPR_VOUCH_FOR_DENSITY > (policy.TSPR_BAND.target ?? 0));
        const subFloor = policy.SUBSTANTIVE_RATIO_BAND.floor ?? 0;
        const subTarget = policy.SUBSTANTIVE_RATIO_BAND.target ?? 0;
        const tsprFloor = policy.TSPR_BAND.floor ?? 0;
        for (const [sub, tspr] of [
            [0.5, 0.98],
            [0.44, 0.98],
            [0.9, 0.1],
        ] as const) {
            const expected =
                sub < subFloor
                    ? policy.DENSITY_FLOOR_BREACH
                    : sub < subTarget
                      ? policy.DENSITY_TARGET_DEFICIT
                      : policy.DENSITY_IN_BAND;
            assert.strictEqual(
                policy.classifyDensity(sub, policy.SUBSTANTIVE_RATIO_BAND),
                expected,
            );
            assert.strictEqual(
                policy.classifyDensity(tspr, policy.TSPR_BAND),
                tspr < tsprFloor ? policy.DENSITY_FLOOR_BREACH : policy.DENSITY_IN_BAND,
            );
        }
    });

    check('structural violations carry no exemption band', () => {
        assert.strictEqual(policy.isNonExemptible('BATCH_ADD_OVERFLOW'), true);
        assert.strictEqual(policy.isNonExemptible('CAPABILITY_EROSION'), true);
        assert.strictEqual(ledgerLib.bandForViolation('BATCH_ADD_OVERFLOW'), null);
        assert.strictEqual(
            ledgerLib.bandForViolation(TARGET_DEFICIT),
            policy.SUBSTANTIVE_RATIO_BAND,
        );
    });
}

function registerGrantClauses(harness: ExemptionClauseHarness): void {
    const { check, freshLedger, buildEligibleRequest, seedStreak } = harness;
    check('the third consecutive block is the earliest grant, and two blocks never suffice', () => {
        assert.strictEqual(policy.EXEMPTION_POLICY.minStreak, 3);
        const ledger = freshLedger();
        seedStreak(ledger, 2);
        assert.strictEqual(
            ledger.requestExemption(buildEligibleRequest({ streak: 2 })).outcome,
            ledgerLib.GRANT_INELIGIBLE,
            'two blocks must never grant',
        );
        seedStreak(ledger, 1);
        const granted = ledger.requestExemption(buildEligibleRequest());
        assert.strictEqual(granted.outcome, ledgerLib.GRANT_GRANTED);
        assert.strictEqual(
            granted.record?.relaxedLine,
            ledgerLib.relaxedLineFor(policy.SUBSTANTIVE_RATIO_BAND),
        );
        assert.strictEqual(ledger.loadExemptions().size, 1);
    });

    check('a fresh checkout reuses the committed grant without a new streak', () => {
        const ledger = freshLedger();
        const first = ledger.requestExemption(buildEligibleRequest());
        assert.strictEqual(first.outcome, ledgerLib.GRANT_GRANTED);

        const reopened = ledgerLib.createLedger(ledger.ledgerPaths);
        reopened.recordRunStreaks([{ file: TEST_FILE, type: TARGET_DEFICIT }]);
        const replay = reopened.requestExemption(buildEligibleRequest({ streak: 1 }));
        assert.strictEqual(replay.outcome, ledgerLib.GRANT_REUSED);
    });

    check('a grant expires once the measurement falls below the relaxed line', () => {
        const ledger = freshLedger();
        ledger.requestExemption(buildEligibleRequest({ measured: 0.58, eligibilityValue: 0.58 }));
        const droppedVal = (policy.SUBSTANTIVE_RATIO_BAND.floor ?? 0) - 0.01;
        const dropped = ledger.requestExemption(
            buildEligibleRequest({ measured: droppedVal, eligibilityValue: droppedVal }),
        );
        assert.strictEqual(dropped.outcome, ledgerLib.GRANT_EXHAUSTED);
    });
}

/**
 * Registers all 15 staged differential exemption clauses on the caller's harness.
 *
 * @param harness - Harness primitives supplied by `scripts/validate-diff-exemption.ts`.
 */
export function registerExemptionCases(harness: ExemptionClauseHarness): void {
    registerBandClauses(harness);
    registerVoucherClauses(harness);
    registerGrantClauses(harness);
    registerExemptionScopeCases(harness);
}
