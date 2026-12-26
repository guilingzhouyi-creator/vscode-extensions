/**
 * Module: Unit Test — Fast-Path Lazy Projection Registry Integrity
 * File Path: tests/unit/fast-path-analyzers.test.ts
 * Architecture Role: Regression guard ensuring FAST_PATH_ANALYZERS contains strictly active
 *   built-in streaming analyzers supporting NodeProjector without stale or phantom IDs.
 * Dependencies & Triggers: Consumes FAST_PATH_ANALYZERS, tryCreateProjector, BUILTIN_ANALYZERS,
 *   and OxcAdapter; executes in Vitest unit runs.
 * Responsibilities: Assert zero phantom analyzer IDs, complete alignment with active built-ins,
 *   and fast-path hit on default analyzer sets (plus fallback for legacy/custom analyzers).
 * Exit Semantics & Design Rationale: Fails immediately if phantom analyzer IDs reappear or default
 *   configs miss lazy projection.
 */
import { describe, expect, it, vi } from 'vitest';
import {
    FAST_PATH_ANALYZERS,
    getPolicyFromAnalyzers,
    tryCreateProjector,
} from '../../src/core/ast/traverse';
import { BUILTIN_ANALYZERS } from '../../src/core/constants/rule-codes';
import { BUILTIN_FACTORIES } from '../../src/core/analyzer-registry';
import { OxcAdapter } from '../../src/core/ast/oxc-adapter';
import { registerAdapter } from '../../src/core/ast/adapters';
import { getDefaultConfig } from '../../src/core/config/config';
import { runFileAnalyzers } from '../../src/core/scanner/analyzer-runner';
import { runBatchPhase } from '../../src/core/scanner/batch-analyzer-runner';
import type { AnalyzerContext, Issue } from '../../src/core/types';

const PHANTOM_LEGACY_IDS = [
    'type-safety',
    'error-handling',
    'api-contracts',
    'test-quality',
    'security-pack',
    'i18n',
    'css-hygiene',
    'accessibility',
    'telemetry-observability',
    'domain-ddd',
    'nodejs-runtime',
    'react-ui',
    'python-pack',
    'rust-pack',
    'go-pack',
    'java-pack',
    'cpp-pack',
] as const;

