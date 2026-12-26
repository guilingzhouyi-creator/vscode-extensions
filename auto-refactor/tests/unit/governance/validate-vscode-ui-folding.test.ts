/**
 * Module: Unit Tests — VS Code Extension UI Folding & Theme Hygiene
 * File Path: tests/unit/governance/validate-vscode-ui-folding.test.ts
 * Architecture Role: Verifies VSC-UI-001 (bounded collection density/folding), VSC-UI-002
 *   (VS Code theme CSS variables vs hardcoded monochrome colors), VSC-UI-004 (border jitter),
 *   and DIMENSION_RULES scoring mappings.
 * Dependencies & Triggers: Imports VscodeExtensionAnalyzer, DIMENSION_RULES, and dimension
 *   literals; executed under vitest.
 * Responsibilities:
 *   1. Assert VSC-UI-001 fires on unbounded `.map()` and passes with `.slice()` or folding.
 *   2. Assert VSC-UI-002 flags hardcoded colors and passes with `var(--vscode-*)`.
 *   3. Assert VSC-UI-004 flags border-width mutations and maps all three rules to dimensions.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic unit tests.
 */

import { describe, expect, it } from 'vitest';
import { VscodeExtensionAnalyzer } from '../../../src/analyzers/vscode-extension';
import {
    DIMENSION_ARCHITECTURE_CONSISTENCY,
    DIMENSION_PERFORMANCE_EFFICIENCY,
} from '../../../src/core/scoring/dimension-literals';
import { DIMENSION_RULES } from '../../../src/core/scoring/dimension-rule-table';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

function analyzeUi(filePath: string, content: string): Issue[] {
    const analyzer = new VscodeExtensionAnalyzer();
    const ctx = {
        filePath,
        content,
        config: { analyzers: {} },
        options: {},
    } as unknown as AnalyzerContext;
    return analyzer.analyze(undefined, ctx);
}

describe('VS Code Extension UI Folding & Theme Hygiene', () => {
    it('flags unbounded collection mapping (VSC-UI-001) and accepts .slice() or folding controls', () => {
        const unboundedIssues = analyzeUi(
            'src/ui/session-view.ts',
            `export function renderSessionTable(sessions: any[]): string {\n    return \`<table><tbody>\${sessions.map(s => \`<tr><td>\${s.name}</td></tr>\`).join('')}</tbody></table>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-001');
        expect(unboundedIssues).toHaveLength(1);
        expect(unboundedIssues[0].severity).toBe('warning');
        expect(unboundedIssues[0].message).toContain('lacks bounded density or folding controls');

        const slicedIssues = analyzeUi(
            'src/ui/session-view.ts',
            `export function renderSessionTable(sessions: any[]): string {\n    const visibleSessions = sessions.slice(0, 5);\n    return \`<table><tbody>\${visibleSessions.map(s => \`<tr><td>\${s.name}</td></tr>\`).join('')}</tbody></table>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-001');
        expect(slicedIssues).toHaveLength(0);

        const foldedIssues = analyzeUi(
            'src/ui/session-view.ts',
            `export function renderSessionTable(sessions: any[], isExpanded: boolean): string {\n    const list = isExpanded ? sessions : sessions.slice(0, 5);\n    return \`<div>\${list.map(s => \`<div class="session-item">\${s.name}</div>\`).join('')}</div>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-001');
        expect(foldedIssues).toHaveLength(0);
    });

    it('flags hardcoded theme colors (VSC-UI-002) and border jitter (VSC-UI-004) with clean passes', () => {
        const colorIssues = analyzeUi(
            'src/ui/panel.ts',
            `export function getWebviewHtml(): string {\n    return \`<div style="color: #000000; background: #ffffff;"><p style="color: black;">Active</p><svg fill="#fff" stroke="black"></svg></div>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-002');
        expect(colorIssues.length).toBeGreaterThanOrEqual(1);
        expect(colorIssues[0].severity).toBe('error');

        const themeIssues = analyzeUi(
            'src/ui/panel.ts',
            `export function getWebviewHtml(): string {\n    return \`<div style="color: var(--vscode-editor-foreground); background: var(--vscode-editor-background);"><p style="color: var(--vscode-descriptionForeground);">Active</p></div>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-002');
        expect(themeIssues).toHaveLength(0);

        const jitterIssues = analyzeUi(
            'src/ui/button.ts',
            `export function getStyles(): string {\n    return \`<style>\n        .button:hover { border: 1px solid var(--vscode-focusBorder); }\n        .input:focus { border-width: 2px; }\n    </style>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-004');
        expect(jitterIssues).toHaveLength(2);
        expect(jitterIssues[0].severity).toBe('warning');
        expect(jitterIssues[0].message).toContain('border width triggering layout jitter');

        const cleanBorderIssues = analyzeUi(
            'src/ui/button.ts',
            `export function getStyles(): string {\n    return \`<style>\n        .button:hover { box-shadow: inset 0 0 0 1px var(--vscode-focusBorder); }\n        .input:focus { border-color: var(--vscode-focusBorder); }\n    </style>\`;\n}\n`,
        ).filter((i) => i.rule === 'VSC-UI-004');
        expect(cleanBorderIssues).toHaveLength(0);
    });

    it('maps VSC-UI-001, VSC-UI-002, and VSC-UI-004 to their expected quality dimensions', () => {
        const probeCases: Array<[string, 'warning' | 'error', string, string]> = [
            [
                'VSC-UI-001',
                'warning',
                'Webview collection list rendering lacks bounded density or folding controls.',
                DIMENSION_PERFORMANCE_EFFICIENCY,
            ],
            [
                'VSC-UI-002',
                'error',
                'Webview UI contains hardcoded color #000000 instead of theme CSS variables.',
                DIMENSION_ARCHITECTURE_CONSISTENCY,
            ],
            [
                'VSC-UI-004',
                'warning',
                'Webview interactive state style changes must not dynamically modify border width triggering layout jitter.',
                DIMENSION_PERFORMANCE_EFFICIENCY,
            ],
        ];

        for (const [rule, severity, message, expectedDim] of probeCases) {
            const candidate: Issue = {
                id: `vscode-extension:${rule}:file.ts:1`,
                analyzer: 'vscode-extension',
                rule,
                severity,
                message,
                location: {
                    file: 'file.ts',
                    start: { line: 1, column: 1 },
                    end: { line: 1, column: 1 },
                },
                detail: {},
            };
            const matchedRule = DIMENSION_RULES.find(
                (entry) => entry.analyzer === candidate.analyzer && entry.covers(candidate),
            );
            expect(matchedRule).toBeDefined();
            expect(matchedRule?.dimension).toBe(expectedDim);
        }
    });
});
