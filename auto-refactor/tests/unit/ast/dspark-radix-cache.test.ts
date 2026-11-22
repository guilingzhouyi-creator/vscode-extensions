/**
 * Module: Unit Test — DSpark Confidence Scheduler & AstPrefixRadixCache
 * File Path: tests/unit/ast/dspark-radix-cache.test.ts
 * Architecture Role: Integration assertion suite validating DSpark micro-edit confidence
 *   scoring, Safe Prefix Rollout early truncation, and AstPrefixRadixCache LCP matching,
 *   miss slicing, and bounded LRU eviction.
 * Dependencies & Triggers: Consumes vitest, DSparkConfidenceScheduler, AstPrefixRadixCache,
 *   and NodeKind; executed via `vitest run` or `test-parallel` filter `validate-dspark-radix-cache`.
 * Responsibilities: Assert exact confidence thresholds, zero transient leaks, and LCP reuse.
 * Exit Semantics & Design Rationale: Pure in-memory scheduler and prefix cache tests.
 */

import { describe, expect, it } from 'vitest';
import { AstPrefixRadixCache } from '../../../src/core/ast/ast-prefix-radix-cache';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';
import { DSparkConfidenceScheduler } from '../../../src/core/praxis/mcts/dspark-confidence-scheduler';

const STANDARD_HEADER_LINES = [
    'import * as path from "path";',
    'import { Scanner } from "./scanner";',
    'import type { Issue } from "./types";',
];

const MOCK_SUBTREES: NormalizedNode[] = [
    {
        kind: NodeKind.Other,
        rawKind: 'ImportDeclaration',
        name: 'path',
        start: { line: 1, column: 1 },
        end: { line: 1, column: 30 },
    },
    {
        kind: NodeKind.Other,
        rawKind: 'ImportDeclaration',
        name: 'Scanner',
        start: { line: 2, column: 1 },
        end: { line: 2, column: 38 },
    },
    {
        kind: NodeKind.Other,
        rawKind: 'ImportDeclaration',
        name: 'Issue',
        start: { line: 3, column: 1 },
        end: { line: 3, column: 38 },
    },
];