describe('FAST_PATH_ANALYZERS active registry synchronization', () => {
    it('excludes all 17 phantom analyzer identifiers and matches active built-ins', () => {
        for (const phantomId of PHANTOM_LEGACY_IDS) {
            expect(FAST_PATH_ANALYZERS.has(phantomId)).toBe(false);
        }

        const expectedActive = new Set<string>(BUILTIN_ANALYZERS);
        expect(FAST_PATH_ANALYZERS.size).toBe(expectedActive.size);
        for (const id of expectedActive) {
            expect(FAST_PATH_ANALYZERS.has(id)).toBe(true);
            const instance = BUILTIN_FACTORIES[id]();
            const hooks = instance as { visit?: unknown; finalize?: unknown };
            expect(typeof hooks.visit === 'function' || typeof hooks.finalize === 'function').toBe(
                true,
            );
        }
    });

    it('hits lazy NodeProjector on default scan plans while still bypassing legacy analyzers', () => {
        const defaultConfig = getDefaultConfig();
        const enabledNames = Object.entries(defaultConfig.analyzers)
            .filter(([, decl]) => decl && decl.enabled !== false)
            .map(([name]) => name);

        const adapter = new OxcAdapter();
        const sampleCode = 'export function add(a: number, b: number): number { return a + b; }\n';
        const projector = tryCreateProjector(adapter, sampleCode, 'src/sample.ts', enabledNames, 0);
        expect(projector).not.toBeNull();

        const fallbackForLegacy = tryCreateProjector(
            adapter,
            sampleCode,
            'src/sample.ts',
            enabledNames,
            1,
        );
        expect(fallbackForLegacy).toBeNull();
    });

    it('derives demand-driven ProjectionPolicy and forwards needSymbols via tryCreateProjector', () => {
        const basePolicy = { needComplexity: false, needLiterals: false, needNames: false, needPositions: false };
        expect(getPolicyFromAnalyzers(['hygiene'], false)).toEqual({ ...basePolicy, needSymbols: false });
        expect(getPolicyFromAnalyzers(['hygiene'])).toEqual({ ...basePolicy, needSymbols: true });

        const adapter = new OxcAdapter();
        const projectSpy = vi.spyOn(adapter, 'project');
        const sampleCode = 'export function add(a: number, b: number): number { return a + b; }\n';

        expect(tryCreateProjector(adapter, sampleCode, 'src/sample.ts', ['hygiene'], 0, false)).not.toBeNull();
        expect(projectSpy).toHaveBeenNthCalledWith(1, sampleCode, 'src/sample.ts', {
            ...basePolicy,
            needSymbols: false,
        });
        expect(tryCreateProjector(adapter, sampleCode, 'src/sample.ts', ['hygiene'], 0)).not.toBeNull();
        expect(projectSpy).toHaveBeenNthCalledWith(2, sampleCode, 'src/sample.ts', {
            ...basePolicy,
            needSymbols: true,
        });
        projectSpy.mockRestore();
    });

    it('prunes preflight-inactive analyzers before projection and honors skipSymbolIndexing', async () => {
        const oxcAdapter = new OxcAdapter();
        registerAdapter(oxcAdapter);
        const projectSpy = vi.spyOn(oxcAdapter, 'project');
        const cfg = { ...getDefaultConfig(), parser: 'oxc' as const, bypassPreflight: false };
        const plan = ['complexity', 'hygiene'].map((name) => ({
            name,
            instance: BUILTIN_FACTORIES[name](),
            options: {},
            modulePath: '',
            factory: BUILTIN_FACTORIES[name],
        }));
        const code = 'export function add(a: number, b: number): number { return a + b; }\n';
        const logger = { warn: () => undefined, error: () => undefined };
        const baseHost = { config: cfg, plan, logger, graph: null, symbolIndex: null, literalIndex: null };
        const basePolicy = { needComplexity: false, needLiterals: false, needNames: false, needPositions: false };

        const withoutSkip = await runFileAnalyzers(baseHost, 'src/sample.ts', code);
        expect(withoutSkip.symbols?.definitions.length).toBeGreaterThan(0);
        expect(projectSpy).toHaveBeenNthCalledWith(1, code, 'src/sample.ts', { ...basePolicy, needSymbols: true });

        const withSkip = await runFileAnalyzers({ ...baseHost, skipSymbolIndexing: true }, 'src/sample.ts', code);
        expect(withSkip.symbols).toBeUndefined();
        expect(projectSpy).toHaveBeenNthCalledWith(2, code, 'src/sample.ts', { ...basePolicy, needSymbols: false });
        projectSpy.mockRestore();
    });

    it('shares lazy FileContext getters across batch analyzers via makeContext', () => {
        const cfg = getDefaultConfig();
        const adapter = new OxcAdapter();
        const content = 'export const value = 1;\n// trailing comment\n';
        const ast = adapter.parse(content, 'src/sample.ts');
        let observedCtx: AnalyzerContext | undefined;

        const batchAnalyzer = {
            name: 'custom-batch',
            requiresSourceFile: false,
            analyze(_sf: unknown, ctx: AnalyzerContext): Issue[] {
                observedCtx = ctx;
                return [];
            },
        };
        const planItem = {
            name: 'custom-batch',
            instance: batchAnalyzer,
            options: { flag: true },
            modulePath: '',
            factory: () => batchAnalyzer,
        };
        const base: { rel: string; content: string; adapter: OxcAdapter; sourceFile: undefined; config: typeof cfg; lineStats: { lines: number; nonBlankLines: number }; preflightMask: number; maskedSource?: { raw: readonly string[] } } = {
            rel: 'src/sample.ts',
            content,
            adapter,
            sourceFile: undefined,
            config: cfg,
            lineStats: { lines: 2, nonBlankLines: 2 },
            preflightMask: -1,
        };
        const logger = { warn: () => undefined, error: () => undefined };
        const issues = runBatchPhase(
            { config: cfg, plan: [planItem], logger, graph: null, symbolIndex: null, literalIndex: null },
            [planItem],
            { issues: [], metric: { metric: null } as never, ast },
            { proj: null, ast, rootForCtx: ast.root },
            base,
        );

        expect(issues).toEqual([]);
        expect(observedCtx?.lines).toEqual(['export const value = 1;', '// trailing comment', '']);
        expect(observedCtx?.maskedLines?.[1]).not.toContain('trailing comment');
        expect(observedCtx?.lineFlags).toBeInstanceOf(Uint32Array);
        expect(observedCtx?.lineIndents).toBeInstanceOf(Uint16Array);
        expect(observedCtx?.lines).toBe(base.maskedSource?.raw);
    });
});
