/**
 * Verifies DualPipe bidirectional schedule decomposition and execution overlap metrics
 * (`BidirectionalAuditScheduler`), plus SWA bounded syntactic anchor indexing, LRU caching,
 * replay window guards, and issue pruning (`SwaBoundedReplayManager`).
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { Scanner } from '../../../src/core/analyzer';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const {
    BidirectionalAuditScheduler,
    SwaBoundedReplayManager,
    REASON_BOUNDED_LOCAL,
    REASON_SIGNATURE_MUTATION,
    REASON_GLOBAL_MUTATION,
    REASON_MULTI_ANCHOR_SPAN,
    SEVERITY_WARNING,
    SEVERITY_ERROR,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SAMPLE_SOURCE = [
    'import { something } from "./other";',
    '',
    'export function calculateTax(amount: number): number {',
    '    const rate = 0.2;',
    '    return amount * rate;',
    '}',
    '',
    'export class AccountManager {',
    '    private balance: number = 0;',
    '',
    '    public deposit(val: number): void {',
    '        this.balance += val;',
    '    }',
    '}',
].join('\n');

const MODIFIED_LOCAL_SOURCE = [
    'import { something } from "./other";',
    '',
    'export function calculateTax(amount: number): number {',
    '    const rate = 0.25; // modified rate',
    '    return Math.round(amount * rate);',
    '}',
    '',
    'export class AccountManager {',
    '    private balance: number = 0;',
    '',
    '    public deposit(val: number): void {',
    '        this.balance += val;',
    '    }',
    '}',
].join('\n');

const MODIFIED_SIGNATURE_SOURCE = [
    'import { something } from "./other";',
    '',
    'export function calculateTax(amount: number, discount: number = 0): number {',
    '    const rate = 0.2;',
    '    return amount * rate;',
    '}',
    '',
    'export class AccountManager {',
    '    private balance: number = 0;',
    '',
    '    public deposit(val: number): void {',
    '        this.balance += val;',
    '    }',
    '}',
].join('\n');

const MODIFIED_IMPORT_SOURCE = [
    'import { something, another } from "./other";',
    '',
    'export function calculateTax(amount: number): number {',
    '    const rate = 0.2;',
    '    return amount * rate;',
    '}',
    '',
    'export class AccountManager {',
    '    private balance: number = 0;',
    '',
    '    public deposit(val: number): void {',
    '        this.balance += val;',
    '    }',
    '}',
].join('\n');

describe('DualPipe bidirectional scheduler and SWA bounded replay manager', () => {
    it('constructs Warmup -> Overlap -> Cooldown schedule topologies accurately', () => {
        const scheduler = new BidirectionalAuditScheduler(64);

        expect(scheduler.buildSchedulePlan([])).toHaveLength(0);

        const singleSteps = scheduler.buildSchedulePlan([
            { filePath: 'src/single.ts', oldContent: '', newContent: '' },
        ]);
        expect(singleSteps).toHaveLength(1);
        expect(singleSteps[0]).toMatchObject({
            isOverlap: false,
            forwardFile: 'src/single.ts',
            backwardFile: 'src/single.ts',
        });

        const steps = scheduler.buildSchedulePlan([
            { filePath: 'src/a.ts', oldContent: '', newContent: '' },
            { filePath: 'src/b.ts', oldContent: '', newContent: '' },
            { filePath: 'src/c.ts', oldContent: '', newContent: '' },
            { filePath: 'src/d.ts', oldContent: '', newContent: '' },
        ]);
        expect(steps).toHaveLength(5);
        expect(steps[0]).toMatchObject({
            stepIndex: 0,
            forwardFile: 'src/a.ts',
            backwardFile: undefined,
            isOverlap: false,
        });
        expect(steps[1]).toMatchObject({
            stepIndex: 1,
            forwardFile: 'src/b.ts',
            backwardFile: 'src/a.ts',
            isOverlap: true,
        });
        expect(steps[2]).toMatchObject({
            stepIndex: 2,
            forwardFile: 'src/c.ts',
            backwardFile: 'src/b.ts',
            isOverlap: true,
        });
        expect(steps[3]).toMatchObject({
            stepIndex: 3,
            forwardFile: 'src/d.ts',
            backwardFile: 'src/c.ts',
            isOverlap: true,
        });
        expect(steps[4]).toMatchObject({
            stepIndex: 4,
            forwardFile: undefined,
            backwardFile: 'src/d.ts',
            isOverlap: false,
        });
    });

    it('executes bidirectional overlap pipeline and tracks overlap and bubble metrics', async () => {
        const scheduler = new BidirectionalAuditScheduler(64);
        const stubScanner = {
            getPlan: () => [{ name: 'naming' }, { name: 'complexity' }],
            getReviewMemory: () => ({ get: () => undefined, put: () => {} }),
            getTrajectoryManager: () => ({
                getTrajectory: () => undefined,
                recordRevision: () => null,
            }),
            getDependencyGraph: () => null,
            getQualityScorer: () => ({
                evaluateFile: () => ({
                    compositeScore: 92,
                    debtScore: 5,
                    maintainabilityScore: 90,
                    reliabilityScore: 95,
                    securityScore: 100,
                }),
            }),
            runAnalyzers: async () => ({
                issues: [],
                metric: { eloc: 40, loc: 60, cc: 4, depth: 2 },
            }),
        } as unknown as Scanner;

        const result = await scheduler.execute(stubScanner, [
            { filePath: 'file1.ts', oldContent: 'const a = 1;', newContent: 'const a = 2;' },
            { filePath: 'file2.ts', oldContent: 'const b = 1;', newContent: 'const b = 2;' },
            { filePath: 'file3.ts', oldContent: 'const c = 1;', newContent: 'const c = 2;' },
        ]);

        expect(result.fastVerdicts.size).toBe(3);
        expect(result.deepVerdicts.size).toBe(3);
        expect(result.scheduleSteps).toHaveLength(4);
        expect(result.metrics.totalSteps).toBe(4);
        expect(result.metrics.overlapCount).toBe(2);
        expect(result.metrics.bubbleCount).toBe(2);
        expect(result.metrics.overlapRatio).toBe(0.5);
        expect(result.metrics.totalLatencyMs).toBeGreaterThanOrEqual(0);
        expect(result.overallStatus).toBe('SPECULATIVE_PASSED');
    });

    it('indexes top-level syntactic anchors and returns cached references on repeat queries', () => {
        const swaManager = new SwaBoundedReplayManager({ maxWindowLines: 128 });
        swaManager.clearCache();

        const anchors = swaManager.indexAnchors('src/account.ts', SAMPLE_SOURCE);
        expect(anchors).toHaveLength(2);
        expect(anchors[0]).toMatchObject({ name: 'calculateTax', startLine: 3, endLine: 6 });
        expect(anchors[0].signatureHash.length).toBeGreaterThan(0);
        expect(anchors[1]).toMatchObject({ name: 'AccountManager', startLine: 8, endLine: 14 });

        const cachedAnchors = swaManager.indexAnchors('src/account.ts', SAMPLE_SOURCE);
        expect(cachedAnchors).toBe(anchors);
        expect(swaManager.getCacheStats().hitCount).toBe(1);
    });

    it('bounds localized edits and escalates signature, import, and multi-anchor mutations', () => {
        const swaManager = new SwaBoundedReplayManager({ maxWindowLines: 128 });

        const localWindow = swaManager.computeReplayWindow(
            'src/account.ts',
            SAMPLE_SOURCE,
            MODIFIED_LOCAL_SOURCE,
            [4, 5],
        );
        expect(localWindow).toMatchObject({
            isBounded: true,
            requiresFullReplay: false,
            startLine: 3,
            endLine: 6,
            reason: REASON_BOUNDED_LOCAL,
        });
        expect(swaManager.canUseSwaReplay(localWindow)).toBe(true);

        const signatureWindow = swaManager.computeReplayWindow(
            'src/account.ts',
            SAMPLE_SOURCE,
            MODIFIED_SIGNATURE_SOURCE,
            [3, 3],
        );
        expect(signatureWindow).toMatchObject({
            isBounded: false,
            requiresFullReplay: true,
            reason: REASON_SIGNATURE_MUTATION,
        });
        expect(swaManager.canUseSwaReplay(signatureWindow)).toBe(false);

        const importWindow = swaManager.computeReplayWindow(
            'src/account.ts',
            SAMPLE_SOURCE,
            MODIFIED_IMPORT_SOURCE,
            [1, 1],
        );
        expect(importWindow.requiresFullReplay).toBe(true);
        expect(importWindow.reason).toBe(REASON_GLOBAL_MUTATION);

        const crossWindow = swaManager.computeReplayWindow(
            'src/account.ts',
            SAMPLE_SOURCE,
            MODIFIED_LOCAL_SOURCE,
            [5, 10],
        );
        expect(crossWindow.requiresFullReplay).toBe(true);
        expect(crossWindow.reason).toBe(REASON_MULTI_ANCHOR_SPAN);
    });

    it('prunes issues outside bounded windows and preserves all issues on full replay', () => {
        const swaManager = new SwaBoundedReplayManager({ maxWindowLines: 128 });
        const localWindow = swaManager.computeReplayWindow(
            'src/account.ts',
            SAMPLE_SOURCE,
            MODIFIED_LOCAL_SOURCE,
            [4, 5],
        );
        const signatureWindow = swaManager.computeReplayWindow(
            'src/account.ts',
            SAMPLE_SOURCE,
            MODIFIED_SIGNATURE_SOURCE,
            [3, 3],
        );

        const testIssues: Issue[] = [
            {
                id: 'rule1:1',
                analyzer: 'comments',
                rule: 'missing-jsdoc',
                severity: SEVERITY_WARNING,
                message: 'missing jsdoc on line 1',
                detail: {},
                location: {
                    file: 'src/account.ts',
                    start: { line: 1, column: 1 },
                    end: { line: 1, column: 1 },
                },
            },
            {
                id: 'rule2:4',
                analyzer: 'naming',
                rule: 'bad-identifier',
                severity: SEVERITY_WARNING,
                message: 'bad naming on line 4',
                detail: {},
                location: {
                    file: 'src/account.ts',
                    start: { line: 4, column: 5 },
                    end: { line: 4, column: 5 },
                },
            },
            {
                id: 'rule3:10',
                analyzer: 'complexity',
                rule: 'high-complexity',
                severity: SEVERITY_ERROR,
                message: 'high complexity on line 10',
                detail: {},
                location: {
                    file: 'src/account.ts',
                    start: { line: 10, column: 1 },
                    end: { line: 10, column: 1 },
                },
            },
        ];

        const pruned = swaManager.pruneIssuesOutsideWindow(testIssues, localWindow);
        expect(pruned).toHaveLength(1);
        expect(pruned[0].id).toBe('rule2:4');

        const unpruned = swaManager.pruneIssuesOutsideWindow(testIssues, signatureWindow);
        expect(unpruned).toHaveLength(3);
    });
});
