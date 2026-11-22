/**
 * Module: Unit Test — Domain Adapters Guard
 * File Path: tests/unit/analyzers/validate-domain-adapters.test.ts
 * Architecture Role: Verifies the behavior of domain adapters built on generalized patterns:
 *   VscodeExtensionAnalyzer (VSC-MEM/PERF/I18N) and GdscriptGameAnalyzer (GDM-PRF/POL/SIG/ISO).
 * Dependencies & Triggers: Consumes vitest, VscodeExtensionAnalyzer, GdscriptGameAnalyzer,
 *   and resolveConfig; executed via `vitest run` or `test-parallel` filter `validate-domain-adapters`.
 * Responsibilities:
 *   1. Validate VS Code extension rules and contract enforcement;
 *   2. Validate Godot GDScript game rules and contract enforcement;
 *   3. Enforce path exemptions and default-off behavior.
 * Exit Semantics & Design Rationale: Pure in-memory analyzer unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { GdscriptGameAnalyzer } from '../../../src/analyzers/gdscript-game';
import { VscodeExtensionAnalyzer } from '../../../src/analyzers/vscode-extension';
import { GDScriptAdapter } from '../../../src/core/ast/gdscript-adapter';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { getDefaultConfig, resolveConfig } from '../../../src/core/config/config';
import type { AnalyzerContext } from '../../../src/core/types';

function createTsContext(filePath: string, content: string): AnalyzerContext {
    const adapter = new OxcAdapter();
    return {
        filePath,
        content,
        adapter,
        root: adapter.parse(content, filePath).root,
        config: getDefaultConfig(process.cwd()),
        options: {},
    };
}

function createGdContext(filePath: string, content: string): AnalyzerContext {
    const adapter = new GDScriptAdapter();
    return {
        filePath,
        content,
        adapter,
        root: adapter.parse(content, filePath).root,
        config: getDefaultConfig(process.cwd()),
        options: {},
    };
}

describe('Domain Adapters Guard (VS Code Extension & GDScript Game)', () => {
    it('flags VSC-MEM-001, VSC-PERF-001, and VSC-I18N-001 while silencing compliant extensions', () => {
        const analyzer = new VscodeExtensionAnalyzer();

        const nonCompliantContent = [
            'import * as vscode from "vscode";',
            'import * as fs from "fs";',
            'export function activate(context: vscode.ExtensionContext) {',
            '    vscode.commands.registerCommand("myExt.sayHello", () => {',
            '        vscode.window.showInformationMessage("Hello World from Extension!");',
            '    });',
            '    const config = fs.readFileSync("/path/to/config.json", "utf-8");',
            '}',
        ].join('\n');

        const issues = analyzer.analyze(
            undefined,
            createTsContext('src/extension.ts', nonCompliantContent),
        );
        const ruleIds = issues.map((issue) => issue.rule);
        expect(ruleIds).toContain('VSC-MEM-001');
        expect(ruleIds).toContain('VSC-PERF-001');
        expect(ruleIds).toContain('VSC-I18N-001');

        const compliantContent = [
            'import * as vscode from "vscode";',
            'import * as fs from "fs/promises";',
            'export function activate(context: vscode.ExtensionContext) {',
            '    context.subscriptions.push(',
            '        vscode.commands.registerCommand("myExt.sayHello", () => {',
            '            vscode.window.showInformationMessage(vscode.l10n.t("Hello World from Extension!"));',
            '        })',
            '    );',
            '    fs.readFile("/path/to/config.json", "utf-8");',
            '}',
        ].join('\n');

        const compliantIssues = analyzer.analyze(
            undefined,
            createTsContext('src/extension.ts', compliantContent),
        );
        expect(compliantIssues).toHaveLength(0);
    });

    it('flags GDM-PRF-001, GDM-POL-001, GDM-SIG-001, and GDM-ISO-001 while silencing compliant domains', () => {
        const analyzer = new GdscriptGameAnalyzer();

        const nonCompliantContent = [
            '# @domain combat logic',
            'extends RefCounted',
            'func initialize_view():',
            '    var view = EventBus.get_view()',
            '    var node = get_node("Sprite")',
            'func _process(delta):',
            '    for i in range(100):',
            '        var bullet = Bullet.new()',
            '        var clone = bullet.duplicate(true)',
            'func setup_signals():',
            '    sig_a.connect(_on_a)',
            '    sig_b.connect(_on_b)',
            '    sig_c.connect(_on_c)',
            'func acquire():',
            '    return {}',
        ].join('\n');

        const issues = analyzer.analyze(
            undefined,
            createGdContext('src/domain/combat_pool.gd', nonCompliantContent),
        );
        const ruleIds = issues.map((issue) => issue.rule);
        expect(ruleIds).toContain('GDM-PRF-001');
        expect(ruleIds).toContain('GDM-POL-001');
        expect(ruleIds).toContain('GDM-SIG-001');
        expect(ruleIds).toContain('GDM-ISO-001');

        const compliantContent = [
            '# @domain pure combat calculator',
            'extends RefCounted',
            'func calculate_damage(base: int, armor: int) -> int:',
            '    return maxi(1, base - armor)',
        ].join('\n');

        const compliantIssues = analyzer.analyze(
            undefined,
            createGdContext('src/domain/damage_calculator.gd', compliantContent),
        );
        expect(compliantIssues).toHaveLength(0);
    });

    it('keeps domain adapters disabled by default in generic resolveConfig', () => {
        const config = resolveConfig({});
        expect(config.analyzers['vscode-extension']?.enabled).toBe(false);
        expect(config.analyzers['gdscript-game']?.enabled).toBe(false);
    });
});
