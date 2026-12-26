/**
 * Module: Verification Harness — Exemption Clause Runtime Loader & Contracts
 * File Path: scripts/lib/exemption-clause-runtime.ts
 * Architecture Role: Resolves the repository root across `scripts/lib/` and compiled
 *   `scripts/dist/lib/`, loads bounds policy/ledger helpers, and declares typed harness contracts.
 * Dependencies & Triggers: Loads repo-root `scripts/common/lib/*` policy/ledger modules.
 * Responsibilities:
 *   1. Resolve package/repo root independent of compiled output depth;
 *   2. Provide typed handles `policy` and `ledgerLib`;
 *   3. Define `ExemptionClauseHarness` and policy/ledger record interfaces.
 * Exit Semantics & Design Rationale: Eliminates duplicated loader/contract definitions across
 *   the clause definitions and harness runner while keeping both modules well within ELOC budgets.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';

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

const REPO_ROOT = path.dirname(resolvePackageRoot(__dirname));
const loadCommonLib = createRequire(__filename);

/** Density or volume band contract exported by `diff-bounds-policy.js`. */
export interface BandDescriptor {
    readonly floor?: number;
    readonly target?: number;
    readonly ceiling?: number;
    readonly rule?: string;
}

/** Exemption policy fields loaded from `diff-bounds-policy.js`. */
export interface ExemptionPolicyContract {
    readonly minStreak: number;
    readonly maxDrop: number;
    readonly maxPerBatch: number;
    readonly maxNewFilePhysAdd: number;
    readonly maxStreakBeforeAck: number;
    readonly rule: string;
}

/** Input payload for `requestExemption`. */
export interface ExemptionRequestPayload {
    readonly file: string;
    readonly violationType: string;
    readonly ruleId: string;
    readonly isNew: boolean;
    readonly physAdd: number;
    readonly measured: number;
    readonly eligibilityValue: number;
    readonly streak: number;
    readonly batchGrantedCount: number;
    readonly reason?: string;
}

/** Grant/refusal verdict returned by `requestExemption`. */
export interface ExemptionOutcome {
    readonly outcome: string;
    readonly reasons: string[];
    readonly record?: { readonly relaxedLine: number };
}

/** Scoped ledger operations returned by `createLedger`. */
export interface ScopedExemptionLedger {
    readonly paths: { readonly streakFile: string; readonly exemptionFile: string };
    readonly ledgerPaths?: { readonly streakFile: string; readonly exemptionFile: string };
    readonly loadStreaks: () => Map<string, number>;
    readonly recordRunStreaks: (
        violations: ReadonlyArray<{ readonly file?: string; readonly type: string }>,
    ) => Record<string, number>;
    readonly loadExemptions: () => Map<string, unknown>;
    readonly requestExemption: (request: ExemptionRequestPayload) => ExemptionOutcome;
}

/** Typed policy surface loaded from `scripts/common/lib/diff-bounds-policy.js`. */
export interface DiffBoundsPolicyModule {
    readonly EXEMPTION_POLICY: ExemptionPolicyContract;
    readonly SUBSTANTIVE_RATIO_BAND: BandDescriptor;
    readonly TSPR_BAND: BandDescriptor;
    readonly TSPR_VOUCH_FOR_DENSITY: number;
    readonly DENSITY_FLOOR_BREACH: string;
    readonly DENSITY_TARGET_DEFICIT: string;
    readonly DENSITY_IN_BAND: string;
    readonly BAND_ABOVE_CEILING: string;
    readonly BAND_IN_BAND: string;
    readonly classifyDensity: (val: number, band: BandDescriptor) => string;
    readonly classifyBand: (val: number, band: BandDescriptor) => string;
    readonly isNonExemptible: (violationType: string) => boolean;
    readonly listBands: () => ReadonlyArray<{
        readonly name: string;
        readonly band: BandDescriptor;
    }>;
    readonly findBandIncoherence: () => string[];
    readonly describeBand: (band: BandDescriptor) => string;
}

/** Typed ledger surface loaded from `scripts/common/lib/diff-exemption-ledger.js`. */
export interface DiffExemptionLedgerModule {
    readonly createLedger: (paths: {
        readonly streakFile: string;
        readonly exemptionFile: string;
    }) => ScopedExemptionLedger;
    readonly relaxedLineFor: (band: {
        readonly floor?: number;
        readonly target?: number;
    }) => number;
    readonly streakKey: (filePath: string, violationType: string) => string;
    readonly bandForViolation: (violationType: string) => BandDescriptor | null;
    readonly GRANT_GRANTED: string;
    readonly GRANT_REUSED: string;
    readonly GRANT_EXHAUSTED: string;
    readonly GRANT_INELIGIBLE: string;
    readonly GRANT_QUOTA_EXHAUSTED: string;
}

/** Harness callbacks injected by `scripts/validate-diff-exemption.ts`. */
export interface ExemptionClauseHarness {
    readonly check: (name: string, body: () => void) => void;
    readonly freshLedger: () => ScopedExemptionLedger & {
        readonly ledgerPaths: { readonly streakFile: string; readonly exemptionFile: string };
    };
    readonly buildEligibleRequest: (
        overrides?: Partial<ExemptionRequestPayload>,
    ) => ExemptionRequestPayload;
    readonly seedStreak: (
        ledger: ScopedExemptionLedger,
        count: number,
        request?: ExemptionRequestPayload,
    ) => void;
}

/** Loaded policy constants and classifiers from repository root. */
export const policy = loadCommonLib(
    path.join(REPO_ROOT, 'scripts', 'common', 'lib', 'diff-bounds-policy'),
) as DiffBoundsPolicyModule;

/** Loaded exemption ledger module from repository root. */
export const ledgerLib = loadCommonLib(
    path.join(REPO_ROOT, 'scripts', 'common', 'lib', 'diff-exemption-ledger'),
) as DiffExemptionLedgerModule;
