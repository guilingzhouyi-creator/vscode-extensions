/**
 * Module: Unit Tests — Incremental Slice Audit Engine & Sparse MoE
 * File Path: tests/unit/diff/validate-slice-audit.test.ts
 * Architecture Role: Verifies fine-grained AST slice extraction, feature vector classification,
 *   sparse MoE CED routing suppression, cross-file call-chain impact propagation, GOV-SLC-001
 *   breaking side-effect guard, sub-50ms latency budget, and Praxis slice audit facade verdicts.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *   `ASTSliceExtractor`, `SparseMoEGateRouter`, `CallChainImpactTracer`,
 *   `createPraxisSliceAuditService`, `SymbolIndex`, and `CallGraph`.
 * Responsibilities:
 *   1. Assert signature + control-flow slice extraction on pricing mutation deltas;
 *   2. Assert doc-only and literal-only CED cold bypass ratios (`<= 15%`);
 *   3. Assert reverse call-chain propagation and `GOV-SLC-001` error issuance;
 *   4. Assert Praxis slice audit latency budget and bounded sparse-bridged replay window.
 * Exit Semantics & Design Rationale: Deterministic in-memory assertions over synthetic pricing
 *   and billing call graphs with zero external disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    ASTSliceExtractor,
    CallChainImpactTracer,
    SparseMoEGateRouter,
    createPraxisSliceAuditService,
    type ASTSliceNode,
} from '../../../src/api';
import { CallGraph } from '../../../src/core/intelligence/callGraph';
import { SymbolIndex } from '../../../src/core/intelligence/symbol-index';

const PRICING_FILE = 'src/pricing.ts';
const BILLING_FILE = 'src/billing.ts';
const CONTROLLER_FILE = 'src/controller.ts';
const COMPUTE_TOTAL = 'computeTotal';

const OLD_PRICING_CODE = [
    'export function computeTotal(basePrice: number): number {',
    '  return basePrice * 1.1;',
    '}',
    '',
    'export function formatCurrency(amount: number): string {',
    '  return "$" + amount.toFixed(2);',
    '}',
].join('\n');

const NEW_PRICING_CODE = [
    'export function computeTotal(basePrice: number, discount: number = 0): number {',
    '  if (basePrice < 0) throw new Error("negative price");',
    '  return (basePrice - discount) * 1.1;',
    '}',
    '',
    'export function formatCurrency(amount: number): string {',
    '  return "$" + amount.toFixed(2);',
    '}',
].join('\n');

function createPricingCallGraph(): CallGraph {
    const index = new SymbolIndex();
    index.addDefinitions([
        {
            name: COMPUTE_TOTAL,
            kind: 'function',
            file: PRICING_FILE,
            line: 1,
        },
        {
            name: 'processOrder',
            kind: 'function',
            file: BILLING_FILE,
            line: 10,
        },
        {
            name: 'handleCheckout',
            kind: 'function',
            file: CONTROLLER_FILE,
            line: 50,
        },
    ]);
    index.addReferences([
        {
            name: COMPUTE_TOTAL,
            file: BILLING_FILE,
            line: 15,
            column: 5,
            kind: 'call',
            caller: 'processOrder',
        },
        {
            name: 'processOrder',
            file: CONTROLLER_FILE,
            line: 65,
            column: 5,
            kind: 'call',
            caller: 'handleCheckout',
        },
    ]);
    return new CallGraph(index);
}

describe('Incremental Slice Audit Engine & Sparse MoE Validation', () => {
    it('extracts fine-grained AST slices with signature and control-flow feature vectors', () => {
        const extractor = new ASTSliceExtractor();
        const slices = extractor.extractSlices(
            PRICING_FILE,
            OLD_PRICING_CODE,
            NEW_PRICING_CODE,
            [1, 2, 3],
        );

        expect(slices.length).toBeGreaterThanOrEqual(1);
        const targetSlice = slices.find((slice) => slice.symbolName === COMPUTE_TOTAL);
        expect(targetSlice).toBeDefined();
        expect(targetSlice?.filePath).toBe(PRICING_FILE);
        expect(targetSlice?.isExported).toBe(true);
        expect(targetSlice?.featureVector.hasSignatureMutation).toBe(true);
        expect(targetSlice?.featureVector.hasControlFlowMutation).toBe(true);
        expect(targetSlice?.primaryKind).toBe('signature');
    });

    it('suppresses cold analyzers via Sparse MoE CED routing for doc-only and literal-only slices', () => {
        const router = new SparseMoEGateRouter();

        const docSlice: ASTSliceNode = {
            sliceId: 'slice:doc',
            filePath: 'src/doc.ts',
            startLine: 1,
            endLine: 5,
            nodeKind: 'CommentBlock',
            symbolName: 'doc',
            isExported: false,
            featureVector: {
                hasSignatureMutation: false,
                hasControlFlowMutation: false,
                hasLiteralMutation: false,
                hasAsyncMutation: false,
                hasIoMutation: false,
                hasTypeMutation: false,
                isDocOnly: true,
            },
            primaryKind: 'doc-comment',
        };
        const docPlan = router.routeSlice(docSlice);
        expect(docPlan.activationRatio).toBeLessThanOrEqual(0.15);
        expect(docPlan.activeAnalyzers).toContain('comments');
        expect(docPlan.activeAnalyzers).not.toContain('complexity');

        const litSlice: ASTSliceNode = {
            sliceId: 'slice:lit',
            filePath: 'src/constants.ts',
            startLine: 1,
            endLine: 2,
            nodeKind: 'VariableStatement',
            symbolName: 'MAX_RETRIES',
            isExported: true,
            featureVector: {
                hasSignatureMutation: false,
                hasControlFlowMutation: false,
                hasLiteralMutation: true,
                hasAsyncMutation: false,
                hasIoMutation: false,
                hasTypeMutation: false,
                isDocOnly: false,
            },
            primaryKind: 'literal',
        };
        const litPlan = router.routeSlice(litSlice);
        expect(litPlan.activationRatio).toBeLessThanOrEqual(0.15);
        expect(litPlan.activeAnalyzers).toContain('constants');
        expect(litPlan.activeAnalyzers).not.toContain('governance');
    });

    it('traces reverse call chains and emits GOV-SLC-001 on breaking external signature mutations', () => {
        const callGraph = createPricingCallGraph();
        const tracer = new CallChainImpactTracer();

        const nonBreaking = tracer.traceSymbolImpact(
            COMPUTE_TOTAL,
            PRICING_FILE,
            false,
            callGraph,
            3,
        );
        expect(nonBreaking.totalImpactedCallers).toBe(2);
        expect(nonBreaking.impactedFiles).toContain(BILLING_FILE);
        expect(nonBreaking.impactedFiles).toContain(CONTROLLER_FILE);
        expect(nonBreaking.hasBreakingMutation).toBe(false);

        const breaking = tracer.traceSymbolImpact(COMPUTE_TOTAL, PRICING_FILE, true, callGraph, 3);
        expect(breaking.riskLevel).toBe('CRITICAL');
        expect(breaking.issues.length).toBeGreaterThanOrEqual(1);
        const sliceIssue = breaking.issues[0];
        expect(sliceIssue.rule).toBe('GOV-SLC-001');
        expect(sliceIssue.severity).toBe('error');
        expect(sliceIssue.analyzer).toBe('governance');
    });

    it('executes Praxis slice audit within latency budget and populates sparse-bridged replay windows', async () => {
        const callGraph = createPricingCallGraph();
        const praxisService = createPraxisSliceAuditService();
        const runs = 5;
        const latencies: number[] = [];

        for (let iter = 0; iter < runs; iter += 1) {
            const verdict = await praxisService.auditSlice(
                {
                    filePath: PRICING_FILE,
                    oldContent: OLD_PRICING_CODE,
                    newContent: NEW_PRICING_CODE,
                    changedLines: [1, 2, 3],
                    maxCallDepth: 3,
                },
                callGraph,
            );
            latencies.push(verdict.latencyMs);
        }

        const avgLatency = latencies.reduce((acc, current) => acc + current, 0) / runs;
        expect(avgLatency).toBeLessThan(50);

        const fullVerdict = await praxisService.auditSlice(
            {
                filePath: PRICING_FILE,
                oldContent: OLD_PRICING_CODE,
                newContent: NEW_PRICING_CODE,
                changedLines: [1, 2, 3],
            },
            callGraph,
        );

        expect(fullVerdict.filePath).toBe(PRICING_FILE);
        expect(fullVerdict.slices.length).toBeGreaterThan(0);
        expect(fullVerdict.routingPlan.activeAnalyzers.length).toBeGreaterThan(0);
        expect(fullVerdict.impacts.length).toBeGreaterThan(0);
        expect(fullVerdict.status).toBe('BLOCK');
        expect(fullVerdict.replayWindow).toBeDefined();
        expect(typeof fullVerdict.replayWindow?.isBounded).toBe('boolean');
        expect(typeof fullVerdict.replayWindow?.sparseReferenceCount).toBe('number');
        expect(fullVerdict.replayWindow?.isBounded).toBe(true);
        expect(fullVerdict.replayWindow?.sparseReferenceCount).toBeGreaterThan(0);
        expect(fullVerdict.replayWindow?.isSparseBridged).toBe(true);
        expect(Array.isArray(fullVerdict.replayWindow?.sparseReferences)).toBe(true);
    });
});
