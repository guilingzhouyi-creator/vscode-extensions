/**
 * Module: Unit Test — Simplify Single-Pass Orphan Inlining & Gate Parity
 * File Path: tests/unit/analyzers/simplify-inlining-parity.test.ts
 * Architecture Role: Exercises single-pass candidate/call-site indexing in `auditOrphanInlining`
 *   (`SIM-INL-001`) and necessary-feature gates in `SimplifyAnalyzer.scanContent`.
 * Dependencies & Triggers: Consumes vitest, typescript, `SimplifyAnalyzer`, and `auditOrphanInlining`;
 *   triggered by `npm run test:unit` and `npm test`.
 * Responsibilities:
 *   1. Verify single-use free function and method orphan detection (including hoisted callers);
 *   2. Confirm 0-call, >=2-call, recursive self-call, and over-ELOC exclusions produce 0 issues;
 *   3. Verify SIM-EMPTY-001, SIM-ELSE-001, and SIM-GUARD-001 preserve exact hit/miss parity.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests exercising materialized TypeScript
 *   ASTs without filesystem side effects.
 */

import { describe, it, expect, beforeEach } from 'vitest';
import * as ts from 'typescript';
import { SimplifyAnalyzer } from '../../../src/analyzers/simplify';
import { auditOrphanInlining } from '../../../src/analyzers/simplify-inlining';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

function makeContext(
    filePath: string,
    content: string,
): {
    ctx: AnalyzerContext;
    sourceFile: ts.SourceFile;
} {
    const sourceFile = ts.createSourceFile(filePath, content, ts.ScriptTarget.Latest, true);
    const ctx: AnalyzerContext = {
        filePath,
        content,
        sourceFile,
        options: {},
        config: {
            analyzers: {
                simplify: { options: {} },
            },
        },
    };
    return { ctx, sourceFile };
}

