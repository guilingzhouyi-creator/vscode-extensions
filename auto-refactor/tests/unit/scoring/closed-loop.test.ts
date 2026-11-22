/**
 * Module: Unit Tests — Closed-Loop Adjudication Contract
 * File Path: tests/unit/scoring/closed-loop.test.ts
 * Architecture Role: Guards the end-to-end adjudication loop: calibration corpus intake shifts
 *   arbiter verdicts, review queue excludes settled/automated findings, fix outcomes reach
 *   review memory cleanly, and confidence-gated rework targets unproven bounded findings.
 * Dependencies & Triggers: Vitest unit suite; consumes `calibration-corpus`, `review-queue`,
 *   `fix-outcome-tracker`, `confidence-rework`, and `finding-confidence-arbiter`.
 * Responsibilities:
 *   1. Assert a valid corpus changes an arbiter verdict while corrupt/malformed inputs are rejected;
 *   2. Assert the review queue excludes blocking, suppressed, and trusted actionable patches;
 *   3. Assert resolved rules survive line shifts, respect active analyzers, and stay bounded;
 *   4. Assert rework selects only bounded, unproven, non-blocking findings and refutes cleanly;
 *   5. Assert emitted category and rework strategy tokens remain inside their declared unions.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory unit assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    MAX_FIX_RESULTS_PER_FILE,
    deriveResolvedRules,
    reconcileFixResults,
} from '../../../src/core/memory/fix-outcome-tracker';
import type { HistoricalFixResult, ReviewMemoryRecord } from '../../../src/core/memory/types';
import {
    REWORK_DEEPEN_AST,
    REWORK_DEFER_EXTERNAL_EVIDENCE,
    REWORK_SWAP_ANALYZER_SET,
    REWORK_WIDEN_CONTEXT,
    VERDICT_CONFIRMED,
    VERDICT_REFUTED,
    buildInvalidationEvents,
    collectReworkAnalyzers,
    dropRefutedFindings,
    expandWindow,
    hasLocalRework,
    planRework,
    reconcileRework,
    resolveIssueConfidence,
    summarizeRework,
} from '../../../src/core/pipeline/confidence-rework';
import {
    QUEUE_ADVISORY,
    QUEUE_NEEDS_HUMAN,
    QUEUE_RUNTIME_EVIDENCE,
    QUEUE_UNCALIBRATED,
    buildReviewQueue,
    categorizeForReview,
    countNeedsHuman,
    serializeReviewQueue,
} from '../../../src/core/reporting/review-queue';
import {
    CALIBRATION_CORPUS_SCHEMA,
    loadCalibrationCorpus,
    parseCalibrationCorpus,
} from '../../../src/core/scoring/calibration-corpus';
import {
    FindingConfidenceArbiter,
    type ArbitratedFinding,
} from '../../../src/core/scoring/finding-confidence-arbiter';
import type { QualityScoreBreakdown } from '../../../src/core/scoring/scoringTypes';
import type { Issue } from '../../../src/core/types';

function makeIssue(overrides: Partial<Issue> = {}): Issue {
    return {
        id: 'constants:magic-number:src/a.ts:1',
        analyzer: 'constants',
        rule: 'magic-number',
        severity: 'warning',
        message: 'Magic number 42',
        location: { file: 'src/a.ts', start: { line: 1, column: 1 }, end: { line: 1, column: 9 } },
        detail: {},
        ...overrides,
    };
}

function makeFinding(overrides: Partial<ArbitratedFinding> = {}): ArbitratedFinding {
    return {
        issue: makeIssue(),
        tier: 'advisory',
        confidence: 0.75,
        confidenceSource: 'uncalibrated',
        calibrationSampleSize: 0,
        mustBlock: false,
        isSuppressed: false,
        isPrunedBySlice: false,
        rationale: 'rationale',
        ...overrides,
    };
}

describe('Closed-Loop Adjudication Contract', () => {
    it('accepts valid calibration corpora, rejects corrupt payloads, and shifts arbiter confidence', async () => {
        const accepted = parseCalibrationCorpus({
            schema: CALIBRATION_CORPUS_SCHEMA,
            rules: [
                { rule: 'magic-number', truePositives: 14, falsePositives: 6 },
                { rule: 'high-complexity', truePositives: 3, falsePositives: 9 },
            ],
        });
        expect(accepted.stats).toHaveLength(2);
        expect(accepted.rejections).toHaveLength(0);

        const rejected = parseCalibrationCorpus({
            schema: CALIBRATION_CORPUS_SCHEMA,
            rules: [
                { rule: '', truePositives: 1, falsePositives: 0 },
                { rule: 'negative', truePositives: -1, falsePositives: 0 },
                { rule: 'stringly', truePositives: '3', falsePositives: 0 },
                { rule: 'empty', truePositives: 0, falsePositives: 0 },
                { rule: 'dup', truePositives: 1, falsePositives: 0 },
                { rule: 'dup', truePositives: 2, falsePositives: 0 },
                'not-an-object',
            ],
        });
        expect(rejected.stats).toHaveLength(1);
        expect(rejected.rejections).toHaveLength(6);

        expect(parseCalibrationCorpus({ schema: 'other/v9', rules: [] }).stats).toHaveLength(0);
        expect(parseCalibrationCorpus(null).rejections).toHaveLength(1);
        expect(parseCalibrationCorpus({ schema: CALIBRATION_CORPUS_SCHEMA }).stats).toHaveLength(0);

        const unreadable = loadCalibrationCorpus('corpus.json', async () => {
            throw new Error('EACCES');
        });
        expect(unreadable).toBeInstanceOf(Promise);
        await expect(unreadable).resolves.toBeDefined();

        const malformed = await loadCalibrationCorpus('corpus.json', async () => '{ not json');
        expect(malformed.stats).toHaveLength(0);
        expect(malformed.rejections).toHaveLength(1);
        expect(malformed.rejections[0]).toContain('not valid JSON');
        expect(await loadCalibrationCorpus(undefined, async () => undefined)).toEqual({
            stats: [],
            rejections: [],
        });

        const target = makeIssue();
        const uncalibrated = new FindingConfidenceArbiter().arbitrateFinding(target);
        const calibrated = new FindingConfidenceArbiter({
            ruleCalibrationStats: accepted.stats,
        }).arbitrateFinding(target);
        expect(uncalibrated.confidenceSource).toBe('uncalibrated');
        expect(calibrated.confidenceSource).toBe('calibrated');
        expect(calibrated.calibrationSampleSize).toBe(20);
        expect(calibrated.confidence).not.toBe(uncalibrated.confidence);
    });

    it('builds a deterministic review queue excluding settled or automated findings', () => {
        const queue = buildReviewQueue([
            makeFinding({ mustBlock: true }),
            makeFinding({ isSuppressed: true }),
            makeFinding({
                tier: 'actionable',
                executablePatch: { file: 'src/a.ts', safeToAutomate: true },
            }),
            makeFinding({
                issue: makeIssue({ evidence: { confidence: 0.4, requiresRuntime: true } }),
            }),
            makeFinding({
                confidenceSource: 'calibrated',
                calibrationSampleSize: 40,
                issue: makeIssue({ evidence: { confidence: 0.5, requiresRuntime: true } }),
            }),
            makeFinding(),
            makeFinding({
                tier: 'advisory',
                confidenceSource: 'calibrated',
                calibrationSampleSize: 60,
            }),
            makeFinding({
                tier: 'advisory',
                confidenceSource: 'calibrated',
                calibrationSampleSize: 1,
            }),
        ]);

        expect(queue.map((record) => record.category)).toEqual([
            QUEUE_NEEDS_HUMAN,
            QUEUE_RUNTIME_EVIDENCE,
            QUEUE_UNCALIBRATED,
            QUEUE_ADVISORY,
        ]);
        expect(countNeedsHuman(queue)).toBe(1);
        expect(queue).toHaveLength(4);

        expect(categorizeForReview(makeFinding({ mustBlock: true }))).toBeUndefined();
        expect(categorizeForReview(makeFinding({ isSuppressed: true }))).toBeUndefined();
        expect(
            categorizeForReview(
                makeFinding({
                    tier: 'actionable',
                    executablePatch: { file: 'x', safeToAutomate: true },
                }),
            ),
        ).toBeUndefined();
        expect(
            categorizeForReview(
                makeFinding({
                    tier: 'advisory',
                    confidenceSource: 'calibrated',
                    calibrationSampleSize: 60,
                    executablePatch: { file: 'x', safeToAutomate: true },
                }),
            ),
        ).toBe(QUEUE_ADVISORY);

        const body = serializeReviewQueue(queue);
        expect(serializeReviewQueue([])).toBe('');
        expect(body.trim().split('\n')).toHaveLength(4);
        const parsed = JSON.parse(body.trim().split('\n')[0]) as {
            category: string;
            requiresRuntime: boolean;
            rationale: string;
        };
        expect(parsed.category).toBe(QUEUE_NEEDS_HUMAN);
        expect(parsed.requiresRuntime).toBe(true);
        expect(typeof parsed.rationale).toBe('string');

        const shuffled = buildReviewQueue([
            makeFinding({
                tier: 'advisory',
                confidenceSource: 'calibrated',
                calibrationSampleSize: 60,
            }),
            makeFinding(),
            makeFinding({
                confidenceSource: 'calibrated',
                calibrationSampleSize: 40,
                issue: makeIssue({ evidence: { confidence: 0.5, requiresRuntime: true } }),
            }),
            makeFinding({
                issue: makeIssue({ evidence: { confidence: 0.4, requiresRuntime: true } }),
            }),
        ]);
        expect(serializeReviewQueue(shuffled)).toBe(body);
    });

    it('derives resolved rules accurately and keeps fix outcome history bounded', () => {
        const record: ReviewMemoryRecord = {
            filePath: 'src/a.ts',
            fileHash: 'h',
            astDigest: 'd',
            codeDomains: [],
            ruleHits: [
                {
                    id: 'x:alpha:src/a.ts:1',
                    analyzer: 'x',
                    rule: 'alpha',
                    severity: 'warning',
                    line: 1,
                    message: '',
                },
                {
                    id: 'x:beta:src/a.ts:2',
                    analyzer: 'x',
                    rule: 'beta',
                    severity: 'warning',
                    line: 2,
                    message: '',
                },
            ],
            qualityScores: {} as QualityScoreBreakdown,
            lastAudited: 1,
            revisionId: 'r',
            contextWindows: { imports: [], exports: [] },
            fixResults: [],
        };

        expect(deriveResolvedRules(undefined, [makeIssue()])).toEqual([]);
        expect(deriveResolvedRules(record, [makeIssue({ rule: 'alpha' })])).toEqual(['beta']);
        expect(deriveResolvedRules(record, [])).toEqual(['alpha', 'beta']);
        expect(deriveResolvedRules(record, [makeIssue({ rule: 'gamma' })])).toEqual([
            'alpha',
            'beta',
        ]);
        expect(deriveResolvedRules(record, [], ['x'])).toEqual(['alpha', 'beta']);
        expect(deriveResolvedRules(record, [], ['some-other-analyzer'])).toEqual([]);

        const first = reconcileFixResults([], ['beta'], 'rev-1', 100, 'agent');
        expect(first).toHaveLength(1);
        expect(first[0].fixedRules).toEqual(['beta']);
        expect(reconcileFixResults(first, ['beta'], 'rev-1', 100, 'agent')).toHaveLength(1);

        let history: readonly HistoricalFixResult[] = [];
        for (let idx = 0; idx < MAX_FIX_RESULTS_PER_FILE + 3; idx++) {
            history = reconcileFixResults(history, [`rule-${idx}`], `rev-${idx}`, idx, 'agent');
        }
        expect(history).toHaveLength(MAX_FIX_RESULTS_PER_FILE);
        expect(history[history.length - 1].patchId).toBe(
            `rescan:rev-${MAX_FIX_RESULTS_PER_FILE + 2}`,
        );
    });

    it('plans confidence-gated rework, reconciles refutations, and validates token unions', () => {
        const plan = (issues: readonly Issue[], skippedAnalyzers?: readonly string[]) =>
            planRework({ issues, confidenceThreshold: 0.65, wasBounded: true, skippedAnalyzers });

        expect(
            planRework({
                issues: [makeIssue({ evidence: { confidence: 0.1 } })],
                confidenceThreshold: 0.65,
                wasBounded: false,
            }),
        ).toEqual([]);
        expect(plan([makeIssue({ evidence: { confidence: 0.65 } })])).toEqual([]);
        expect(plan([makeIssue({ severity: 'error', evidence: { confidence: 0.1 } })])).toEqual([]);

        const weak = plan([makeIssue({ evidence: { confidence: 0.2 } })]);
        expect(weak).toHaveLength(1);
        expect(weak[0].strategy).toBe(REWORK_WIDEN_CONTEXT);

        const wholeSymbol = plan([
            makeIssue({ analyzer: 'complexity', rule: 'CPX-001', evidence: { confidence: 0.2 } }),
        ]);
        expect(wholeSymbol[0].strategy).toBe(REWORK_DEEPEN_AST);

        const deferred = plan([
            makeIssue({ evidence: { confidence: 0.2, requiresRuntime: true } }),
        ]);
        expect(deferred[0].strategy).toBe(REWORK_DEFER_EXTERNAL_EVIDENCE);
        expect(hasLocalRework(deferred)).toBe(false);

        const swapped = plan([makeIssue({ evidence: { confidence: 0.2 } })], ['security']);
        expect(swapped[0].strategy).toBe(REWORK_SWAP_ANALYZER_SET);
        expect(collectReworkAnalyzers(swapped, ['security'])).toEqual(['constants', 'security']);

        expect(expandWindow([100, 200], 2)).toEqual([1, 300]);
        expect(expandWindow([50, 50], 2)).toEqual([50, 50]);
        expect(resolveIssueConfidence(makeIssue())).toBe(0.5);
        expect(resolveIssueConfidence(makeIssue({ evidence: { confidence: 1.7 } }))).toBe(1);

        const confirmed = reconcileRework(weak, [makeIssue()]);
        expect(confirmed[0].verdict).toBe(VERDICT_CONFIRMED);
        const refuted = reconcileRework(weak, []);
        expect(refuted[0].verdict).toBe(VERDICT_REFUTED);
        expect(summarizeRework(refuted)).toEqual({ evaluated: 1, confirmed: 0, refuted: 1 });
        expect(dropRefutedFindings([weak[0].issue], refuted)).toEqual([]);

        const events = buildInvalidationEvents(refuted, 'src/a.ts', 42);
        expect(events).toHaveLength(1);
        expect(events[0].type).toBe('SPECULATIVE_INVALIDATION');
        expect(events[0].severity).toBe('info');
        expect(buildInvalidationEvents(confirmed, 'src/a.ts', 42)).toHaveLength(0);

        const categories = new Set([
            QUEUE_NEEDS_HUMAN,
            QUEUE_RUNTIME_EVIDENCE,
            QUEUE_UNCALIBRATED,
            QUEUE_ADVISORY,
        ]);
        const strategies = new Set([
            REWORK_WIDEN_CONTEXT,
            REWORK_DEEPEN_AST,
            REWORK_SWAP_ANALYZER_SET,
            REWORK_DEFER_EXTERNAL_EVIDENCE,
        ]);
        expect(categories.size).toBe(4);
        expect(strategies.size).toBe(4);
        expect(VERDICT_CONFIRMED).not.toBe(VERDICT_REFUTED);
        const category = categorizeForReview(makeFinding());
        expect(category !== undefined && categories.has(category)).toBe(true);
    });
});
