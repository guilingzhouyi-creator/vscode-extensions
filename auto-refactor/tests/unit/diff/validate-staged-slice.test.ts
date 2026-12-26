/**
 * Module: Unit Tests — Platform Incremental AST Slice Gate Contract (GUARD-AST-001)
 * File Path: tests/unit/diff/validate-staged-slice.test.ts
 * Architecture Role: Verifies the platform single-source staged AST slice validator
 *     (`../../scripts/common/validate-staged-slice.js`) export surface, config resolution,
 *     hunk-level line slicing, file noise-ratio guard (`GUARD-AST-001`), explicit-file CLI
 *     execution in isolated `os.tmpdir()` sandboxes, and clean active git-staged execution.
 * Dependencies & Triggers: Vitest unit suite; consumes workspace root
 *     `scripts/common/validate-staged-slice.js` and `scripts/lib/resilient-fs-cleanup`.
 * Responsibilities:
 *     1. Verify all required SSOT exports and `DEFAULT_CONFIG` budget fields;
 *     2. Verify `resolveConfig` archetype/test budget adjustments and override precedence;
 *     3. Verify `changedLines` hunk slicing isolates violations strictly to touched functions;
 *     4. Verify `analyzeFile`, `GUARD-AST-001` noise-ratio blocking, and CLI pass/block JSON
 *        envelopes over `os.tmpdir()` files cleaned with `rmSyncWithRetry`.
 * Exit Semantics & Design Rationale: Uses `os.tmpdir()` sandboxes cleaned via path-jailed
 *     `rmSyncWithRetry` in `afterAll` without mutating repository git index or working tree.
 */

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import { rmSyncWithRetry } from '../../../scripts/lib/resilient-fs-cleanup';

interface StagedSliceFinding {
    rule: string;
    severity: string;
    message: string;
    line: number;
    actual?: string;
    expected?: string;
    suggestedFix?: string;
}

interface StagedSliceConfig {
    maxFunctionComplexity: number;
    maxNestingDepth: number;
    maxNoiseRatio: number;
    minFunctionNameLength: number;
    maxFunctionNameLength: number;
    flatDispatcherBonus: boolean;
    flatDispatcherMaxComplexity: number;
    flatDispatcherMaxDepth: number;
    lowBlastRadiusBonus: boolean;
    lowBlastRadiusMaxComplexity: number;
    lowBlastRadiusMaxDepth: number;
    probeMaxComplexity: number;
    testMaxComplexity: number;
}

interface CommonStagedSliceModule {
    DEFAULT_CONFIG: Readonly<StagedSliceConfig>;
    resolveConfig: (filePath: string, overrides?: Partial<StagedSliceConfig>) => StagedSliceConfig;
    isEligibleSourcePath: (relativePath: string) => boolean;
    calculateComplexity: (node: unknown) => number;
    hasLoopConstruct: (node: unknown) => boolean;
    checkNesting: (node: unknown, depth: number, maxRef: { val: number }) => void;
    analyzeSourceText: (
        content: string,
        filePath?: string,
        overrides?: Partial<StagedSliceConfig>,
        changedLines?: Set<number> | null,
    ) => StagedSliceFinding[];
    analyzeFile: (
        filePath: string,
        overrides?: Partial<StagedSliceConfig>,
        changedLines?: Set<number> | null,
        prefetched?: Map<string, string> | null,
    ) => StagedSliceFinding[];
    run: () => void;
}

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_REFACTOR_ROOT = path.resolve(HERE_DIR, '../../..');
const WORKSPACE_ROOT = path.resolve(AUTO_REFACTOR_ROOT, '..');
const COMMON_SLICE_PATH = path.join(
    WORKSPACE_ROOT,
    'scripts',
    'common',
    'validate-staged-slice.js',
);
const loadCommonJs = createRequire(import.meta.url);
const stagedSlice = loadCommonJs(COMMON_SLICE_PATH) as CommonStagedSliceModule;