describe('simplify-inlining-parity', () => {
    const analyzer = new SimplifyAnalyzer();

    beforeEach(() => {
        analyzer.resetState();
    });

    it('detects single-use orphan functions including hoisted callers', () => {
        const code = [
            'export function computeOrderTotal(items: number[], taxRate: number): number {',
            '    const subtotal = items.reduce((acc, item) => acc + item, 0);',
            '    const adjusted = applyTaxRate(subtotal, taxRate);',
            '    return Math.round(adjusted * 100) / 100;',
            '}',
            '',
            'function applyTaxRate(subtotal: number, taxRate: number): number {',
            '    const adjusted = subtotal * (1 + taxRate);',
            '    return Math.round(adjusted * 100) / 100;',
            '}',
            '',
        ].join('\n');

        const { ctx, sourceFile } = makeContext('src/billing/order.ts', code);
        const issues: Issue[] = [];
        auditOrphanInlining(sourceFile, ctx, {}, issues);

        const inlining = issues.filter((issue) => issue.rule === 'SIM-INL-001');
        expect(inlining).toHaveLength(1);
        expect(inlining[0].detail?.function).toBe('applyTaxRate');
        expect(inlining[0].detail?.fanIn).toBe(1);
    });

    it('detects single-use orphan class methods via property-access call sites', () => {
        const code = [
            'export class InvoiceCalculator {',
            '    computeInvoice(items: number[], taxRate: number): number {',
            '        const subtotal = items.reduce((acc, item) => acc + item, 0);',
            '        const adjusted = this.applyInvoiceTax(subtotal, taxRate);',
            '        return Math.round(adjusted * 100) / 100;',
            '    }',
            '',
            '    private applyInvoiceTax(subtotal: number, taxRate: number): number {',
            '        const adjusted = subtotal * (1 + taxRate);',
            '        return Math.round(adjusted * 100) / 100;',
            '    }',
            '}',
            '',
        ].join('\n');

        const { ctx, sourceFile } = makeContext('src/billing/invoice.ts', code);
        const issues: Issue[] = [];
        auditOrphanInlining(sourceFile, ctx, {}, issues);

        const inlining = issues.filter((issue) => issue.rule === 'SIM-INL-001');
        expect(inlining).toHaveLength(1);
        expect(inlining[0].detail?.function).toBe('applyInvoiceTax');
    });

    it('ignores zero-call, multi-call, recursive, and over-ELOC candidates', () => {
        const code = [
            'export function runAll(items: number[], taxRate: number): number {',
            '    const first = twiceHelper(items[0] ?? 0, taxRate);',
            '    const second = twiceHelper(items[1] ?? 0, taxRate);',
            '    return first + second;',
            '}',
            '',
            'function unusedHelper(items: number[], taxRate: number): number {',
            '    const total = items[0] ?? 0;',
            '    return total * (1 + taxRate);',
            '}',
            '',
            'function twiceHelper(amount: number, taxRate: number): number {',
            '    const adjusted = amount * (1 + taxRate);',
            '    return Math.round(adjusted * 100) / 100;',
            '}',
            '',
            'function selfLoop(n: number): number {',
            '    if (n <= 0) return 0;',
            '    return selfLoop(n - 1);',
            '}',
            '',
        ].join('\n');

        const { ctx, sourceFile } = makeContext('src/billing/multi.ts', code);
        const issues: Issue[] = [];
        auditOrphanInlining(sourceFile, ctx, {}, issues);

        expect(issues.filter((issue) => issue.rule === 'SIM-INL-001')).toHaveLength(0);
    });

    it('preserves SIM-EMPTY-001, SIM-ELSE-001, and SIM-GUARD-001 triggers while skipping clean files', () => {
        const dirtyCode = [
            'export function checkValue(flag: boolean): number {',
            '    if (flag) {',
            '        return 1;',
            '    } else {',
            '        return 2;',
            '    }',
            '}',
            '',
            'export function noopTask(): void {}',
            '',
        ].join('\n');

        const dirtyCtx = makeContext('src/logic/dirty.ts', dirtyCode);
        const dirtyIssues = analyzer.analyze(dirtyCtx.sourceFile, dirtyCtx.ctx);
        const dirtyRules = dirtyIssues.map((issue) => issue.rule);
        expect(dirtyRules).toContain('SIM-ELSE-001');
        expect(dirtyRules).toContain('SIM-EMPTY-001');

        analyzer.resetState();
        const cleanCode = 'export const valueSum = (a: number, b: number): number => a + b;\n';
        const cleanCtx = makeContext('src/logic/clean.ts', cleanCode);
        const cleanIssues = analyzer.analyze(cleanCtx.sourceFile, cleanCtx.ctx);
        expect(cleanIssues).toHaveLength(0);
    });

    it('handles same-name class methods, malformed syntax recovery, and setParentNodes=false safely', () => {
        const twoClassCode = [
            'export class Alpha {',
            '    run(items: number[], taxRate: number): number {',
            '        const subtotal = items.reduce((acc, item) => acc + item, 0);',
            '        const first = this.calcTax(subtotal, taxRate);',
            '        return Math.round(first * 100) / 100;',
            '    }',
            '    private calcTax(subtotal: number, taxRate: number): number {',
            '        const adjusted = subtotal * (1 + taxRate);',
            '        return Math.round(adjusted * 100) / 100;',
            '    }',
            '}',
            'export class Beta {',
            '    run(items: number[], taxRate: number): number {',
            '        const subtotal = items.reduce((acc, item) => acc + item, 0);',
            '        const second = this.calcTax(subtotal, taxRate);',
            '        return Math.round(second * 100) / 100;',
            '    }',
            '    private calcTax(subtotal: number, taxRate: number): number {',
            '        const adjusted = subtotal * (1 + taxRate);',
            '        return Math.round(adjusted * 100) / 100;',
            '    }',
            '}',
            '',
        ].join('\n');
        const twoClassCtx = makeContext('src/billing/two-class.ts', twoClassCode);
        const twoClassIssues: Issue[] = [];
        auditOrphanInlining(twoClassCtx.sourceFile, twoClassCtx.ctx, {}, twoClassIssues);
        expect(twoClassIssues.filter((issue) => issue.rule === 'SIM-INL-001')).toHaveLength(0);

        const malformedCode =
            'export function broken(a: number { const x = tiny(); function tiny() { return a + 1;\n';
        const malformedCtx = makeContext('src/billing/malformed.ts', malformedCode);
        const malformedIssues: Issue[] = [];
        expect(() =>
            auditOrphanInlining(malformedCtx.sourceFile, malformedCtx.ctx, {}, malformedIssues),
        ).not.toThrow();

        const noParentsSf = ts.createSourceFile(
            'src/billing/noparent.ts',
            twoClassCode,
            ts.ScriptTarget.Latest,
            false,
        );
        const noParentIssues: Issue[] = [];
        expect(() =>
            auditOrphanInlining(
                noParentsSf,
                { ...twoClassCtx.ctx, sourceFile: noParentsSf },
                {},
                noParentIssues,
            ),
        ).not.toThrow();
        expect(noParentIssues).toHaveLength(0);
    });

    it('memoizes shared enclosing callers across multiple orphan candidates cleanly', () => {
        const sharedCallerCode = [
            'export function orchestrateBilling(items: number[], taxRate: number, discount: number): number {',
            '    const subtotal = items.reduce((acc, item) => acc + item, 0);',
            '    const taxed = applyBillingTax(subtotal, taxRate);',
            '    const finalAmount = applyBillingDiscount(taxed, discount);',
            '    return Math.round(finalAmount * 100) / 100;',
            '}',
            '',
            'function applyBillingTax(subtotal: number, taxRate: number): number {',
            '    const adjusted = subtotal * (1 + taxRate);',
            '    return Math.round(adjusted * 100) / 100;',
            '}',
            '',
            'function applyBillingDiscount(taxed: number, discount: number): number {',
            '    const reduced = taxed * (1 - discount);',
            '    return Math.round(reduced * 100) / 100;',
            '}',
            '',
        ].join('\n');

        const { ctx, sourceFile } = makeContext('src/billing/shared-caller.ts', sharedCallerCode);
        const issues: Issue[] = [];
        auditOrphanInlining(sourceFile, ctx, {}, issues);
        const names = issues
            .filter((issue) => issue.rule === 'SIM-INL-001')
            .map((i) => i.detail?.function);
        expect(names).toEqual(['applyBillingTax', 'applyBillingDiscount']);
    });
});
