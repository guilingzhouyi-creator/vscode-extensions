/**
 * Module: Unit Tests — Autonomy Scorer Provenance, Mathematical Model & Polyglot Index
 * File Path: tests/unit/scoring/autonomy-scorer-model.test.ts
 * Architecture Role: Verifies manifest/file/import provenance classification, CAI 2.0
 *     composite autonomy evaluation, five-tier boundary holdings, and polyglot index.
 * Dependencies & Triggers: Consumes vitest, node fs/os/path, resolveConfig,
 *     dependency-provenance, autonomy-scorer, and modernization-metrics; runs via Vitest.
 * Responsibilities: Assert L1-L5 autonomy boundaries, manifest loaders across four
 *     ecosystems, and Popoviciu dispersion dampening for heterogeneous language scores.
 * Exit Semantics & Design Rationale: Pure deterministic unit tests; temporary manifest
 *     sandboxes live under realpath(os.tmpdir()) and are removed in finally/afterAll.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { resolveConfig } from '../../../src/core/config/config';
import {
    classifyFileProvenance,
    classifyImportProvenance,
    loadProjectManifestDependencies,
    loadProjectManifestInventory,
} from '../../../src/core/intelligence/dependency-provenance';
import { evaluateProjectAutonomy } from '../../../src/core/scoring/autonomy-scorer';
import { calculatePolyglotGeneralizationIndex } from '../../../src/core/scoring/modernization-metrics';
import type { FileMetric } from '../../../src/core/types';

const SANDBOX_PARENT_DIR = fs.realpathSync(os.tmpdir());

function buildFileMetric(file: string, totalLines: number, exportedSymbols = 2): FileMetric {
    const nonBlankLines = Math.max(1, Math.round(totalLines * 0.85));
    return {
        file,
        lines: totalLines,
        nonBlankLines,
        functions: Math.max(1, Math.floor(totalLines / 15)),
        maxNestingDepth: 2,
        topLevelDeclarations: Math.max(1, exportedSymbols + 1),
        exportedSymbols,
    };
}

function buildTierInputs(propRatio: number, internalCount: number, sdkCount: number) {
    const propLines = Math.round(propRatio * 1000);
    const vendorLines = 1000 - propLines;
    const metrics: FileMetric[] = [buildFileMetric('src/app.ts', propLines, 4)];
    if (vendorLines > 0) metrics.push(buildFileMetric('src/vendor/sdk.js', vendorLines, 0));

    const internalImports = Array.from(
        { length: internalCount },
        (_unused, idx) => `import { fn${idx} } from './mod-${idx}';`,
    );
    const externalImports = Array.from(
        { length: sdkCount },
        (_unused, idx) => `import pkg${idx} from 'pkg-${idx}';`,
    );
    const sourceText = [...internalImports, ...externalImports].join('\n');
    return { metrics, contents: new Map<string, string>([['src/app.ts', sourceText]]) };
}

function createSandboxDir(prefix: string): string {
    return fs.mkdtempSync(path.join(SANDBOX_PARENT_DIR, prefix));
}

function removeSandboxDir(dirPath: string): void {
    const resolved = path.resolve(dirPath);
    if (!resolved.startsWith(SANDBOX_PARENT_DIR + path.sep)) return;
    fs.rmSync(resolved, { recursive: true, force: true });
}

describe('Autonomy Scorer — Provenance & Manifest Detection', () => {
    let manifestSandbox = '';

    beforeAll(() => {
        manifestSandbox = createSandboxDir('ar-autonomy-manifest-');
        fs.writeFileSync(
            path.join(manifestSandbox, 'package.json'),
            JSON.stringify({
                name: 'test-app',
                dependencies: { lodash: '^4.17.21', express: '^4.18.0' },
                devDependencies: { mocha: '^10.0.0' },
            }),
        );
        fs.writeFileSync(
            path.join(manifestSandbox, 'requirements.txt'),
            'requests>=2.31.0\n# comment\npytest==7.4.0\n',
        );
        fs.writeFileSync(
            path.join(manifestSandbox, 'Cargo.toml'),
            '[package]\nname = "demo"\n[dependencies]\nserde = "1.0"\n',
        );
        fs.writeFileSync(
            path.join(manifestSandbox, 'go.mod'),
            'module example.com/demo\ngo 1.21\nrequire (\n\tgithub.com/gin-gonic/gin v1.9.1\n)\n',
        );
    });

    afterAll(() => {
        if (manifestSandbox) removeSandboxDir(manifestSandbox);
    });

    it('loads dependencies across package.json, requirements.txt, Cargo.toml, and go.mod', () => {
        const deps = loadProjectManifestDependencies(manifestSandbox);
        const inventory = loadProjectManifestInventory(manifestSandbox);
        expect(deps.has('lodash')).toBe(true);
        expect(deps.has('express')).toBe(true);
        expect(inventory.prodDependencies.has('mocha')).toBe(false);
        expect(inventory.devDependencies.has('mocha')).toBe(true);
        expect(deps.has('requests')).toBe(true);
        expect(deps.has('serde')).toBe(true);
        expect(deps.has('github.com/gin-gonic/gin')).toBe(true);
    });

    it('classifies file paths and import specifiers by provenance kind', () => {
        const deps = loadProjectManifestDependencies(manifestSandbox);
        expect(classifyFileProvenance('src/index.ts')).toBe('proprietary');
        expect(classifyFileProvenance('src/vendor/external.js')).toBe('in_tree_vendor');
        expect(classifyFileProvenance('generated/client_grpc.ts')).toBe('generated');
        expect(classifyFileProvenance('tests/fixtures/sample.ts')).toBe('test_fixture');

        expect(classifyImportProvenance('fs', 'src/index.ts', deps)).toBe('stdlib');
        expect(classifyImportProvenance('node:path', 'src/index.ts', deps)).toBe('stdlib');
        expect(classifyImportProvenance('sys', 'app/main.py', deps)).toBe('stdlib');
        expect(classifyImportProvenance('lodash', 'src/index.ts', deps)).toBe('external_sdk');
        expect(classifyImportProvenance('./utils', 'src/index.ts', deps)).toBe('internal');
        expect(classifyImportProvenance('../vendor/helper', 'src/index.ts', deps)).toBe(
            'in_tree_vendor',
        );
    });
});

describe('Autonomy Scorer — Mathematical Model', () => {
    it('awards L5_INDEPENDENT to pure proprietary codebases and penalizes vendor+SDK glue', () => {
        const modelSandbox = createSandboxDir('ar-autonomy-model-');
        try {
            fs.writeFileSync(
                path.join(modelSandbox, 'package.json'),
                JSON.stringify({ name: 'pure-core', version: '1.0.0' }),
            );
            const config = resolveConfig({ root: modelSandbox });
            const pureMetrics = [
                buildFileMetric('src/core.ts', 250, 5),
                buildFileMetric('src/engine.ts', 400, 8),
            ];
            const pureEval = evaluateProjectAutonomy(pureMetrics, [], config);
            expect(pureEval.grade).toBe('L5_INDEPENDENT');
            expect(pureEval.compositeAutonomyIndex).toBeGreaterThanOrEqual(90);
            expect(pureEval.dimensions.effectiveLocAutonomy).toBeGreaterThanOrEqual(99);
            expect(pureEval.dimensions.effectiveLocAutonomy).toBeLessThan(100);
            expect(pureEval.dimensions.symbolCallAutonomy).toBeGreaterThanOrEqual(90);
            expect(pureEval.dimensions.supplyChainResilience).toBeGreaterThanOrEqual(95);
            expect(pureEval.dimensions.criticalPathAutonomy).toBeGreaterThanOrEqual(90);
            expect(typeof pureEval.confidence.sampleSufficiency).toBe('number');
            expect(pureEval.confidence.lowerBound).toBeLessThanOrEqual(
                pureEval.confidence.upperBound,
            );
            expect(pureEval.stats.vendorFiles).toBe(0);
            expect(pureEval.stats.proprietaryFiles).toBe(2);

            const vendorMetrics = [
                buildFileMetric('src/vendor/heavy_lib.js', 5000, 0),
                buildFileMetric('src/app.ts', 50, 1),
            ];
            const fileContents = new Map<string, string>([
                ['src/app.ts', "import lodash from 'lodash';\nconsole.log(lodash);"],
            ]);
            const vendorEval = evaluateProjectAutonomy(vendorMetrics, [], config, fileContents);
            expect(['L1_SHALLOW_WRAPPER', 'L2_FRAMEWORK_DEPENDENT']).toContain(vendorEval.grade);
            expect(vendorEval.compositeAutonomyIndex).toBeLessThan(60);
            expect(vendorEval.stats.vendorFiles).toBe(1);
            expect(vendorEval.stats.proprietaryFiles).toBe(1);
            expect(vendorEval.externalSdkInventory.length).toBeGreaterThan(0);
        } finally {
            removeSandboxDir(modelSandbox);
        }
    });
});

describe('Autonomy Scorer — Five-Tier Boundaries & Polyglot Index', () => {
    it('holds five-tier grade discrimination across proprietary ratios and SDK counts', () => {
        const tierSandbox = createSandboxDir('ar-autonomy-tier-');
        try {
            const config = resolveConfig({ root: tierSandbox });
            const tierHigh = buildTierInputs(0.98, 0, 0);
            const evalHigh = evaluateProjectAutonomy(
                tierHigh.metrics,
                [],
                config,
                tierHigh.contents,
            );
            expect(evalHigh.grade).toBe('L5_INDEPENDENT');

            const tierMid = buildTierInputs(0.85, 6, 2);
            const evalMid = evaluateProjectAutonomy(tierMid.metrics, [], config, tierMid.contents);
            expect(['L3_BALANCED', 'L4_HIGH_AUTONOMY']).toContain(evalMid.grade);

            const tierLow = buildTierInputs(0.15, 0, 20);
            const evalLow = evaluateProjectAutonomy(tierLow.metrics, [], config, tierLow.contents);
            expect(['L1_SHALLOW_WRAPPER', 'L2_FRAMEWORK_DEPENDENT']).toContain(evalLow.grade);
        } finally {
            removeSandboxDir(tierSandbox);
        }
    });

    it('computes polyglot generalization equilibrium across uniform, clamped, and weighted inputs', () => {
        expect(calculatePolyglotGeneralizationIndex({})).toBe(100);
        expect(calculatePolyglotGeneralizationIndex({ typescript: 88.5 })).toBeCloseTo(88.5, 4);
        expect(calculatePolyglotGeneralizationIndex({ python: 120 })).toBe(100);
        expect(calculatePolyglotGeneralizationIndex({ rust: -15 })).toBe(0);

        expect(
            calculatePolyglotGeneralizationIndex({
                typescript: 90,
                python: 90,
                rust: 90,
                go: 90,
            }),
        ).toBe(90);
        expect(calculatePolyglotGeneralizationIndex({ typescript: 100, rust: 100 })).toBe(100);

        const imbalanced = calculatePolyglotGeneralizationIndex({ typescript: 95, python: 35 });
        expect(imbalanced).toBeGreaterThanOrEqual(40);
        expect(imbalanced).toBeLessThan(65);

        const weighted = calculatePolyglotGeneralizationIndex(
            { typescript: 90, python: 60 },
            { typescript: 3, python: 1 },
        );
        expect(weighted).toBeGreaterThan(60);
        expect(weighted).toBeLessThan(82.5);
    });
});
