import { afterEach, describe, expect, it } from 'vitest';
import {
    defaultPluginPackRegistry,
    registerPluginPack,
    unregisterPluginPack,
    type AnalyzerDescriptor,
    type PluginPack,
} from '../../../src/api';
import { resolveAnalyzers } from '../../../src/core/analyzer-registry';
import { resolveConfig } from '../../../src/core/config/config';
import { defaultTriggerCatalog } from '../../../src/core/scanner/trigger-catalog';
import { adapterFor } from '../../../src/core/ast/adapters';
import { defaultLanguageRegistry } from '../../../src/core/ast/language-registry';
import { NodeKind, type LanguageAdapter } from '../../../src/core/ast/multilang';
import type { Analyzer, AnalyzerContext, Issue } from '../../../src/core/types';

function makeAdapter(id = 'test-ts-adapter', extensions = ['.ts']): LanguageAdapter {
    return {
        id,
        extensions,
        parse: () => ({ root: { kind: NodeKind.SourceFile } }),
        root: (ast) => ast.root,
        children: (node) => node.children ?? [],
    };
}

function makeCustomAnalyzer(id: string, capturedOptions: Record<string, unknown>[]): Analyzer {
    return {
        name: id,
        version: 1,
        analyze(_sourceFile, ctx: AnalyzerContext): Issue[] {
            capturedOptions.push({ ...ctx.options });
            if (!ctx.content.includes('TRIGGER_TOKEN')) return [];
            const pos = { line: 1, column: 1 };
            return [
                {
                    id: `${id}:CUSTOM-001:${ctx.filePath}:1`,
                    analyzer: id,
                    rule: 'CUSTOM-001',
                    severity: 'warning',
                    message: 'Custom pack finding',
                    location: { file: ctx.filePath, start: pos, end: pos },
                    detail: { limit: ctx.options.customLimit },
                },
            ];
        },
    };
}

function makeDesc(
    id: string,
    extra: Partial<AnalyzerDescriptor> = {},
    captured: Record<string, unknown>[] = [],
): AnalyzerDescriptor {
    return {
        id,
        stage: extra.stage ?? 1,
        factory: extra.factory ?? (() => makeCustomAnalyzer(id, captured)),
        ...extra,
    };
}