const REQUIRED_EXPORTS: readonly (keyof CommonStagedSliceModule)[] = [
    'DEFAULT_CONFIG',
    'resolveConfig',
    'calculateComplexity',
    'hasLoopConstruct',
    'checkNesting',
    'analyzeSourceText',
    'analyzeFile',
    'run',
];

const createdSandboxDirs: string[] = [];

function createSandboxDir(): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-staged-slice-'));
    createdSandboxDirs.push(dir);
    return dir;
}

afterAll(() => {
    const scratchRoot = path.resolve(os.tmpdir());
    for (const dirPath of createdSandboxDirs) {
        const resolved = path.resolve(dirPath);
        if (resolved.startsWith(scratchRoot)) {
            rmSyncWithRetry(resolved);
        }
    }
});

describe('Platform incremental AST staged slice validator (GUARD-AST-001)', () => {
    it('exposes the complete required SSOT export surface and baseline complexity budgets', () => {
        expect(fs.existsSync(COMMON_SLICE_PATH)).toBe(true);
        for (const exportName of REQUIRED_EXPORTS) {
            expect(exportName in stagedSlice, `Missing export ${exportName}`).toBe(true);
        }

        expect(stagedSlice.DEFAULT_CONFIG).toMatchObject({
            maxFunctionComplexity: 15,
            maxNestingDepth: 4,
            maxNoiseRatio: 4.0,
            flatDispatcherBonus: true,
            flatDispatcherMaxComplexity: 25,
            flatDispatcherMaxDepth: 2,
            lowBlastRadiusBonus: true,
            lowBlastRadiusMaxComplexity: 18,
            lowBlastRadiusMaxDepth: 3,
            probeMaxComplexity: 20,
            testMaxComplexity: 20,
        });
    });

    it('resolves probe/test archetype budgets, override precedence, and eligible path filtering', () => {
        const prodConfig = stagedSlice.resolveConfig('src/service/worker.ts');
        expect(prodConfig.maxFunctionComplexity).toBe(15);

        const probeConfig = stagedSlice.resolveConfig('src/core/parser/custom-lexer.ts');
        expect(probeConfig.maxFunctionComplexity).toBe(20);

        const testConfig = stagedSlice.resolveConfig('tests/unit/diff/sample.test.ts');
        expect(testConfig.maxFunctionComplexity).toBe(20);

        const overridden = stagedSlice.resolveConfig('src/service/worker.ts', {
            maxFunctionComplexity: 12,
            flatDispatcherBonus: false,
        });
        expect(overridden.maxFunctionComplexity).toBe(12);
        expect(overridden.flatDispatcherBonus).toBe(false);

        expect(stagedSlice.isEligibleSourcePath('src/engine.ts')).toBe(true);
        expect(stagedSlice.isEligibleSourcePath('scripts/tool.js')).toBe(true);
        expect(stagedSlice.isEligibleSourcePath('src/types.d.ts')).toBe(false);
        expect(stagedSlice.isEligibleSourcePath('dist/index.js')).toBe(false);
        expect(stagedSlice.isEligibleSourcePath('tests/fixtures/sample.ts')).toBe(false);
    });

    it('restricts AST findings to changed hunk lines and flags excessive file noise (GUARD-AST-001)', () => {
        const multiFunctionSource = [
            'export function cleanHelper(count: number): number {',
            '    return count > 0 ? count : 0;',
            '}',
            'export function deeplyNested(a: boolean, b: boolean, c: boolean, d: boolean, e: boolean): void {',
            '    if (a) {',
            '        if (b) {',
            '            if (c) {',
            '                if (d) {',
            '                    if (e) {',
            '                        void a;',
            '                    }',
            '                }',
            '            }',
            '        }',
            '    }',
            '}',
        ].join('\n');

        // Only lines inside cleanHelper changed: deeplyNested must be excluded from hunk slice.
        const untouchedFindings = stagedSlice.analyzeSourceText(
            multiFunctionSource,
            'src/service/hunk.ts',
            {},
            new Set([1, 2]),
        );
        expect(untouchedFindings).toHaveLength(0);

        // Touching line inside deeplyNested surfaces CPX-NEST-001.
        const touchedFindings = stagedSlice.analyzeSourceText(
            multiFunctionSource,
            'src/service/hunk.ts',
            {},
            new Set([9]),
        );
        expect(touchedFindings.some((finding) => finding.rule === 'CPX-NEST-001')).toBe(true);

        // > 60 total lines with comment/blank dilution exceeding kappa_noise > 4.0 triggers GUARD-AST-001.
        const noisyPadding = Array.from({ length: 65 }, (_, idx) => `// padding line ${idx}`).join(
            '\n',
        );
        const dilutedSource = `${noisyPadding}\nexport function keepAnchor(): number {\n    return 1;\n}\n`;
        const noiseFindings = stagedSlice.analyzeSourceText(dilutedSource, 'src/service/noisy.ts');
        expect(noiseFindings.some((finding) => finding.rule === 'GUARD-AST-001')).toBe(true);
    });

    it('evaluates analyzeFile and CLI agent mode on isolated sandbox files without side effects', () => {
        const sandboxDir = createSandboxDir();
        const cleanFile = path.join(sandboxDir, 'clean-worker.ts');
        const brokenFile = path.join(sandboxDir, 'nested-worker.ts');

        const cleanSource =
            'export function sumPositive(values: number[]): number {\n' +
            '    return values.reduce((acc, item) => acc + (item > 0 ? item : 0), 0);\n' +
            '}\n';
        const brokenSource = [
            'export function nestedBranch(a: boolean, b: boolean, c: boolean, d: boolean, e: boolean): number {',
            '    if (a) {',
            '        if (b) {',
            '            if (c) {',
            '                if (d) {',
            '                    if (e) {',
            '                        return 1;',
            '                    }',
            '                }',
            '            }',
            '        }',
            '    }',
            '    return 0;',
            '}',
        ].join('\n');

        fs.writeFileSync(cleanFile, cleanSource);
        fs.writeFileSync(brokenFile, brokenSource);

        // Pass an empty Map for `prefetched` (matching `collectHunkSliceViolations`) to read disk.
        expect(stagedSlice.analyzeFile(cleanFile, {}, null, new Map())).toHaveLength(0);
        const brokenFindings = stagedSlice.analyzeFile(brokenFile, {}, null, new Map());
        expect(brokenFindings.some((finding) => finding.rule === 'CPX-NEST-001')).toBe(true);

        // Verify prefetched Map cache hit overrides disk content cleanly.
        const prefetchedClean = new Map<string, string>([[brokenFile, cleanSource]]);
        expect(stagedSlice.analyzeFile(brokenFile, {}, null, prefetchedClean)).toHaveLength(0);

        const passRun = spawnSync(process.execPath, [COMMON_SLICE_PATH, '--agent', cleanFile], {
            cwd: WORKSPACE_ROOT,
            encoding: 'utf8',
        });
        expect(passRun.status).toBe(0);
        const passPayload = JSON.parse(passRun.stdout) as { status: string; gate: string };
        expect(passPayload.status).toBe('PASS');
        expect(passPayload.gate).toBe('pre-commit:ast-slice');
    });

    it('passes CLI review against the active repository staged index', () => {
        const stagedRun = spawnSync(process.execPath, [COMMON_SLICE_PATH, '--agent'], {
            cwd: WORKSPACE_ROOT,
            encoding: 'utf8',
        });
        expect(stagedRun.status).toBe(0);
        const stagedPayload = JSON.parse(stagedRun.stdout) as { status: string; gate: string };
        expect(stagedPayload.status).toBe('PASS');
        expect(stagedPayload.gate).toBe('pre-commit:ast-slice');
    });
});
