/**
 * Module: Unit Test — Unified Declarative Language Registry & Runtime Mask Wiring
 * File Path: tests/unit/core/language-registry.test.ts
 * Architecture Role: Verifies single-source LanguageRegistry parity against EXTENSION_ADAPTER_IDS,
 *   runtime language/mask registration, and clean teardown via unregister APIs.
 * Dependencies & Triggers: Consumes vitest, LanguageRegistry, adapters.ts, and source-mask.ts;
 *   triggered by `npx vitest run tests/unit/core/language-registry.test.ts`.
 * Responsibilities:
 *   1. Assert all 19 built-in extensions in EXTENSION_ADAPTER_IDS match defaultLanguageRegistry;
 *   2. Exercise registerLanguage + registerSourceMaskConfig for custom extensions (e.g. .zig);
 *   3. Exercise unregisterLanguage + unregisterSourceMaskConfig cleanup in afterEach.
 * Exit Semantics & Design Rationale: Deterministic unit suite with zero disk/network I/O and
 *   strict afterEach cleanup so global singletons never leak test registrations.
 */

import { afterEach, describe, expect, it } from 'vitest';
import {
    BUILTIN_LANGUAGE_SPECS,
    LanguageRegistry,
    defaultLanguageRegistry,
} from '../../../src/core/ast/language-registry';
import {
    EXTENSION_ADAPTER_IDS,
    adapterFor,
    hasAdapterFor,
    registerAdapter,
} from '../../../src/core/ast/adapters';
import type { LanguageAdapter, NormalizedAst } from '../../../src/core/ast/multilang';
import {
    getLanguageIdFromPath,
    getMaskedLinesOfPath,
    getMaskedSourceOfPath,
    maskPresetForLanguage,
    registerSourceMaskConfig,
    unregisterSourceMaskConfig,
} from '../../../src/core/policy/source-mask';

const EXPECTED_BUILTIN_EXTENSIONS: Readonly<Record<string, string>> = {
    '.ts': 'oxc',
    '.tsx': 'oxc',
    '.js': 'oxc',
    '.jsx': 'oxc',
    '.mjs': 'oxc',
    '.cjs': 'oxc',
    '.rs': 'rust',
    '.gd': 'gdscript',
    '.py': 'python',
    '.md': 'markdown',
    '.go': 'go',
    '.yml': 'yaml',
    '.yaml': 'yaml',
    '.sh': 'shell',
    '.bash': 'shell',
    '.zsh': 'shell',
    '.ps1': 'shell',
    '.psm1': 'shell',
    '.psd1': 'shell',
};

const registeredLanguages: string[] = [];
const registeredMasks: string[] = [];

afterEach(() => {
    while (registeredLanguages.length > 0) {
        const id = registeredLanguages.pop();
        if (id) defaultLanguageRegistry.unregisterLanguage(id);
    }
    while (registeredMasks.length > 0) {
        const id = registeredMasks.pop();
        if (id) unregisterSourceMaskConfig(id);
    }
});

