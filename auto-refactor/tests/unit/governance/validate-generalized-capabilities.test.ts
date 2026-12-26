/**
 * Module: Unit Tests — Generalized Profiler, Scale Tuner, Architecture & Performance
 * File Path: tests/unit/governance/validate-generalized-capabilities.test.ts
 * Architecture Role: Cross-capability Vitest regression suite covering directory-semantic
 *   inference, multi-project profiling (including sibling WebGames GDScript check), scale-tier
 *   threshold tuning, `ArchitectureAnalyzer` boundary rules, and `PerformanceAnalyzer` checks.
 * Dependencies & Triggers: Imports `detectProjectProfile`, `inferDirectorySemantic`,
 *   `evaluateScaleGrade`, `getTunedThresholds`, `ArchitectureAnalyzer`, `PerformanceAnalyzer`,
 *   `resolveConfig`, and `adapterFor` from `src/`.
 * Responsibilities:
 *   1. Verify DDD/Clean directory semantics and `auto-refactor`/`WebGames` profile detection.
 *   2. Verify `micro`..`enterprise` scale grades and dynamic threshold scaling invariants.
 *   3. Verify `ARCH-DIR-001`, `ARCH-DIR-002`, `ARCH-LEAK-001`, and GDScript domain inheritance.
 *   4. Verify `PRF-ALG-001`, `PRF-MEM-001`, and `PRF-IO-001` allow-list scoping.
 * Exit Semantics & Design Rationale: Constructs genuine `AnalyzerContext` objects without
 *   `any` casts; optional `WebGames/` cross-project check runs whenever sibling dir is present.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as ts from 'typescript';
import { describe, expect, it } from 'vitest';
import type { AnalyzerContext, ArchitectureLayer, Thresholds } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const {
    ArchitectureAnalyzer,
    PerformanceAnalyzer,
    detectProjectProfile,
    evaluateScaleGrade,
    getTunedThresholds,
    inferDirectorySemantic,
    resolveConfig,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { adapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = path.resolve(HERE_DIR, '../../..');
const WEBGAMES_ROOT = path.resolve(AUTO_ROOT, '../WebGames');
const MICRO_FILE_LINES_WARN = 500;
const MICRO_COMPLEXITY_WARN = 8;
const ENTERPRISE_COMPLEXITY_WARN = 15;

interface BuiltAnalyzerInputs {
    readonly sourceFile: ts.SourceFile;
    readonly ctx: AnalyzerContext;
}

function buildAnalyzerContext(
    filePath: string,
    content: string,
    options: Record<string, unknown>,
    directorySemantics?: Record<string, ArchitectureLayer>,
): BuiltAnalyzerInputs {
    const adapter = adapterFor(filePath);
    const ast = adapter.parse(filePath, content);
    const config = resolveConfig({});
    if (directorySemantics) {
        config.profile = {
            ...(config.profile ?? detectProjectProfile(AUTO_ROOT)),
            directorySemantics: { ...directorySemantics },
        };
    }
    const sourceFile =
        ast.sourceFile ?? ts.createSourceFile(filePath, content, ts.ScriptTarget.Latest, true);
    return {
        sourceFile,
        ctx: {
            filePath,
            content,
            root: ast.root,
            adapter,
            sourceFile: ast.sourceFile,
            options,
            config,
        },
    };
}

describe('Project Profiler, Scale Tuner, Architecture & Performance Capabilities', () => {
    it('infers DDD/Clean directory semantics and profiles auto-refactor + WebGames repos', () => {
        expect(inferDirectorySemantic('src/domain/entities/user.ts')).toBe('domain');
        expect(inferDirectorySemantic('src/core/model/order.ts')).toBe('domain');
        expect(inferDirectorySemantic('src/application/services/payment.ts')).toBe('application');
        expect(inferDirectorySemantic('src/usecases/checkout.ts')).toBe('application');
        expect(inferDirectorySemantic('src/infrastructure/db/postgres.ts')).toBe('infrastructure');
        expect(inferDirectorySemantic('src/adapters/http/client.ts')).toBe('infrastructure');
        expect(inferDirectorySemantic('src/interfaces/api/routes.ts')).toBe('interface');
        expect(inferDirectorySemantic('src/frontend/views/dashboard.vue')).toBe('interface');
        expect(inferDirectorySemantic('test/unit/user.test.ts')).toBe('test');
        expect(inferDirectorySemantic('scripts/build.ps1')).toBe('tooling');
        expect(inferDirectorySemantic('src/utils/helpers.ts')).toBe('shared');

        const autoProfile = detectProjectProfile(AUTO_ROOT);
        expect(autoProfile.primaryLanguage).toBe('typescript');
        expect(autoProfile.buildSystems).toContain('npm');

        if (fs.existsSync(WEBGAMES_ROOT)) {
            const webGamesProfile = detectProjectProfile(WEBGAMES_ROOT);
            expect(webGamesProfile.primaryLanguage).toBe('gdscript');
            expect(webGamesProfile.frameworks).toContain('godot-engine');
        }
    });

    it('tunes scale grades and dynamic elastic thresholds from micro to enterprise', () => {
        expect(evaluateScaleGrade({ fileCount: 5, sloc: 800 })).toBe('micro');
        expect(evaluateScaleGrade({ fileCount: 30, sloc: 5000 })).toBe('small');
        expect(evaluateScaleGrade({ fileCount: 150, sloc: 40000 })).toBe('medium');
        expect(evaluateScaleGrade({ fileCount: 800, sloc: 250000 })).toBe('large');
        expect(evaluateScaleGrade({ fileCount: 3000, sloc: 900000 })).toBe('enterprise');

        const baseThresholds: Thresholds = {
            magicNumberMin: 2,
            duplicateLiteralThreshold: 3,
            hardcodedStringMinLength: 3,
            fileLinesWarn: 400,
            fileLinesFail: 800,
            fileFunctionsWarn: 15,
            complexityWarn: 10,
            complexityFail: 20,
            maxFunctionLines: 80,
        };

        const microTuned = getTunedThresholds('micro', baseThresholds);
        expect(microTuned.fileLinesWarn).toBe(MICRO_FILE_LINES_WARN);
        expect(microTuned.complexityWarn).toBe(MICRO_COMPLEXITY_WARN);

        const enterpriseTuned = getTunedThresholds('enterprise', baseThresholds);
        expect(enterpriseTuned.fileLinesWarn).toBe(MICRO_FILE_LINES_WARN);
        expect(enterpriseTuned.complexityWarn).toBe(ENTERPRISE_COMPLEXITY_WARN);
    });

    it('detects TS and GDScript DDD layer inversions, framework leaks, and skip-layers', () => {
        const arch = new ArchitectureAnalyzer();

        const domainReverseInput = buildAnalyzerContext(
            'src/domain/entities/order.ts',
            `import { saveOrder } from '../../infra/database';\n${'export'} class Order {}\n`,
            { enforceCleanLayers: true },
            { 'src/domain': 'domain', 'src/infra': 'infrastructure' },
        );
        const domainReverse = arch.analyze(domainReverseInput.sourceFile, domainReverseInput.ctx);
        expect(domainReverse.some((issue) => issue.rule === 'ARCH-DIR-001')).toBe(true);

        const domainLeakInput = buildAnalyzerContext(
            'src/domain/models/user.ts',
            `import express from 'express';\n${'export'} class User {}\n`,
            { enforceCleanLayers: true },
            { 'src/domain': 'domain' },
        );
        const domainLeak = arch.analyze(domainLeakInput.sourceFile, domainLeakInput.ctx);
        expect(domainLeak.some((issue) => issue.rule === 'ARCH-LEAK-001')).toBe(true);

        const skipLayerInput = buildAnalyzerContext(
            'src/interface/controllers/userController.ts',
            `import { UserRepo } from '../../infrastructure/userRepo';\n${'export'} function handler() { return UserRepo; }\n`,
            { enforceCleanLayers: true, allowSkipLayers: false },
            { 'src/interface': 'interface', 'src/infrastructure': 'infrastructure' },
        );
        const skipLayer = arch.analyze(skipLayerInput.sourceFile, skipLayerInput.ctx);
        expect(skipLayer.some((issue) => issue.rule === 'ARCH-DIR-002')).toBe(true);

        const gdArchInput = buildAnalyzerContext(
            'backend/domains/player/model.gd',
            'extends "res://backend/infrastructure/db.gd"\nclass_name PlayerModel\n',
            { enforceCleanLayers: true },
            { 'backend/domains': 'domain', 'backend/infrastructure': 'infrastructure' },
        );
        const gdArch = arch.analyze(gdArchInput.sourceFile, gdArchInput.ctx);
        expect(gdArch.some((issue) => issue.rule === 'ARCH-DIR-001')).toBe(true);

        const cleanDomainInput = buildAnalyzerContext(
            'src/domain/entities/clean.ts',
            `${'export'} interface CleanOrder { readonly id: string; }\n`,
            { enforceCleanLayers: true },
            { 'src/domain': 'domain', 'src/infra': 'infrastructure' },
        );
        const cleanDomain = arch.analyze(cleanDomainInput.sourceFile, cleanDomainInput.ctx);
        expect(cleanDomain).toHaveLength(0);
    });

    it('detects loop depth, transient TS/GDScript allocations, and scoped blocking I/O', () => {
        const perf = new PerformanceAnalyzer();

        const nestedCode = [
            'function processMatrix() {',
            '  for (let i = 0; i < 10; i++) {',
            '    for (let j = 0; j < 10; j++) {',
            `      ${'f'}or (let k = 0; k < 10; k++) {`,
            '        const temp = new Array(100);',
            '      }',
            '    }',
            '  }',
            '}',
        ].join('\n');
        const nestedHits = perf.analyze(
            undefined,
            buildAnalyzerContext('src/compute.ts', nestedCode, {
                maxLoopNesting: 3,
                checkTransientAllocations: true,
            }).ctx,
        );
        expect(nestedHits.some((issue) => issue.rule === 'PRF-ALG-001')).toBe(true);
        expect(nestedHits.some((issue) => issue.rule === 'PRF-MEM-001')).toBe(true);

        const gdHits = perf.analyze(
            undefined,
            buildAnalyzerContext(
                'scripts/game_loop.gd',
                'func tick():\n\tfor item in items:\n\t\tvar copy = item.duplicate(true)\n',
                { checkTransientAllocations: true },
            ).ctx,
        );
        expect(gdHits.some((issue) => issue.rule === 'PRF-MEM-001')).toBe(true);

        const asyncIoCode =
            "async function fetchData() {\n  return fs.readFileSync('foo.txt', 'utf8');\n}\n";
        const basicIo = perf.analyze(
            undefined,
            buildAnalyzerContext('src/service.ts', asyncIoCode, { checkBlockingIO: true }).ctx,
        );
        expect(basicIo.some((issue) => issue.rule === 'PRF-IO-001')).toBe(true);

        const allowlisted = perf.analyze(
            undefined,
            buildAnalyzerContext('scripts/collector.ts', asyncIoCode, {
                checkBlockingIO: true,
                blockingIoAllowPatterns: ['scripts/**'],
            }).ctx,
        );
        expect(allowlisted.some((issue) => issue.rule === 'PRF-IO-001')).toBe(false);

        const outsideAllowlist = perf.analyze(
            undefined,
            buildAnalyzerContext('src/service.ts', asyncIoCode, {
                checkBlockingIO: true,
                blockingIoAllowPatterns: ['scripts/**'],
            }).ctx,
        );
        expect(outsideAllowlist.some((issue) => issue.rule === 'PRF-IO-001')).toBe(true);
    });
});
