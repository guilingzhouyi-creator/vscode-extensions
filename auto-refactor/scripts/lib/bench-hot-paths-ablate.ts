/**
 * Module: Verification Helper — Hot-Path Governance Rule Ablation
 * File Path: scripts/lib/bench-hot-paths-ablate.ts
 * Architecture Role: Interleaved rule-attribution sweep used by `scripts/bench-hot-paths.ts`
 *     when `--ablate` is passed on the CLI.
 * Dependencies & Triggers: Loads `<root>/dist/core/governance/registry` via `createRequire`
 *     and drives `api.scan` against throwaway ablation configs.
 * Responsibilities: Measure each governance rule's marginal cost against an interleaved
 *     baseline and check whether positive deltas fit coherently inside the scan budget.
 * Exit Semantics & Design Rationale: Pure diagnostic printer; writes throwaway ablation
 *     configs under `cfgDir` matching legacy `--ablate` behavior.
 */

import * as fs from 'fs';
import { createRequire } from 'module';
import * as path from 'path';
import type * as ApiModule from '../../dist/api';
import type * as GovRegistryModule from '../../dist/core/governance/registry';

const loadDistModule = createRequire(__filename);

interface AblationScanInput {
    api: typeof ApiModule;
    cfgDir: string;
    apiOpts: ApiModule.ScanOptions;
    rulesOff: readonly string[];
    rounds: number;
}

async function measureScanWithDisabledRules(input: AblationScanInput): Promise<number> {
    const { api, cfgDir, apiOpts, rulesOff, rounds } = input;
    const rules: Record<string, { enabled: boolean }> = {};
    for (const ruleId of rulesOff) rules[ruleId] = { enabled: false };
    const cfgPath = path.join(cfgDir, `ablate-${rulesOff.length}-${rulesOff[0] ?? 'base'}.json`);
    fs.writeFileSync(
        cfgPath,
        JSON.stringify({
            include: ['src/**/*.ts'],
            analyzers: { governance: { enabled: true, options: { rules } } },
        }),
    );
    let fastestMs = Infinity;
    for (let round = 0; round < rounds; round += 1) {
        const startedNs = process.hrtime.bigint();
        await api.scan({ ...apiOpts, configFile: cfgPath });
        fastestMs = Math.min(fastestMs, Number(process.hrtime.bigint() - startedNs) / 1e6);
    }
    return fastestMs;
}

/** Inputs for `runGovernanceRuleAblation`. */
export interface GovernanceAblationOptions {
    /** Loaded engine API module. */
    api: typeof ApiModule;
    /** Package root directory. */
    projectRoot: string;
    /** Temporary config directory path. */
    cfgDir: string;
    /** Pre-built scan options template. */
    apiOpts: ApiModule.ScanOptions;
    /** Number of ablation rounds. */
    rounds: number;
}

/**
 * Attribute governance-scan cost across individual built-in rules with interleaved baselines.
 *
 * Concurrency: Sequential async benchmark; avoid concurrent runs to prevent timing races.
 *
 * @param options - Loaded API, project root, config directory, scan template, and round count.
 */
export async function runGovernanceRuleAblation(options: GovernanceAblationOptions): Promise<void> {
    const { api, projectRoot, cfgDir, apiOpts, rounds } = options;
    const { BUILTIN_GOVERNANCE_RULES } = loadDistModule(
        path.join(projectRoot, 'dist', 'core', 'governance', 'registry'),
    ) as typeof GovRegistryModule;
    const ruleIds = BUILTIN_GOVERNANCE_RULES.map((rule) => rule.id);
    console.log(`\n=== Rule attribution over ${ruleIds.length} rules (interleaved baseline) ===`);

    await measureScanWithDisabledRules({ api, cfgDir, apiOpts, rulesOff: [], rounds });
    const rows: Array<{ ruleId: string; baseMs: number; deltaMs: number }> = [];
    for (const ruleId of ruleIds) {
        const baseMs = await measureScanWithDisabledRules({
            api,
            cfgDir,
            apiOpts,
            rulesOff: [],
            rounds,
        });
        const withoutMs = await measureScanWithDisabledRules({
            api,
            cfgDir,
            apiOpts,
            rulesOff: [ruleId],
            rounds,
        });
        rows.push({ ruleId, baseMs, deltaMs: withoutMs - baseMs });
    }

    rows.sort((rowA, rowB) => rowB.deltaMs - rowA.deltaMs);
    const referenceMs = rows.length > 0 ? rows[0].baseMs : 0;
    for (const row of rows) {
        const sharePct = ((row.deltaMs / row.baseMs) * 100).toFixed(1);
        const signedDelta = (row.deltaMs >= 0 ? '+' : '') + row.deltaMs.toFixed(1);
        console.log(
            `  ${row.ruleId.padEnd(16)} ${signedDelta} ms`.padEnd(28) + `${sharePct.padStart(6)}%`,
        );
    }

    const positiveMs = rows.reduce((sum, row) => sum + Math.max(0, row.deltaMs), 0);
    console.log(
        `\n  baseline ~= ${referenceMs.toFixed(0)} ms, sum of positive deltas = ${positiveMs.toFixed(0)} ms`,
    );
    if (positiveMs > referenceMs) {
        console.log(
            '  INCOHERENT: the deltas sum to more than the whole scan, so the ranking is drift, not cost.\n' +
                '  Raise ROUNDS or shorten the sweep before drawing conclusions from it.',
        );
    } else {
        console.log('  Coherent: the deltas fit inside the baseline.');
    }
}