describe('PluginPackRegistry and declarative analyzer resolution', () => {
    afterEach(() => {
        defaultPluginPackRegistry.clear();
    });

    it('registers pack, orders topologically after hygiene, merges options, and executes', () => {
        const captured: Record<string, unknown>[] = [];
        const analyzerId = 'pack-domain-guard';
        const pack: PluginPack = {
            id: 'domain-pack',
            version: '1.0.0',
            analyzers: [
                makeDesc(
                    analyzerId,
                    {
                        stage: 3,
                        dependsOn: ['hygiene'],
                        triggers: ['TRIGGER_TOKEN'],
                        defaultOptions: { customLimit: 5, packFlag: true },
                    },
                    captured,
                ),
            ],
        };

        const receipt = registerPluginPack(pack);
        expect(receipt).toEqual({
            packId: 'domain-pack',
            analyzerIds: [analyzerId],
            adapterIds: [],
        });
        expect(defaultPluginPackRegistry.hasPack('domain-pack')).toBe(true);
        expect(defaultPluginPackRegistry.listPacks()).toHaveLength(1);
        expect(defaultPluginPackRegistry.getAnalyzerDescriptor(analyzerId)?.stage).toBe(3);

        const baseConfig = resolveConfig({ root: process.cwd() });
        const config = {
            ...baseConfig,
            thresholds: { ...baseConfig.thresholds, maxFileLines: 999 },
            analyzers: {
                [analyzerId]: { enabled: true, options: { customLimit: 12 } },
                hygiene: { enabled: true },
            },
        };

        const plan = resolveAnalyzers(config, config.baseDir);
        const names = plan.map((entry) => entry.name);
        const hygieneIndex = names.indexOf('hygiene');
        const customIndex = names.indexOf(analyzerId);
        expect(hygieneIndex).toBeGreaterThanOrEqual(0);
        expect(customIndex).toBeGreaterThan(hygieneIndex);

        const resolvedCustom = plan[customIndex];
        expect(resolvedCustom.options).toMatchObject({
            maxFileLines: 999,
            packFlag: true,
            customLimit: 12,
        });

        const issues = resolvedCustom.instance.analyze(undefined, {
            filePath: 'src/sample.ts',
            content: 'const marker = "TRIGGER_TOKEN";',
            root: { kind: NodeKind.SourceFile },
            adapter: makeAdapter(),
            config,
            options: resolvedCustom.options,
        });
        expect(issues).toHaveLength(1);
        expect(issues[0].analyzer).toBe(analyzerId);
        expect(issues[0].detail.limit).toBe(12);
        expect(captured).toHaveLength(1);
    });

    it('auto-resolves default-enabled pack analyzers and respects defaultEnabled: false', () => {
        registerPluginPack({
            id: 'defaults-pack',
            version: '0.1.0',
            analyzers: [
                makeDesc('pack-auto-on', { stage: 1 }),
                makeDesc('pack-opt-in', { stage: 2, defaultEnabled: false }),
            ],
        });

        const baseConfig = resolveConfig({ root: process.cwd() });
        const defaultNames = resolveAnalyzers(
            { ...baseConfig, analyzers: { hygiene: { enabled: true } } },
            baseConfig.baseDir,
        ).map((entry) => entry.name);
        expect(defaultNames).toContain('pack-auto-on');
        expect(defaultNames).not.toContain('pack-opt-in');

        const overriddenNames = resolveAnalyzers(
            {
                ...baseConfig,
                analyzers: {
                    hygiene: { enabled: true },
                    'pack-auto-on': { enabled: false },
                    'pack-opt-in': { enabled: true },
                },
            },
            baseConfig.baseDir,
        ).map((entry) => entry.name);
        expect(overriddenNames).not.toContain('pack-auto-on');
        expect(overriddenNames).toContain('pack-opt-in');

        const selected = resolveConfig({ root: process.cwd(), analyzers: ['pack-opt-in'] });
        expect(resolveAnalyzers(selected, selected.baseDir).map(({ name }) => name)).toEqual([
            'pack-opt-in',
        ]);
    });

    it('registers and unregisters triggers in defaultTriggerCatalog and language adapters', () => {
        const customAdapter = makeAdapter('custom-dsl-adapter', ['.cdsl']);
        const receipt = registerPluginPack({
            id: 'trigger-pack',
            version: '1.2.3',
            analyzers: [makeDesc('pack-trigger-check', { stage: 0, triggers: ['DSL_MAGIC'] })],
            languageAdapters: [customAdapter],
        });

        expect(receipt.adapterIds).toEqual(['custom-dsl-adapter']);
        defaultLanguageRegistry.registerLanguage({
            id: customAdapter.id,
            adapterId: customAdapter.id,
            extensions: customAdapter.extensions,
        });
        try {
            expect(adapterFor('demo.cdsl')).toBe(customAdapter);
        } finally {
            defaultLanguageRegistry.unregisterLanguage(customAdapter.id);
        }
        expect(defaultTriggerCatalog.hasTriggers('pack-trigger-check')).toBe(true);
        expect(defaultTriggerCatalog.shouldExecuteAnalyzer('pack-trigger-check', 'plain')).toBe(
            false,
        );
        expect(defaultTriggerCatalog.shouldExecuteAnalyzer('pack-trigger-check', 'DSL_MAGIC')).toBe(
            true,
        );

        expect(unregisterPluginPack('trigger-pack')).toBe(true);
        expect(unregisterPluginPack('trigger-pack')).toBe(false);
        expect(defaultPluginPackRegistry.hasPack('trigger-pack')).toBe(false);
        expect(
            defaultPluginPackRegistry.getAnalyzerDescriptor('pack-trigger-check'),
        ).toBeUndefined();
        expect(defaultTriggerCatalog.hasTriggers('pack-trigger-check')).toBe(false);
        expect(defaultTriggerCatalog.shouldExecuteAnalyzer('pack-trigger-check', 'plain')).toBe(
            true,
        );
    });

    it('rejects duplicate pack IDs and invalid descriptors fail-closed without partial mutation', () => {
        registerPluginPack({
            id: 'unique-pack',
            version: '1.0.0',
            analyzers: [makeDesc('unique-analyzer', { stage: 0, triggers: ['UNIQUE_SIG'] })],
        });

        expect(() => registerPluginPack({ id: 'unique-pack', version: '2.0.0' })).toThrow(
            /already registered/i,
        );
        expect(() =>
            registerPluginPack({
                id: 'conflicting-pack',
                version: '1.0.0',
                analyzers: [
                    makeDesc('brand-new-analyzer', { stage: 1, triggers: ['SHOULD_NOT_LEAK'] }),
                    makeDesc('unique-analyzer', { stage: 1 }),
                ],
            }),
        ).toThrow(/conflicts/i);

        expect(defaultPluginPackRegistry.hasPack('conflicting-pack')).toBe(false);
        expect(
            defaultPluginPackRegistry.getAnalyzerDescriptor('brand-new-analyzer'),
        ).toBeUndefined();
        expect(defaultTriggerCatalog.hasTriggers('brand-new-analyzer')).toBe(false);
        expect(() => registerPluginPack({ id: '', version: '1.0.0' })).toThrow(
            /non-empty string id/i,
        );
        expect(() =>
            registerPluginPack({
                id: 'bad-factory-pack',
                version: '1.0.0',
                analyzers: [
                    makeDesc('broken-analyzer', { factory: 'bad' as unknown as () => Analyzer }),
                ],
            }),
        ).toThrow(/callable factory/i);
    });
});