describe('LanguageRegistry single source of truth', () => {
    it('derives all 19 built-in EXTENSION_ADAPTER_IDS entries from defaultLanguageRegistry', () => {
        const entries = Object.entries(EXTENSION_ADAPTER_IDS);
        expect(entries).toHaveLength(19);
        expect(EXTENSION_ADAPTER_IDS).toEqual(EXPECTED_BUILTIN_EXTENSIONS);

        for (const [ext, expectedAdapterId] of Object.entries(EXPECTED_BUILTIN_EXTENSIONS)) {
            expect(defaultLanguageRegistry.getAdapterIdForExtension(ext)).toBe(expectedAdapterId);
            expect(defaultLanguageRegistry.getAdapterIdForExtension(ext.toUpperCase())).toBe(
                expectedAdapterId,
            );
        }

        expect(defaultLanguageRegistry.listLanguages()).toHaveLength(BUILTIN_LANGUAGE_SPECS.length);
        expect(defaultLanguageRegistry.getExtensionsForLanguage('powershell')).toEqual([
            '.ps1',
            '.psm1',
            '.psd1',
        ]);
        expect(defaultLanguageRegistry.getMaskLanguageForExtension('.md')).toBeUndefined();
        expect(defaultLanguageRegistry.getMaskLanguageForExtension('.yml')).toBeUndefined();
        expect(defaultLanguageRegistry.getMaskLanguageForExtension('.ps1')).toBe('powershell');
    });

    it('normalizes extensions and rebuilds maps cleanly on update and unregister', () => {
        const registry = new LanguageRegistry([]);
        registry.registerLanguage({
            id: 'zig',
            adapterId: 'zig',
            extensions: ['ZIG', '.zir', '.zig'],
            maskLanguage: 'zig',
        });

        expect(registry.getExtensionsForLanguage('zig')).toEqual(['.zig', '.zir']);
        expect(registry.getAdapterIdForExtension('zig')).toBe('zig');
        expect(registry.getMaskLanguageForExtension('.ZIR')).toBe('zig');

        registry.registerLanguage({
            id: 'zig',
            adapterId: 'zig-v2',
            extensions: ['.zig'],
            maskLanguage: 'zig',
        });
        expect(registry.getAdapterIdForExtension('.zir')).toBeUndefined();
        expect(registry.getAdapterIdForExtension('.zig')).toBe('zig-v2');

        expect(registry.unregisterLanguage('zig')).toBe(true);
        expect(registry.unregisterLanguage('zig')).toBe(false);
        expect(registry.getLanguageByExtension('.zig')).toBeUndefined();
        expect(registry.buildExtensionAdapterMap()).toEqual({});
    });

    it('resolves runtime-registered language extensions in source-mask and adapters', () => {
        defaultLanguageRegistry.registerLanguage({
            id: 'zig',
            adapterId: 'zig',
            extensions: ['.zig'],
            maskLanguage: 'zig',
        });
        registeredLanguages.push('zig');

        registerSourceMaskConfig('zig', {
            lineComment: '//',
            quoteChars: '"',
        });
        registeredMasks.push('zig');

        expect(getLanguageIdFromPath('src/main.zig')).toBe('zig');
        expect(getLanguageIdFromPath('SRC\\MAIN.ZIG')).toBe('zig');
        expect(maskPresetForLanguage('zig')).toEqual({
            lineComment: '//',
            quoteChars: '"',
        });

        const sample = [
            'const msg = "hello // world"; // trailing comment',
            'pub fn main() void {}',
        ].join('\n');
        const masked = getMaskedLinesOfPath('main.zig', sample);
        expect(masked[0]).toHaveLength(sample.split('\n')[0].length);
        expect(masked[0]).toContain('const msg =');
        expect(masked[0]).toContain(';');
        expect(masked[0]).not.toContain('hello');
        expect(masked[0]).not.toContain('trailing comment');
        expect(masked[1]).toBe('pub fn main() void {}');

        const maskedView = getMaskedSourceOfPath('main.zig', sample);
        expect(maskedView.masked).toEqual(masked);

        const zigAdapter: LanguageAdapter = {
            id: 'zig',
            extensions: ['.zig'],
            parse: (content, filePath): NormalizedAst => ({
                filePath,
                language: 'zig',
                root: { kind: 'Program', start: { line: 1, col: 0 }, end: { line: 1, col: 0 }, children: [] },
                sourceText: content,
                diagnosticsCount: 0,
            }),
        };
        registerAdapter(zigAdapter);
        expect(hasAdapterFor('main.zig')).toBe(true);
        expect(adapterFor('main.zig').id).toBe('zig');
    });

    it('restores unmapped extension behavior after unregistering custom language and mask', () => {
        expect(getLanguageIdFromPath('main.zig')).toBeNull();
        expect(unregisterSourceMaskConfig('non-existent')).toBe(false);
    });
});
