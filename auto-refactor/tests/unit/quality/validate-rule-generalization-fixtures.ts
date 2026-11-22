/**
 * Module: Unit Test Fixtures — Rule Generalization & Knowledge Pipeline
 * File Path: tests/unit/quality/validate-rule-generalization-fixtures.ts
 * Architecture Role: Shared multi-language source fixtures and minimal AnalyzerContext
 *   helpers for verifying HYG-WRAP-001/002, GOV-EXC-003, ARCH-DISP-001, ARCH-DSP-002,
 *   ARCH-DEC-002, and ARCH-TMP-001 outside *.test.ts files.
 * Dependencies & Triggers: Consumed by validate-rule-generalization.test.ts and
 *   validate-rule-generalization-pipeline.test.ts; imports AnalyzerContext type only.
 * Responsibilities: Provide deterministic TypeScript, Python, Rust, Go, and GDScript code
 *   snippets without duplicating boilerplate across test files.
 * Exit Semantics & Design Rationale: Pure constant exports and side-effect-free context builders.
 */

import type { AnalyzerContext } from '../../../src/core/types';

export function buildEvolutionCtx(
    content: string,
    filePath: string,
    options: Record<string, unknown> = {},
): AnalyzerContext {
    return { content, filePath, options } as unknown as AnalyzerContext;
}

export const TS_WRAP_BAD = [
    'function forwardQuery(id: string, count: number): Result {',
    '    return this.target.fetchData(id, count);',
    '}',
].join('\n');

export const TS_WRAP_GOOD = [
    'function forwardQuery(id: string, count: number): Result {',
    '    if (count <= 0) throw new Error("Invalid count");',
    '    return this.target.fetchData(id, count);',
    '}',
].join('\n');

export const TS_WRAP_DEPRECATED = [
    '/** @deprecated Use target.fetchData directly */',
    'function forwardQuery(id: string, count: number): Result {',
    '    return this.target.fetchData(id, count);',
    '}',
].join('\n');

export const PY_WRAP_BAD = [
    'def get_user(user_id, mode):',
    '    return self.client.get_user(user_id, mode)',
].join('\n');

export const PY_WRAP_GOOD = [
    'def get_user(user_id, mode):',
    '    logger.info("Fetching user %s", user_id)',
    '    return self.client.get_user(user_id, mode)',
].join('\n');

export const RS_WRAP_BAD = [
    'fn dispatch(id: u64, code: u32) -> Result {',
    '    self.inner.dispatch(id, code)',
    '}',
].join('\n');

export const RS_WRAP_GOOD = [
    '/// @override inner.dispatch delegation',
    'fn dispatch(id: u64, code: u32) -> Result {',
    '    self.inner.dispatch(id, code)',
    '}',
].join('\n');

export const GO_WRAP_BAD = [
    'func forwardQuery(id string, count int) Result {',
    '    return target.fetchData(id, count)',
    '}',
].join('\n');

export const GO_WRAP_GOOD = [
    '// interface implementation proxy',
    'func forwardQuery(id string, count int) Result {',
    '    return target.fetchData(id, count)',
    '}',
].join('\n');

export const TS_ZERO_ARG_DELEGATION_BAD = [
    'class ServiceWorker {',
    '    show(): void {',
    '        this.refresh();',
    '    }',
    '    process(): void {',
    '        this._inner.process();',
    '    }',
    '}',
].join('\n');

export const TS_ZERO_ARG_DELEGATION_GOOD = `
class SafeWorker {
    show(): void {
        if (!this.active) return;
        this.refresh();
    }
    transform(val: number): number {
        return this.calculator.compute(val * 2);
    }
    /** @override */
    render(): void {
        this.baseRender();
    }
}
`;

export const PY_ZERO_ARG_DELEGATION_BAD = `
def refresh(self):
    self._inner.refresh()
`;

export const GD_ZERO_ARG_DELEGATION_BAD = `
func refresh() -> void:
    _inner.refresh()
`;

export const MONOLITHIC_SWITCH_SOURCE = `
function dispatch(action: string, payload: unknown) {
    switch (action) {
        case 'A': handleA(payload); break;
        case 'B': handleB(payload); break;
        case 'C': handleC(payload); break;
        case 'D': handleD(payload); break;
        case 'E': handleE(payload); break;
        case 'F': handleF(payload); break;
        case 'G': handleG(payload); break;
        case 'H': handleH(payload); break;
        case 'I': handleI(payload); break;
        default: break;
    }
}
`;

export const TABLE_DISPATCH_SOURCE = `
const TABLE: Record<string, (p: unknown) => void> = {
    A: handleA,
    B: handleB,
};
function dispatch(action: string, payload: unknown) {
    TABLE[action]?.(payload);
}
`;

export function buildMonolithicTemplateSource(cardCount: number): string {
    const lines = ['function renderDashboard(data: unknown): string {'];
    lines.push('    let html = \'<div class="dashboard-container">\';');
    for (let i = 1; i <= cardCount; i++) {
        lines.push(
            `    html += '<section class="card-${i}"><span>Metric ${i}</span>` +
                `<table><tr><td>${i}</td></tr></table></section>';`,
        );
    }
    lines.push("    html += '</div>';");
    lines.push('    return html;');
    lines.push('}');
    return lines.join('\n');
}
