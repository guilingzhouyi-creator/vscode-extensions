/**
 * Module: Verification Harness — Staged Differential Exemption Contract
 * File Path: scripts/validate-diff-exemption.ts
 * Architecture Role: Orchestrates execution and reporting of the 15 staged differential
 *   exemption contract clauses defined in `scripts/lib/exemption-clause-cases.ts`.
 * Dependencies & Triggers: Consumes `./lib/exemption-clause-cases` and
 *   `./lib/exemption-clause-runtime`; invoked directly via compiled `scripts/dist/`.
 * Responsibilities:
 *   1. Provide temporary isolated-ledger fixtures, request factory, and streak seeder;
 *   2. Register and run every exemption clause, cleaning all scratch directories afterwards;
 *   3. Emit one verdict line per clause and exit non-zero when any clause fails.
 * Exit Semantics & Design Rationale: Exits 0 when all 15 clauses hold and 1 on any violation.
 *   Never touches the repository's committed streak or exemption grant ledgers.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { registerExemptionCases } from './lib/exemption-clause-cases';
import {
    ledgerLib,
    policy,
    type ExemptionRequestPayload,
    type ScopedExemptionLedger,
} from './lib/exemption-clause-runtime';

const TARGET_DEFICIT = 'SUBSTANTIVE_TARGET_DEFICIT';
const TEST_FILE = 'src/example-short-module.ts';
const TEST_RULE = 'GAT-DENS-001';

interface ClauseResult {
    readonly name: string;
    readonly ok: boolean;
    readonly message?: string;
}

function buildEligibleRequest(
    overrides: Partial<ExemptionRequestPayload> = {},
): ExemptionRequestPayload {
    return {
        file: TEST_FILE,
        violationType: TARGET_DEFICIT,
        ruleId: TEST_RULE,
        isNew: true,
        physAdd: 42,
        measured: 0.55,
        eligibilityValue: 0.55,
        streak: policy.EXEMPTION_POLICY.minStreak,
        batchGrantedCount: 0,
        ...overrides,
    };
}

function seedStreak(
    ledger: ScopedExemptionLedger,
    count: number,
    request: ExemptionRequestPayload = buildEligibleRequest(),
): void {
    for (let i = 0; i < count; i += 1) {
        ledger.recordRunStreaks([{ file: request.file, type: request.violationType }]);
    }
}

function runAllExemptionClauses(): number {
    const results: ClauseResult[] = [];
    const createdDirs: string[] = [];

    const check = (name: string, body: () => void): void => {
        try {
            body();
            results.push({ name, ok: true });
        } catch (error: unknown) {
            const message = error instanceof Error ? error.message : String(error);
            results.push({ name, ok: false, message });
        }
    };

    const freshLedger = () => {
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-exemption-'));
        createdDirs.push(dir);
        const ledgerPaths = {
            streakFile: path.join(dir, 'streaks.json'),
            exemptionFile: path.join(dir, 'exemptions.json'),
        };
        return { ...ledgerLib.createLedger(ledgerPaths), ledgerPaths };
    };

    try {
        registerExemptionCases({ check, freshLedger, buildEligibleRequest, seedStreak });
    } finally {
        for (const dir of createdDirs) {
            fs.rmSync(dir, { recursive: true, force: true });
        }
    }

    const failed = results.filter((entry) => !entry.ok);
    for (const entry of results) {
        const mark = entry.ok ? 'PASS' : 'FAIL';
        console.log(`${mark} ${entry.name}${entry.ok ? '' : ` — ${entry.message ?? ''}`}`);
    }
    if (failed.length > 0) {
        console.error(`\n${failed.length}/${results.length} exemption clauses failed.`);
        return 1;
    }
    console.log(`\n${results.length}/${results.length} exemption clauses hold.`);
    return 0;
}

process.exit(runAllExemptionClauses());
