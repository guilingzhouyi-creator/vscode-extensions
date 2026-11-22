/**
 * Module: Unit Test — Preflight Audit Index & Sparse Review Execution Architecture
 * File Path: tests/unit/scanner/validate-preflight-audit-index.test.ts
 * Architecture Role: Unit suite verifying preflight audit indexing, scope decisions,
 *   sparse activation, slice partitioning, audit bus, Bayesian scope normalization,
 *   and end-to-end preflight controller facades.
 * Dependencies & Triggers: Consumes vitest, core/preflight modules, and rmSyncWithRetry;
 *   executed via `vitest run` or `test-parallel` filter `validate-preflight-audit-index`.
 * Responsibilities: Assert all 9 preflight subsystems deterministically in isolation.
 * Exit Semantics & Design Rationale: Uses temporary ledger directories cleaned in finally blocks.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { rmSyncWithRetry } from '../../../scripts/lib/resilient-fs-cleanup';
import {
    activateSparseAnalyzers,
    AuditBus,
    buildFileAuditIndex,
    decideAuditScope,
    executePreflightPlan,
    finalizeAuditSession,
    normalizeScopeQuality,
    partitionReviewSlices,
    PreflightAuditIndexStore,
    readAuditedBaseline,
    SharedContextCache,
    traceProgressiveExpansion,
    updateAuditedBaseline,
} from '../../../src/core/preflight';

import {
    buildAuditBusSampleEvents,
    buildLocalSliceScores,
    buildUniformDimensionScores,
    SAMPLE_ASSERT_CALL,
    SAMPLE_WORK_CALL,
} from './validate-preflight-audit-index-fixtures';

describe('Preflight Audit Index & Sparse Review Architecture Suite', () => {
    it('tracks ELOC baseline confirmation, historical locking, and cumulative ledger updates', async () => {
        const isolatedDir = fs.mkdtempSync(path.join(os.tmpdir(), 'eloc-audit-'));
        try {
            const initialStatus = await readAuditedBaseline(isolatedDir);
            expect(initialStatus.historicalAuditedEloc).toBe('Unknown');
            expect(initialStatus.status).toBe('Unknown');
            expect(initialStatus.accumulatedEloc.processed).toBe(0);

            const session1 = await updateAuditedBaseline({
                ledgerDir: isolatedDir,
                delta: { processed: 120, unique: 110, changed: 45, semantic: 38 },
                reviewId: 'rev-001',
                commitHash: 'c1a2b3d',
                gateVerdict: { pass: true, code: 'PASS' },
            });
            expect(session1.accumulatedEloc.processed).toBe(120);
            expect(session1.accumulatedEloc.unique).toBe(110);
            expect(session1.accumulatedEloc.changed).toBe(45);
            expect(session1.accumulatedEloc.semantic).toBe(38);
            expect(session1.lastReviewId).toBe('rev-001');
            expect(session1.lastCommitHash).toBe('c1a2b3d');
            expect(session1.lastGateVerdict?.code).toBe('PASS');

            const session2 = await updateAuditedBaseline({
                ledgerDir: isolatedDir,
                delta: { processed: 500, unique: 450, changed: 200, semantic: 180 },
                reviewId: 'rev-002',
                commitHash: 'e4f5a6b',
                gateVerdict: { pass: true, code: 'PASS' },
            });
            expect(session2.accumulatedEloc.processed).toBe(620);
            expect(session2.accumulatedEloc.unique).toBe(560);
            expect(session2.accumulatedEloc.changed).toBe(245);
            expect(session2.accumulatedEloc.semantic).toBe(218);
            expect(session2.lastReviewId).toBe('rev-002');

            const reloaded = await readAuditedBaseline(isolatedDir);
            expect(reloaded.accumulatedEloc.processed).toBe(620);
            expect(reloaded.accumulatedEloc.unique).toBe(560);
            expect(reloaded.lastCommitHash).toBe('e4f5a6b');
        } finally {
            rmSyncWithRetry(isolatedDir);
        }
    });

    it('extracts lightweight preflight indices across TS, rules, tests, config, and batch graphs', () => {
        const store = new PreflightAuditIndexStore();

        const tsCode = [
            'import { foo } from "./foo";',
            'import * as bar from "./bar";',
            'export function calc(x: number): number {',
            '  return x * 2;',
            '}',
            'export const CONST_VAL = 42;',
        ].join('\n');

        const tsIndex = buildFileAuditIndex('src/math/calc.ts', tsCode);
        expect(tsIndex.lang).toBe('typescript');
        expect(tsIndex.deps.imports).toHaveLength(2);
        expect(tsIndex.deps.exports).toHaveLength(2);
        expect(tsIndex.deps.exports).toContain('calc');
        expect(tsIndex.deps.exports).toContain('CONST_VAL');
        expect(tsIndex.eloc.estimatedEloc).toBeGreaterThan(0);

        const ruleIndex = buildFileAuditIndex(
            'src/core/rules/registry.ts',
            'export const RULES = { "RULE-01": { id: "RULE-01" } };',
        );
        expect(ruleIndex.role).toBe('rules_registry');

        const testCode = `describe("calc", () => { ${SAMPLE_WORK_CALL}("works", () => { ${SAMPLE_ASSERT_CALL}(true); }); });`;
        const testIndex = buildFileAuditIndex('tests/unit/calc.test.ts', testCode);
        expect(testIndex.role).toBe('test_suite');
        expect(testIndex.type).toBe('test');

        const configIndex = buildFileAuditIndex(
            'src/config/settings.json',
            JSON.stringify({ name: 'pkg', version: '1.0.0' }, null, 2),
        );
        expect(configIndex.lang).toBe('json');
        expect(configIndex.role).toBe('config_constant');
        expect(configIndex.type).toBe('config');

        const constIndex = buildFileAuditIndex(
            'src/constants/limits.ts',
            'export const TIMEOUT = 5000; export const RETRIES = 3;',
        );
        expect(constIndex.role).toBe('config_constant');

        const fileMap = new Map([
            ['src/a.ts', 'import { b } from "./b"; export const a = 1;'],
            ['src/b.ts', 'import { c } from "./c"; export const b = 2;'],
            ['src/c.ts', 'export const c = 3;'],
        ]);
        const batchEntries = store.batchIndex(fileMap);
        expect(batchEntries).toHaveLength(3);
        expect(store.size).toBe(3);
        const bEntry = store.get('src/b.ts');
        expect(bEntry).toBeDefined();
        expect(bEntry?.deps.fanOut).toBe(1);
    });

    it('resolves explicit PROJECT/DOMAIN/CHANGESET scopes and blast-radius safety fallback', () => {
        const store = new PreflightAuditIndexStore();
        const sampleFiles = new Map([
            ['src/feature/a.ts', 'export const a = 1;'],
            ['src/feature/b.ts', 'export const b = 2;'],
            ['src/constants/shared.ts', 'export const PI = 3.14;'],
            ['package.json', '{"name":"demo"}'],
        ]);
        store.batchIndex(sampleFiles);
        const allFiles = Array.from(sampleFiles.keys());

        const explicitProject = decideAuditScope({
            explicitMode: 'PROJECT',
            allProjectFiles: allFiles,
            indexStore: store,
        });
        expect(explicitProject.mode).toBe('PROJECT');
        expect(explicitProject.selectedFilesCount).toBe(allFiles.length);

        const explicitDomain = decideAuditScope({
            explicitMode: 'DOMAIN',
            explicitDomain: 'constants',
            allProjectFiles: allFiles,
            indexStore: store,
        });
        expect(explicitDomain.mode).toBe('DOMAIN');
        expect(explicitDomain.domain).toBe('constants');
        expect(explicitDomain.targetFiles.some((file) => file.includes('constants'))).toBe(true);

        const diffDecision = decideAuditScope({
            diffFiles: ['src/feature/a.ts'],
            allProjectFiles: allFiles,
            indexStore: store,
        });
        expect(diffDecision.mode).toBe('CHANGESET');
        expect(diffDecision.targetFiles).toContain('src/feature/a.ts');
        expect(diffDecision.isFallbackFromRisk).toBe(false);

        const safetyFallback = decideAuditScope({
            diffFiles: ['src/feature/a.ts'],
            allProjectFiles: allFiles,
            indexStore: store,
            maxChangesetBlastRadius: 0,
        });
        expect(safetyFallback.mode).toBe('PROJECT');
        expect(safetyFallback.isFallbackFromRisk).toBe(true);
    });

    it('scores sparse analyzer activation with language filtering and pruning', () => {
        const store = new PreflightAuditIndexStore();
        const sampleFiles = new Map([
            ['src/core/engine.ts', 'export function run() { return 1; }'],
            ['src/scripts/tool.py', 'def run():\n    pass\n'],
            ['package.json', '{"key": "value"}'],
        ]);
        const entries = store.batchIndex(sampleFiles);

        const scopeDecision = decideAuditScope({
            explicitMode: 'CHANGESET',
            diffFiles: ['src/core/engine.ts'],
            allProjectFiles: Array.from(sampleFiles.keys()),
            indexStore: store,
        });

        const result = activateSparseAnalyzers(
            ['typescript-modern', 'python-modern', 'hygiene'],
            entries,
            scopeDecision,
            new Set(['src/core/engine.ts']),
            new Set(),
            0.35,
        );

        const engineAnalyzers = result.fileAnalyzerMap['src/core/engine.ts'] ?? [];
        expect(engineAnalyzers).toContain('typescript-modern');
        expect(engineAnalyzers).toContain('hygiene');
        expect(engineAnalyzers).not.toContain('python-modern');
        expect(result.skippedFiles).toContain('src/scripts/tool.py');
        expect(result.selectedFiles).toContain('src/core/engine.ts');
        expect(result.activatedAnalyzers).toContain('typescript-modern');
        expect(result.summaryText).toContain('Files Selected:');
    });

    it('partitions orthogonal review slices and manages SharedContextCache entries', () => {
        const cache = new SharedContextCache();
        const store = new PreflightAuditIndexStore();
        const files = new Map([
            ['src/core/syntax.ts', 'export const x = 1;'],
            ['src/core/logic.ts', 'export const y = 2;'],
            ['tests/unit/logic.test.ts', `${SAMPLE_WORK_CALL}("works", () => {});`],
        ]);
        const entries = store.batchIndex(files);

        const activation = {
            selectedFiles: Array.from(files.keys()),
            activatedAnalyzers: ['hygiene', 'complexity', 'test-modernity'],
            skippedAnalyzers: [],
            skippedFiles: [],
            activationRatio: 1.0,
            summaryText: 'All activated',
            fileAnalyzerMap: {
                'src/core/syntax.ts': ['hygiene'],
                'src/core/logic.ts': ['complexity'],
                'tests/unit/logic.test.ts': ['test-modernity'],
            },
            rationaleMap: {},
        };

        const partitionResult = partitionReviewSlices(activation, entries, 4);
        expect(partitionResult.slices.length).toBeGreaterThanOrEqual(2);
        expect(partitionResult.maxConcurrency).toBeLessThanOrEqual(4);

        const dummyAst = { type: 'Program', body: [] };
        const dummySymbols = ['x', 'y'];
        cache.setAst('src/core/syntax.ts', dummyAst);
        cache.setSymbols('src/core/syntax.ts', dummySymbols);

        expect(cache.hasAst('src/core/syntax.ts')).toBe(true);
        expect(cache.getAst('src/core/syntax.ts')).toBe(dummyAst);
        expect(cache.getSymbols('src/core/syntax.ts')).toEqual(dummySymbols);
        expect(cache.hasAst('src/core/logic.ts')).toBe(false);

        cache.clear();
        expect(cache.hasAst('src/core/syntax.ts')).toBe(false);
    });

    it('bounds progressive expansion via threshold sensitivity over caller graph', () => {
        const store = new PreflightAuditIndexStore();
        const files = new Map([
            ['src/a.ts', 'import { b } from "./b"; export const a = 1;'],
            ['src/b.ts', 'import { c } from "./c"; export const b = 2;'],
            ['src/c.ts', 'import { d } from "./d"; export const c = 3;'],
            ['src/d.ts', 'export const d = 4;'],
        ]);
        store.batchIndex(files);

        const tightResult = traceProgressiveExpansion(['src/d.ts'], store, {
            expansionThreshold: 0.99,
        });
        expect(tightResult.allAuditedFiles).toContain('src/d.ts');

        const permissiveResult = traceProgressiveExpansion(['src/d.ts'], store, {
            expansionThreshold: 0.05,
        });
        expect(permissiveResult.firstOrderNeighbors.length).toBeGreaterThanOrEqual(1);
        expect(permissiveResult.firstOrderNeighbors).toContain('src/c.ts');
        expect(permissiveResult.allAuditedFiles.length).toBeGreaterThanOrEqual(2);
    });

    it('deduplicates AuditBus findings and aggregates unique ELOC metrics', () => {
        const bus = new AuditBus();

        bus.emitFindings(buildAuditBusSampleEvents());

        bus.emitMetric({
            filePath: 'src/core/math.ts',
            physicalLines: 50,
            nonBlankLines: 40,
            eloc: 35,
        });

        const aggregated = bus.finalize();
        const syntaxFindings = aggregated.uniqueFindings.filter(
            (finding) => finding.rule === 'SYNTAX-ERR',
        );
        expect(syntaxFindings).toHaveLength(1);
        expect(syntaxFindings[0].occurrencesCount).toBe(2);
        expect(aggregated.totalEmittedFindings).toBe(3);
        expect(aggregated.uniqueFindings).toHaveLength(2);
        expect(aggregated.deduplicatedCount).toBe(1);
        expect(aggregated.findingsBySeverity.error).toBe(1);
        expect(aggregated.findingsBySeverity.warning).toBe(1);
        expect(aggregated.uniqueFilesAudited).toHaveLength(1);
        expect(aggregated.totalAuditedEloc).toBe(35);
    });

    it('prevents Bayesian score cliffs on CHANGESET scans while updating PROJECT baselines', () => {
        const baselineScore = 99.2;
        const totalRepoEloc = 50000;
        const localSliceScores = buildLocalSliceScores();

        const normalizedResult = normalizeScopeQuality({
            mode: 'CHANGESET',
            priorProjectMean: baselineScore,
            priorProjectConfidence: 0.95,
            sliceAfterScores: localSliceScores,
            elocAudited: 50,
            elocBlastRadius: 50,
            elocTotalProject: totalRepoEloc,
            elocSemantic: 40,
            averageEvidenceConfidence: 0.85,
        });

        const posteriorMean = normalizedResult.projectBaseline.mean;
        expect(posteriorMean).toBeGreaterThanOrEqual(99.0);
        expect(posteriorMean).toBeLessThanOrEqual(99.3);
        expect(normalizedResult.changesetDelta).toBeDefined();
        expect(normalizedResult.changesetDelta?.deltaQ).toBeLessThan(0);

        const [ciLower, ciUpper] = normalizedResult.projectBaseline.confidenceInterval95;
        expect(ciLower).toBeLessThanOrEqual(posteriorMean);
        expect(ciUpper).toBeGreaterThanOrEqual(posteriorMean);

        const projectResult = normalizeScopeQuality({
            mode: 'PROJECT',
            priorProjectMean: baselineScore,
            priorProjectConfidence: 0.95,
            sliceAfterScores: buildUniformDimensionScores(95),
            elocAudited: 48000,
            elocBlastRadius: 50000,
            elocTotalProject: totalRepoEloc,
            elocSemantic: 45000,
            averageEvidenceConfidence: 0.95,
        });

        expect(Math.abs(projectResult.projectBaseline.mean - 95.0)).toBeLessThan(1.0);
    });

    it('executes preflight plan and finalization end-to-end with parameter validation', async () => {
        const isolatedDir = fs.mkdtempSync(path.join(os.tmpdir(), 'preflight-e2e-'));
        try {
            const fileContents = new Map([
                ['src/app.ts', 'export function main() { return 0; }'],
                ['src/util.ts', 'export const id = (x: unknown) => x;'],
                ['tests/unit/app.test.ts', `${SAMPLE_WORK_CALL}("works", () => {});`],
            ]);
            const analyzers = ['typescript-modern', 'hygiene'];

            const plan = await executePreflightPlan({
                ledgerDir: isolatedDir,
                fileContents,
                availableAnalyzers: analyzers,
                diffFiles: ['src/app.ts'],
                explicitMode: 'CHANGESET',
                activationThreshold: 0.2,
            });

            expect(plan.scopeDecision.mode).toBe('CHANGESET');
            expect(plan.scopeDecision.targetFiles).toContain('src/app.ts');
            expect(plan.partitionResult.slices.length).toBeGreaterThan(0);
            expect(Object.isFrozen(plan)).toBe(true);

            const planOptions = {
                ledgerDir: isolatedDir,
                fileContents,
                availableAnalyzers: analyzers,
            };
            await expect(
                executePreflightPlan({ ...planOptions, activationThreshold: Number.NaN }),
            ).rejects.toThrow(/activationThreshold must be finite/);
            await expect(executePreflightPlan({ ...planOptions, maxWorkers: 1.5 })).rejects.toThrow(
                /maxWorkers must be an integer/,
            );

            const cleanScores = buildUniformDimensionScores(99);

            const outcome = await finalizeAuditSession({
                planResult: plan,
                reviewId: 'rev-e2e-1',
                commitHash: 'abcdef012345',
                priorProjectMean: 98.5,
                sliceAfterScores: cleanScores,
                elocSemantic: 10,
                ledgerDir: isolatedDir,
            });

            expect(outcome.gateVerdict.code).toBe('PASS_CHANGESET_LOCAL');
            expect(outcome.gateVerdict.pass).toBe(true);
            expect(outcome.mode).toBe('CHANGESET');
            expect(outcome.transparentReport.auditedEloc).toBeGreaterThanOrEqual(0);
            expect(Object.isFrozen(outcome)).toBe(true);
        } finally {
            rmSyncWithRetry(isolatedDir);
        }
    });
});
