/**
 * Module: Unit Test — Cross-Framework Lifecycle & Guard Rules
 * File Path: tests/unit/analyzers/framework-lifecycle-guards.test.ts
 * Architecture Role: Verifies TSM-DISP-001 (VS Code Disposable leak guard),
 *   GDM-POOL-002 (Godot object pool lifecycle contract), and CMT-WID-001 URL elastic exemption.
 * Dependencies & Triggers: Consumes vitest, TsModernAnalyzer, GdscriptModernAnalyzer,
 *   and CommentAnalyzer; executed via `vitest run` or `test-parallel`.
 * Responsibilities: Exercise positive and negative fixtures for framework lifecycle guards.
 * Exit Semantics & Design Rationale: Pure in-memory analyzer unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { CommentAnalyzer } from '../../../src/analyzers/comments';
import { GdscriptModernAnalyzer } from '../../../src/analyzers/gdscript-modern';
import { TsModernAnalyzer } from '../../../src/analyzers/ts-modern';
import type { AnalyzerContext } from '../../../src/core/types';

/**
 * Construct an AnalyzerContext for unit-testing analyzer lifecycle guards.
 *
 * @param filePath - Virtual relative file path for language/rule selection.
 * @param content - Source code text under analysis.
 * @param options - Optional analyzer-level options.
 * @param config - Optional scan config overrides.
 * @returns Context satisfying analyzer runtime contracts.
 */
function createAnalyzerContext(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
    config: Record<string, unknown> = {},
): AnalyzerContext {
    return {
        filePath,
        content,
        options,
        config,
    } as unknown as AnalyzerContext;
}

describe('Framework Lifecycle Guards & Elastic Exemptions', () => {
    it('flags untracked VS Code disposables while permitting subscriptions.push (TSM-DISP-001)', () => {
        const analyzer = new TsModernAnalyzer();

        const badCode = `
import * as vscode from 'vscode';
export function activate(context: vscode.ExtensionContext) {
    vscode.window.onDidChangeActiveTextEditor((editor) => {
        console.log('active editor changed');
    });
}
`;
        const badIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/extension.ts', badCode),
        );
        expect(badIssues.find((issue) => issue.rule === 'TSM-DISP-001')).toBeDefined();

        const goodCode = `
import * as vscode from 'vscode';
export function activate(context: vscode.ExtensionContext) {
    context.subscriptions.push(
        vscode.window.onDidChangeActiveTextEditor((editor) => {
            console.log('active editor changed');
        })
    );
}
`;
        const goodIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/extension.ts', goodCode),
        );
        expect(goodIssues.find((issue) => issue.rule === 'TSM-DISP-001')).toBeUndefined();
    });

    it('enforces super.reset_state() in Godot object pool subclasses (GDM-POOL-002)', () => {
        const analyzer = new GdscriptModernAnalyzer();

        const badCode = `
class_name CombatProjectile
extends ProjectileEntity

var speed: float = 100.0

func reset_state() -> void:
    speed = 0.0
`;
        const badIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('combat_projectile.gd', badCode),
        );
        expect(badIssues.find((issue) => issue.rule === 'GDM-POOL-002')).toBeDefined();

        const goodCode = `
class_name CombatProjectile
extends ProjectileEntity

var speed: float = 100.0

func reset_state() -> void:
    super.reset_state()
    speed = 0.0
`;
        const goodIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('combat_projectile.gd', goodCode),
        );
        expect(goodIssues.find((issue) => issue.rule === 'GDM-POOL-002')).toBeUndefined();
    });

    it('flags overwide prose comments while exempting documentation URLs (CMT-WID-001)', () => {
        const analyzer = new CommentAnalyzer();

        const overwideProse = '// ' + 'A'.repeat(120);
        const proseIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext(
                'src/test.ts',
                overwideProse,
                { level: 'standard' },
                { commentLevel: 'standard' },
            ),
        );
        expect(proseIssues.find((issue) => issue.rule === 'CMT-WID-001')).toBeDefined();

        const overwideUrl =
            '// Reference documentation: https://github.com/rust-random/rand/blob/master/rand_core/src/le.rs#L123-L456';
        const urlIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext(
                'src/test.ts',
                overwideUrl,
                { level: 'standard' },
                { commentLevel: 'standard' },
            ),
        );
        expect(urlIssues.find((issue) => issue.rule === 'CMT-WID-001')).toBeUndefined();
    });
});
