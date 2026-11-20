/**
 * Unit tests for expanded zero-false-negative preflight bitmask rules and trigger catalog entries.
 */
import { describe, it, expect } from 'vitest';
import {
    evaluateFilePreflightMask,
    evaluateFilePreflightWithStats,
    isFileAnalyzerActive,
} from '../../../src/core/scanner/file-preflight-gate';
import { countLineStats } from '../../../src/utils/linestats';
import { ALL_ANALYZERS_MASK, AnalyzerBit } from '../../../src/core/constants/analyzer-bitmask';
import {
    CLIENT_EXPOSURE_TRIGGERS,
    DATA_ARCHITECTURE_TRIGGERS,
    defaultTriggerCatalog,
    FRONTEND_TRIGGERS,
    VSCODE_EXTENSION_TRIGGERS,
} from '../../../src/core/scanner/trigger-catalog';
import type { ScanConfig } from '../../../src/core/types';

function makeConfig(overrides: Partial<ScanConfig> = {}): ScanConfig {
    return {
        targetDir: 'src',
        ...overrides,
    } as ScanConfig;
}

describe('preflight-gate-expansion', () => {
    it('registers default trigger groups for newly gated analyzers', () => {
        expect(VSCODE_EXTENSION_TRIGGERS.length).toBeGreaterThan(0);
        expect(FRONTEND_TRIGGERS.length).toBeGreaterThan(0);
        expect(CLIENT_EXPOSURE_TRIGGERS.length).toBeGreaterThan(0);
        expect(DATA_ARCHITECTURE_TRIGGERS.length).toBeGreaterThan(0);

        expect(defaultTriggerCatalog.shouldExecuteAnalyzer('vscode-extension', 'vscode.window')).toBe(
            true,
        );
        expect(
            defaultTriggerCatalog.shouldExecuteAnalyzer('client-exposure', 'addEventListener("message"'),
        ).toBe(true);
        expect(defaultTriggerCatalog.shouldExecuteAnalyzer('data-architecture', 'JSON.stringify(x)')).toBe(
            true,
        );
    });

    it('gates test-modernity on test paths and embedded test zones while skipping plain source', () => {
        const plainCode = 'export function add(a: number, b: number): number { return a + b; }\n';
        const plainMask = evaluateFilePreflightMask(plainCode, 'src/core/math.ts');
        expect(isFileAnalyzerActive(plainMask, 'test-modernity')).toBe(false);

        const unitTestMask = evaluateFilePreflightMask(plainCode, 'tests/unit/math.test.ts');
        expect(isFileAnalyzerActive(unitTestMask, 'test-modernity')).toBe(true);

        const goTestMask = evaluateFilePreflightMask('package foo', 'pkg/foo_test.go');
        expect(isFileAnalyzerActive(goTestMask, 'test-modernity')).toBe(true);

        const pyTestMask = evaluateFilePreflightMask('def f(): pass', 'tests/test_helper.py');
        expect(isFileAnalyzerActive(pyTestMask, 'test-modernity')).toBe(true);

        const embeddedTsMask = evaluateFilePreflightMask(
            'export const ok = true;\ndescribe("inline", () => { it("works", () => {}); });\n',
            'src/runtime/inline-check.ts',
        );
        expect(isFileAnalyzerActive(embeddedTsMask, 'test-modernity')).toBe(true);
    });

    it('gates vscode-extension to non-exempt TS/JS files with extension, sync-fs, or webview UI triggers', () => {
        const plainTs = 'export function sum(items: number[]): number { return items.length; }\n';
        const skipMask = evaluateFilePreflightMask(plainTs, 'src/extension/helper.ts');
        expect(isFileAnalyzerActive(skipMask, 'vscode-extension')).toBe(false);

        const exemptTestMask = evaluateFilePreflightMask(
            'vscode.commands.registerCommand("x", () => {});',
            'tests/extension.test.ts',
        );
        expect(isFileAnalyzerActive(exemptTestMask, 'vscode-extension')).toBe(false);

        const apiMask = evaluateFilePreflightMask(
            'vscode.commands.registerCommand("ext.run", () => {});',
            'src/extension/commands.ts',
        );
        expect(isFileAnalyzerActive(apiMask, 'vscode-extension')).toBe(true);

        const fsSyncMask = evaluateFilePreflightMask(
            'const raw = fs.readFileSync(targetPath, "utf8");',
            'src/extension/loader.ts',
        );
        expect(isFileAnalyzerActive(fsSyncMask, 'vscode-extension')).toBe(true);

        const webviewHtmlMask = evaluateFilePreflightMask(
            'const view = "<div class=\\"panel\\">ok</div>";',
            'src/extension/webview.ts',
        );
        expect(isFileAnalyzerActive(webviewHtmlMask, 'vscode-extension')).toBe(true);
    });

    it('gates frontend on UI extensions, <template>, or DOM/React/Vue/CSS triggers in TS/JS', () => {
        const plainTs = 'export const VERSION = 1;\n';
        const skipMask = evaluateFilePreflightMask(plainTs, 'src/core/version.ts');
        expect(isFileAnalyzerActive(skipMask, 'frontend')).toBe(false);

        const tsxMask = evaluateFilePreflightMask('export const C = () => null;', 'src/ui/Button.tsx');
        expect(isFileAnalyzerActive(tsxMask, 'frontend')).toBe(true);

        const jsxOrCssInTsMask = evaluateFilePreflightMask(
            'export function render() { return "<div class=\\"card\\">hi</div>"; }',
            'src/ui/renderer.ts',
        );
        expect(isFileAnalyzerActive(jsxOrCssInTsMask, 'frontend')).toBe(true);

        const cssTransitionTsMask = evaluateFilePreflightMask(
            'export const css = ".btn { transition: width 0.2s; }";',
            'src/ui/styles.ts',
        );
        expect(isFileAnalyzerActive(cssTransitionTsMask, 'frontend')).toBe(true);

        const templateMask = evaluateFilePreflightMask(
            '<template><div>hi</div></template>',
            'src/ui/component.txt',
        );
        expect(isFileAnalyzerActive(templateMask, 'frontend')).toBe(true);
    });

    it('gates client-exposure by path exemption and storage/endpoint/UI exposure triggers', () => {
        const plainCode = 'export function compute(x: number): number { return x * 2; }\n';
        const skipMask = evaluateFilePreflightMask(plainCode, 'src/client/math.ts');
        expect(isFileAnalyzerActive(skipMask, 'client-exposure')).toBe(false);

        const exemptMask = evaluateFilePreflightMask(
            'window.addEventListener("message", (e) => run(e.data));',
            'tests/fixtures/auth.ts',
        );
        expect(isFileAnalyzerActive(exemptMask, 'client-exposure')).toBe(false);

        const listenerMask = evaluateFilePreflightMask(
            'window.addEventListener("message", (e) => applyAction(e.data));',
            'src/client/session.ts',
        );
        expect(isFileAnalyzerActive(listenerMask, 'client-exposure')).toBe(true);

        const flagMask = evaluateFilePreflightMask(
            'if (FEATURE_FLAGS.newBilling) { loadSecretModule(); }',
            'src/client/flags.ts',
        );
        expect(isFileAnalyzerActive(flagMask, 'client-exposure')).toBe(true);

        const endpointMask = evaluateFilePreflightMask(
            'const url = "/internal/metrics";',
            'src/client/routes.ts',
        );
        expect(isFileAnalyzerActive(endpointMask, 'client-exposure')).toBe(true);
    });

    it('gates gate-architecture strictly on gate, hook, CI workflow, scripts, and manifest paths', () => {
        const content = 'export const step = 1;\n';
        const skipMask = evaluateFilePreflightMask(content, 'src/core/scanner.ts');
        expect(isFileAnalyzerActive(skipMask, 'gate-architecture')).toBe(false);

        const workflowMask = evaluateFilePreflightMask('name: ci', '.github/workflows/ci.yml');
        expect(isFileAnalyzerActive(workflowMask, 'gate-architecture')).toBe(true);

        const hookMask = evaluateFilePreflightMask('#!/bin/sh', '.husky/pre-commit');
        expect(isFileAnalyzerActive(hookMask, 'gate-architecture')).toBe(true);

        const scriptMask = evaluateFilePreflightMask('#!/usr/bin/env bash', 'scripts/audit.sh');
        expect(isFileAnalyzerActive(scriptMask, 'gate-architecture')).toBe(true);

        const manifestMask = evaluateFilePreflightMask('{}', 'packages/app/package.json');
        expect(isFileAnalyzerActive(manifestMask, 'gate-architecture')).toBe(true);
    });

    it('gates data-architecture by tool-script exclusion and query/schema/serialization triggers', () => {
        const plainCode = 'export const add = (a: number, b: number) => a + b;\n';
        const skipMask = evaluateFilePreflightMask(plainCode, 'src/domain/calc.ts');
        expect(isFileAnalyzerActive(skipMask, 'data-architecture')).toBe(false);

        const scriptSkipMask = evaluateFilePreflightMask(
            'const row = JSON.parse(raw);',
            'scripts/migrate.ts',
        );
        expect(isFileAnalyzerActive(scriptSkipMask, 'data-architecture')).toBe(false);

        const jsonMask = evaluateFilePreflightMask(
            'export const load = (raw: string) => JSON.parse(raw);',
            'src/domain/store.ts',
        );
        expect(isFileAnalyzerActive(jsonMask, 'data-architecture')).toBe(true);

        const repoMask = evaluateFilePreflightMask(
            'export async function run(db: Db) { return db.query("SELECT 1"); }',
            'src/domain/repo.ts',
        );
        expect(isFileAnalyzerActive(repoMask, 'data-architecture')).toBe(true);
    });

    it('returns ALL_ANALYZERS_MASK and activates all gated analyzers when bypassPreflight is true', () => {
        const mask = evaluateFilePreflightMask('', 'src/empty.txt', makeConfig({ bypassPreflight: true }));
        expect(mask).toBe(ALL_ANALYZERS_MASK);
        expect((mask & AnalyzerBit.TEST_MODERNITY) !== 0).toBe(true);
        expect((mask & AnalyzerBit.VSCODE_EXTENSION) !== 0).toBe(true);
        expect((mask & AnalyzerBit.FRONTEND) !== 0).toBe(true);
        expect((mask & AnalyzerBit.CLIENT_EXPOSURE) !== 0).toBe(true);
        expect((mask & AnalyzerBit.GATE_ARCHITECTURE) !== 0).toBe(true);
        expect((mask & AnalyzerBit.DATA_ARCHITECTURE) !== 0).toBe(true);
    });

    it('returns fused mask and exact countLineStats parity from evaluateFilePreflightWithStats', () => {
        const samples = [
            '',
            'const x = 1;',
            'const a = 1;\r\n   \t  \r\n// token\r\n',
            'alpha\rbeta\n\u00A0\u3000\uFEFF\n\u2028\nz\n',
        ];
        for (const sample of samples) {
            const fused = evaluateFilePreflightWithStats(sample, 'src/domain/sample.ts');
            expect(fused.lineStats).toEqual(countLineStats(sample));
            expect(fused.mask).toBe(evaluateFilePreflightMask(sample, 'src/domain/sample.ts'));
        }
        const bypassed = evaluateFilePreflightWithStats(
            'line1\nline2\n',
            'src/domain/sample.ts',
            makeConfig({ bypassPreflight: true }),
        );
        expect(bypassed.mask).toBe(ALL_ANALYZERS_MASK);
        expect(bypassed.lineStats).toEqual({ lines: 3, nonBlankLines: 2 });
    });
});