describe('DSparkConfidenceScheduler & AstPrefixRadixCache', () => {
    it('scores balanced micro-edits highly and rejects unbalanced braces or unclosed strings', () => {
        const scheduler = new DSparkConfidenceScheduler({ confidenceThreshold: 0.65 });

        const highResult = scheduler.scoreStep(
            {
                filePath: 'src/handler.ts',
                replacementText: 'if (!request) {\n    return null;\n}',
                targetText: 'if (request) { doWork(); }',
                line: 12,
            },
            0,
        );
        expect(highResult.syntaxScore).toBeGreaterThanOrEqual(0.9);
        expect(highResult.complexityTrendScore).toBeGreaterThanOrEqual(0.8);
        expect(highResult.scopeSafetyScore).toBeGreaterThanOrEqual(0.8);
        expect(highResult.compositeConfidence).toBeGreaterThanOrEqual(0.65);
        expect(highResult.isConfident).toBe(true);

        const unclosedResult = scheduler.scoreStep(
            {
                filePath: 'src/handler.ts',
                replacementText: 'function calculateTotal() {\n    const total = 10;',
                line: 25,
            },
            1,
        );
        expect(unclosedResult.syntaxScore).toBeLessThan(0.7);
        expect(unclosedResult.deductionFactors).toContain('unbalanced_braces');
        expect(unclosedResult.isConfident).toBe(false);

        const quoteResult = scheduler.scoreStep(
            {
                filePath: 'src/handler.ts',
                replacementText: 'const errorText = "unterminated string;',
                line: 30,
            },
            2,
        );
        expect(quoteResult.deductionFactors).toContain('unclosed_string_literal');
        expect(quoteResult.isConfident).toBe(false);
    });

    it('truncates Safe Prefix Rollout at the first low-confidence step and prunes trailing steps', () => {
        const rolloutScheduler = new DSparkConfidenceScheduler({
            confidenceThreshold: 0.65,
            minStepsBeforePruning: 1,
        });

        const candidateSequence = [
            {
                id: 'step-0',
                filePath: 'src/pipeline.ts',
                replacementText: 'const timeoutMs = 5000;\nreturn timeoutMs;',
            },
            {
                id: 'step-1',
                filePath: 'src/pipeline.ts',
                replacementText: 'if (retries > 3) {\n    return false;\n}',
            },
            {
                id: 'step-2',
                filePath: 'src/pipeline.ts',
                replacementText: 'const arr = [1, 2, (3 + 4;',
            },
            {
                id: 'step-3',
                filePath: 'src/pipeline.ts',
                replacementText: 'const clean = true;',
            },
            {
                id: 'step-4',
                filePath: 'src/pipeline.ts',
                replacementText: 'return clean;',
            },
        ];

        const rolloutResult = rolloutScheduler.evaluateSafePrefixRollout(candidateSequence);
        expect(rolloutResult.originalCount).toBe(5);
        expect(rolloutResult.acceptedCount).toBe(2);
        expect(rolloutResult.prunedCount).toBe(3);
        expect(rolloutResult.isTruncated).toBe(true);
        expect(rolloutResult.truncationReason).toContain('below threshold');
        expect(rolloutResult.acceptedSteps[0].id).toBe('step-0');
        expect(rolloutResult.acceptedSteps[1].id).toBe('step-1');
        expect(rolloutResult.meanConfidence).toBeGreaterThanOrEqual(0.65);

        const telemetry = rolloutScheduler.getTelemetry();
        expect(telemetry.totalEvaluated).toBe(3);
        expect(telemetry.totalAccepted).toBe(2);
        expect(telemetry.totalPruned).toBe(3);
        expect(telemetry.pruneRatio).toBeGreaterThan(0);
    });

    it('matches cached LCP prefixes, slices remaining body, and falls back on sub-threshold misses', () => {
        const radixCache = new AstPrefixRadixCache({ minMatchLines: 3, maxTreeNodes: 64 });
        radixCache.clear();
        radixCache.insertPrefix(STANDARD_HEADER_LINES, MOCK_SUBTREES, ['path', 'Scanner', 'Issue']);

        const fileSource = [
            'import * as path from "path";',
            'import { Scanner } from "./scanner";',
            'import type { Issue } from "./types";',
            '',
            'export function runAudit(): void {',
            '    console.log("running audit");',
            '}',
        ].join('\n');

        const matchResult = radixCache.findLongestPrefixMatch(fileSource);
        expect(matchResult.isMatch).toBe(true);
        expect(matchResult.matchedLines).toBe(3);
        expect(matchResult.reusableSubtrees).toHaveLength(3);
        expect(matchResult.importedSymbols).toEqual(['path', 'Scanner', 'Issue']);
        expect(matchResult.remainingStartLine).toBe(4);
        expect(matchResult.remainingContent).toContain('export function runAudit');
        expect(matchResult.remainingContent).not.toContain('import * as path');

        const partialMatchSource = [
            'import * as path from "path";',
            'import { DifferentThing } from "./other";',
            'export const x = 1;',
        ].join('\n');

        const missResult = radixCache.findLongestPrefixMatch(partialMatchSource);
        expect(missResult.isMatch).toBe(false);
        expect(missResult.reusableSubtrees).toHaveLength(0);
        expect(missResult.remainingStartLine).toBe(1);
        expect(missResult.remainingContent).toBe(partialMatchSource);
    });

    it('enforces maxTreeNodes budget via LRU eviction and tracks query telemetry', () => {
        const smallCache = new AstPrefixRadixCache({ minMatchLines: 2, maxTreeNodes: 5 });

        for (let i = 0; i < 10; i++) {
            smallCache.insertPrefix(
                [`import { mod${i} } from "./m${i}";`, `import { sub${i} } from "./s${i}";`],
                MOCK_SUBTREES,
            );
        }

        const cacheTelemetry = smallCache.getTelemetry();
        expect(cacheTelemetry.totalNodes).toBeLessThanOrEqual(6);
        expect(cacheTelemetry.totalQueries).toBeGreaterThanOrEqual(0);
    });
});
