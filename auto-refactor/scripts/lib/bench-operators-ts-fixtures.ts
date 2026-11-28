/**
 * Module: Verification Helper — TypeScript Operator Benchmark Fixtures
 * File Path: scripts/lib/bench-operators-ts-fixtures.ts
 * Architecture Role: Generates deterministic, zero-I/O in-memory workloads for the 7 TypeScript
 *   core mathematical operators (Warshall, MoE dispatcher, prefix triage, adaptive bias router,
 *   MCTS 3-ply COW fork, semantic correlation clustering, and Jeffreys DSpark rollouts).
 * Dependencies & Triggers: Consumed by `scripts/lib/bench-operators-suites.ts`; zero runtime deps.
 * Responsibilities: Provide repeatable synthetic inputs without touching disk.
 * Exit Semantics & Design Rationale: Pure LCG PRNG generators ensuring stable floors across runs.
 */

import type { DispatchableReviewItem } from '../../dist/core/experts/grouped-dispatcher';
import type { PraxisCardContext } from '../../dist/core/praxis/contracts';
import type { CandidateStrategy } from '../../dist/core/praxis/mcts/mcts-contracts';
import type { SpeculativeEditStep } from '../../dist/core/praxis/mcts/dspark-confidence-scheduler';
import type { PraxisDiagnosticCard } from '../../dist/core/praxis/presentation/presentation-types';
import type { ExpertTelemetrySnapshot } from '../../dist/core/router/adaptive-bias-router';
import type { RuleCalibrationStats } from '../../dist/core/scoring/confidence-calibration';

function nextRand(state: { value: number }): number {
    state.value = (Math.imul(state.value, 1664525) + 1013904223) >>> 0;
    return state.value;
}

/**
 * Generates a 128x128 sparse directed boolean adjacency matrix for Warshall closure benchmarks.
 *
 * @returns Matrix size and initial `Uint8Array` adjacency buffer.
 */
export function buildWarshallMatrix128(): { size: number; baseMatrix: Uint8Array } {
    const size = 128;
    const baseMatrix = new Uint8Array(size * size);
    const rng = { value: 0xc0ffee01 };
    for (let i = 0; i < size; i++) {
        baseMatrix[i * size + ((i + 1) % size)] = 1;
        for (let k = 0; k < 2; k++) {
            const target = nextRand(rng) % size;
            baseMatrix[i * size + target] = 1;
        }
    }
    return { size, baseMatrix };
}

/**
 * Generates 500 dispatchable review items covering both 32-bit and high-slot masks.
 *
 * @returns Array of dispatchable review items.
 */
export function buildDispatchItems500(): DispatchableReviewItem[] {
    const items: DispatchableReviewItem[] = [];
    const rng = { value: 0x13579bdf };
    for (let i = 0; i < 500; i++) {
        const mask32 = (nextRand(rng) & 0x8055_0f0f) >>> 0;
        const highBit = i % 10 === 0 ? 1n << 35n : 0n;
        items.push({
            id: `slice_${i}`,
            filePath: `src/mod_${i % 40}.ts`,
            activeMask: mask32,
            activeMaskBigInt: highBit > 0n ? BigInt(mask32) | highBit : undefined,
        });
    }
    return items;
}

/**
 * Generates 2,000 delta lines for `fastInspectSliceDelta` zero-trim LUT benchmarking.
 *
 * @returns Array of 2,000 synthetic added code lines.
 */
export function buildTriageLines2000(): string[] {
    const template = [
        '    // documentation comment explaining invariant',
        '    const counter = total + 1;',
        '    if (counter > limit) return fallback;',
        '    const payload = await fetchStream(url);',
        '    fs.writeFileSync(targetPath, payload);',
        '    interface MetricRow { readonly id: string; readonly value: number; }',
        '    const tag = "steady-state-literal-42";',
        '        ',
    ];
    const lines: string[] = [];
    for (let i = 0; i < 2000; i++) {
        lines.push(template[i % template.length]);
    }
    return lines;
}

/**
 * Generates 32-expert telemetry snapshots for `AdaptiveExpertBiasRouter`.
 *
 * @returns Array of 32 telemetry records.
 */
export function buildAdaptiveTelemetry32(): ExpertTelemetrySnapshot[] {
    const records: ExpertTelemetrySnapshot[] = [];
    for (let slot = 0; slot < 32; slot++) {
        records.push({
            bit: (1 << slot) >>> 0,
            slot,
            currentQueueDepth: slot % 6,
            rollingAvgLatencyUs: 120 + slot * 15,
            totalDispatches: 20 + slot * 3,
            actionableFindingsYield: (slot * 5) % 19,
        });
    }
    return records;
}

/**
 * Generates a 3-ply MCTS exploration card and 4 compatible candidate strategies.
 *
 * @returns Card context and candidate strategies for `MctsExplorer.explore`.
 */
export function buildMctsTournamentFixture(): {
    card: PraxisCardContext;
    candidates: CandidateStrategy[];
} {
    const card: PraxisCardContext = {
        cardId: 'bench-mcts-card',
        cardType: 'refactor',
        cellId: 'bench-cell',
        agentUid: 'bench-agent',
    };
    const candidates: CandidateStrategy[] = [0, 1, 2, 3].map((idx) => ({
        strategyId: `strat_${idx}`,
        label: `Refactor Strategy ${idx}`,
        fileModifications: new Map<string, string>([
            [
                `src/target_${idx}.ts`,
                `export function cleanFn_${idx}(x: number): number {\n` +
                    `    return x + ${idx + 1};\n}\n`,
            ],
        ]),
    }));
    return { card, candidates };
}

/**
 * Generates 300 diagnostic cards across 30 locations for `aggregateSemanticOverlappingCards`.
 *
 * @returns Array of 300 diagnostic cards.
 */
export function buildDiagnosticCards300(): PraxisDiagnosticCard[] {
    const ruleIds = [
        'complexity',
        'high-complexity',
        'deep-nesting',
        'large-file',
        'GOV-EXC-001',
        'empty-catch',
        'magic-number',
        'duplicate-literal',
        'no-console',
        'GOV-PRF-004',
    ];
    const severities: Array<'block' | 'warn' | 'info' | 'pass'> = ['block', 'warn', 'info', 'pass'];
    const badgeColors: Record<
        'block' | 'warn' | 'info' | 'pass',
        'red' | 'yellow' | 'blue' | 'green'
    > = {
        block: 'red',
        warn: 'yellow',
        info: 'blue',
        pass: 'green',
    };
    const cards: PraxisDiagnosticCard[] = [];
    for (let i = 0; i < 300; i++) {
        const locIdx = i % 30;
        const severity = severities[i % severities.length];
        const ruleId = ruleIds[i % ruleIds.length];
        cards.push({
            id: `card_${i}`,
            ruleId,
            severity,
            badgeText: `[${severity.toUpperCase()}]`,
            badgeColor: badgeColors[severity],
            file: `src/domain/file_${locIdx % 10}.ts`,
            line: 10 + locIdx * 3,
            title: `Diagnostic ${i}`,
            message: `Summary for rule ${ruleId}`,
            remediation: 'Extract cohesive helper',
            sourceAgentDirective: `FIX:${ruleId}@${10 + locIdx * 3}`,
        });
    }
    return cards;
}

/**
 * Generates speculative edit steps and Jeffreys rule stats for `DSparkConfidenceScheduler`.
 *
 * @returns Edit step sequence and rule calibration statistics map.
 */
export function buildDSparkRolloutFixture(): {
    steps: SpeculativeEditStep[];
    stats: ReadonlyMap<string, RuleCalibrationStats>;
} {
    const stats = new Map<string, RuleCalibrationStats>([
        ['simplify-guard', { rule: 'simplify-guard', truePositives: 42, falsePositives: 3 }],
        ['extract-const', { rule: 'extract-const', truePositives: 30, falsePositives: 5 }],
        ['split-branch', { rule: 'split-branch', truePositives: 18, falsePositives: 4 }],
    ]);
    const rules = ['simplify-guard', 'extract-const', 'split-branch'];
    const steps: SpeculativeEditStep[] = [];
    for (let i = 0; i < 24; i++) {
        steps.push({
            id: `step_${i}`,
            filePath: `src/module_${i % 6}.ts`,
            ruleId: rules[i % rules.length],
            targetText: 'if (a && b) { if (c) { doWork(); } }',
            replacementText: 'if (!a || !b || !c) return;\ndoWork();',
            line: 10 + i,
        });
    }
    return { steps, stats };
}
