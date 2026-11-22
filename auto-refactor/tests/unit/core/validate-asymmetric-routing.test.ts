/**
 * Verifies the asymmetric audit scanning engine end to end: diff classification, sparse MoE
 * routing, FastTrack foreground audit, DeepTrack cycle escalation, LoadGovernor scale policies,
 * archetype sparse reviewer activation on `scan()`, and disaggregated prefill/decode serving.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import type { ScanConfig } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const {
    scan,
    classifyDiff,
    routeDiffToAnalyzers,
    detectProjectArchetype,
    routeArchetypeToAnalyzers,
    ARCHETYPE_ANALYZER_MATRIX,
    Scanner,
    executeDualTrack,
    EscalationChannel,
    LoadGovernor,
    detectDependencyCycles,
    detectDependencyCyclesAsync,
    SHARED_EXPERTS,
    LANGUAGE_EXCLUSIVE_ANALYZERS,
    ALL_LANGUAGE_SPECIFIC_ANALYZERS,
    ModuleDependencyGraph,
    handleAsymmetricScan,
    handleSliceAudit,
    createDaemonContext,
    WorkerPoolManager,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const createdRoots: string[] = [];

function createScratchDir(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
    createdRoots.push(dir);
    return dir;
}

function deployFiles(baseDir: string, files: Record<string, string>): string {
    for (const [relPath, content] of Object.entries(files)) {
        const fullPath = path.join(baseDir, relPath);
        fs.mkdirSync(path.dirname(fullPath), { recursive: true });
        fs.writeFileSync(fullPath, content, 'utf8');
    }
    return baseDir;
}

function createBaseScanner() {
    return new Scanner({
        root: process.cwd(),
        include: ['src/**/*.ts'],
        exclude: ['**/node_modules/**'],
        analyzers: {
            constants: { enabled: true },
            complexity: { enabled: true },
            comments: { enabled: true },
            secrets: { enabled: true },
            architecture: { enabled: true },
            'dependency-graph': { enabled: true },
        },
    } as unknown as ScanConfig);
}

afterAll(() => {
    for (const root of createdRoots) {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('asymmetric audit scanning engine and MoE routing', () => {
    it('classifies semantic diff categories, languages, confidence tiers, and deletion guards', () => {
        const litClass = classifyDiff(
            'const TIMEOUT = 1000;',
            'const TIMEOUT = 5000;',
            'src/config.ts',
        );
        expect(litClass.categories.has('LITERAL_ONLY')).toBe(true);
        expect(litClass.isDocOnly).toBe(false);

        const cfClass = classifyDiff(
            'function run() { doWork(); }',
            'function run() { if (ready) doWork(); else throw new Error(); }',
            'src/worker.ts',
        );
        expect(cfClass.categories.has('CONTROL_FLOW')).toBe(true);

        const impClass = classifyDiff(
            'import { a } from "./a";',
            'import { a } from "./a";\nimport { b } from "./b";',
            'src/module.ts',
        );
        expect(impClass.categories.has('IMPORT_EXPORT')).toBe(true);

        const docClass = classifyDiff(
            '// old doc\nfunction a() {}',
            '// updated documentation explanation\nfunction a() {}',
            'src/doc.ts',
        );
        expect(docClass.isDocOnly).toBe(true);
        expect(docClass.categories.has('COMMENT_DOC_ONLY')).toBe(true);

        const tsClass = classifyDiff('const A = 1;', 'const A = 2;', 'src/index.ts');
        expect(tsClass.language).toBe('typescript');
        expect(tsClass.confidenceTier).toBe('HIGH');
        expect(classifyDiff('', 'name: demo\n', 'config.YAML').language).toBe('yaml');
        expect(classifyDiff('', 'export const v = 1;', 'src/demo.mts').language).toBe('typescript');

        const pyClass = classifyDiff('x = 1', 'import os\nx = 2', 'app/main.py');
        expect(pyClass.language).toBe('python');
        expect(pyClass.confidenceTier).toBe('LOW');

        const delClass = classifyDiff('if (!auth) throw new Error();', '', 'src/auth.ts');
        expect(delClass.hasDeletion).toBe(true);
        expect(delClass.signals.has('DELETION')).toBe(true);
        expect(delClass.isDocOnly).toBe(false);
        expect(delClass.categories.has('CONTROL_FLOW')).toBe(true);
        expect(delClass.confidenceTier).toBe('LOW');
    });

    it('routes diffs sparsely with shared experts, language gating, and top-k overflow caps', () => {
        const litClass = classifyDiff(
            'const TIMEOUT = 1000;',
            'const TIMEOUT = 5000;',
            'src/config.ts',
        );
        const routeLit = routeDiffToAnalyzers(litClass);
        expect(routeLit.activeAnalyzers.has('constants')).toBe(true);
        expect(routeLit.activeAnalyzers.has('secrets')).toBe(true);
        expect(routeLit.activeAnalyzers.has('hygiene')).toBe(true);
        expect(routeLit.activeAnalyzers.has('complexity')).toBe(false);
        expect(routeLit.activeAnalyzers.has('architecture')).toBe(false);
        expect(routeLit.activationRatio).toBeLessThanOrEqual(0.25);

        expect(SHARED_EXPERTS).toContain('hygiene');
        expect(SHARED_EXPERTS).toContain('constants');
        expect(LANGUAGE_EXCLUSIVE_ANALYZERS.typescript).toContain('ts-modern');
        expect(ALL_LANGUAGE_SPECIFIC_ANALYZERS.length).toBeGreaterThanOrEqual(4);

        const routeTs = routeDiffToAnalyzers(
            classifyDiff('const A = 1;', 'const A = 2;', 'src/index.ts'),
        );
        expect(routeTs.activeAnalyzers.has('python-modern')).toBe(false);
        expect(routeTs.activeAnalyzers.has('rust-modern')).toBe(false);
        expect(routeTs.activeAnalyzers.has('gdscript-modern')).toBe(false);

        const routePy = routeDiffToAnalyzers(
            classifyDiff('x = 1', 'import os\nx = 2', 'app/main.py'),
        );
        expect(routePy.activeAnalyzers.has('typescript-modern')).toBe(false);
        expect(routePy.activeAnalyzers.has('rust-modern')).toBe(false);
        expect(routePy.activeAnalyzers.has('gdscript-modern')).toBe(false);

        const routeDoc = routeDiffToAnalyzers(
            classifyDiff(
                '// old doc\nfunction a() {}',
                '// updated documentation explanation\nfunction a() {}',
                'src/doc.ts',
            ),
        );
        expect(routeDoc.activeAnalyzers.has('comments')).toBe(true);
        expect(routeDoc.activationRatio).toBeLessThanOrEqual(0.15);

        const multiDiff = classifyDiff(
            'import { oldFunc } from "./old";\nexport function run(x: number): number {\n  return x * 2;\n}',
            'import { newFunc, helper } from "./new";\n// updated doc comments\nexport function run(x: number, flag?: boolean): number {\n  if (flag) return helper(x);\n  return x * 2 + 100;\n}',
            'src/multi.ts',
        );
        const routeMulti = routeDiffToAnalyzers(multiDiff);
        expect(routeMulti.activeAnalyzers.size).toBeLessThanOrEqual(8);
        expect(routeMulti.activationRatio).toBeLessThanOrEqual(0.25);
        expect(routeMulti.overflowAnalyzers).toBeInstanceOf(Set);
        expect(routeMulti.overflowAnalyzers?.size ?? 0).toBeGreaterThan(0);
    });

    it('runs FastTrack deferred deep scheduling, speculative pass, review memory, and bounded opt-in', async () => {
        const scanner = createBaseScanner();
        let deepYields = 0;
        const deferred = await executeDualTrack(
            scanner,
            [{ filePath: 'config.yaml', oldContent: '', newContent: 'name: demo\n' }],
            {
                deferDeep: true,
                loadGovernor: {
                    yieldEventLoop: async () => {
                        deepYields++;
                    },
                } as unknown as InstanceType<typeof LoadGovernor>,
            },
        );
        expect(deferred.fastVerdict.sparseRouting['config.yaml']).toBeDefined();
        expect(deepYields).toBe(0);
        const deferredDeep = deferred.deepPromise;
        expect(deferred.deepPromise).toBe(deferredDeep);
        await deferredDeep;
        expect(deepYields).toBeGreaterThan(0);

        const testFile = 'src/test_sample.ts';
        const initialContent =
            'export function calculate(a: number): number {\n  return a * 2;\n}\n';
        const updatedContent =
            'export function calculate(a: number): number {\n  // updated logic\n  return a * 100;\n}\n';

        const dualTrackExec = await executeDualTrack(scanner, [
            { filePath: testFile, oldContent: initialContent, newContent: updatedContent },
        ]);
        expect(dualTrackExec.fastVerdict.status).toBe('SPECULATIVE_PASSED');
        expect(dualTrackExec.fastVerdict.score.compositeScore).toBeGreaterThan(70);
        expect(dualTrackExec.fastVerdict.agentGuidancePrompt).toBeTruthy();

        const memRecord = scanner.getReviewMemory().get(testFile);
        expect(memRecord?.status).toBe('APPROVED');

        const boundedExec = await executeDualTrack(
            scanner,
            [{ filePath: testFile, oldContent: initialContent, newContent: updatedContent }],
            { replayBoundedFastTrack: true },
        );
        expect(boundedExec.fastVerdict.status).toBe('SPECULATIVE_PASSED');
    });

    it('escalates circular dependencies in DeepTrack and downgrades ReviewMemory to REJECTED', async () => {
        const scanner = createBaseScanner();
        const channel = new EscalationChannel();
        let escalationReceived = false;
        const unsubscribe = channel.subscribe(() => {
            escalationReceived = true;
        });

        const graph = new ModuleDependencyGraph();
        graph.registerFromContent('src/modA.ts', 'import { b } from "./modB"; export const a = 1;');
        graph.registerFromContent('src/modB.ts', 'import { a } from "./modA"; export const b = 2;');

        const cycles = detectDependencyCycles(graph);
        expect(cycles.length).toBeGreaterThan(0);

        const cycleExec = await executeDualTrack(
            scanner,
            [
                {
                    filePath: 'src/modA.ts',
                    oldContent: 'export const a = 1;',
                    newContent: 'import { b } from "./modB"; export const a = 1;',
                },
            ],
            { escalationChannel: channel, graph },
        );
        const deepVerdict = await cycleExec.deepPromise;

        expect(deepVerdict.status).toBe('ESCALATED');
        expect(escalationReceived).toBe(true);
        expect(channel.hasBreaches()).toBe(true);
        unsubscribe();
        channel.drain();

        const asyncCycles = await detectDependencyCyclesAsync(graph, ['src/modA.ts']);
        expect(asyncCycles).toHaveLength(cycles.length);

        const modARecord = scanner.getReviewMemory().get('src/modA.ts');
        expect(modARecord?.status).toBe('REJECTED');
        expect(modARecord?.contaminationReason).toBeTruthy();
    });

    it('steers concurrency policies by scale grade via LoadGovernor', () => {
        const governor = new LoadGovernor(500, 400);
        expect(governor.getScaleGrade(20)).toBe('MICRO');
        expect(governor.getScaleGrade(200)).toBe('STANDARD');
        expect(governor.getScaleGrade(2500)).toBe('ENTERPRISE');
        expect(governor.getScaleGrade(10000)).toBe('MASSIVE');

        const microPolicy = governor.evaluatePolicy(20);
        expect(microPolicy.scaleGrade).toBe('MICRO');
        expect(microPolicy.maxDeepConcurrency).toBe(1);

        const entPolicy = governor.evaluatePolicy(3000);
        expect(entPolicy.scaleGrade).toBe('ENTERPRISE');
    });

    it('activates archetype-specific sparse reviewers across demo, web, game, and library scans', async () => {
        expect(typeof detectProjectArchetype).toBe('function');
        expect(ARCHETYPE_ANALYZER_MATRIX.demo).toContain('constants');

        const demoRoute = routeArchetypeToAnalyzers('demo');
        const webRoute = routeArchetypeToAnalyzers('web');
        const gameRoute = routeArchetypeToAnalyzers('game');
        const libRoute = routeArchetypeToAnalyzers('library');

        expect(demoRoute.activeAnalyzers.has('constants')).toBe(true);
        expect(demoRoute.activeAnalyzers.has('architecture')).toBe(false);
        expect(webRoute.activeAnalyzers.has('security')).toBe(true);
        expect(gameRoute.activeAnalyzers.has('gdscript-modern')).toBe(true);
        expect(libRoute.activeAnalyzers.has('architecture')).toBe(true);
        expect(libRoute.activeAnalyzers.has('dependency-graph')).toBe(true);

        const keyOf = (r: ReturnType<typeof routeArchetypeToAnalyzers>) =>
            Array.from(r.activeAnalyzers).sort().join(',');
        expect(keyOf(demoRoute)).not.toBe(keyOf(webRoute));
        expect(keyOf(webRoute)).not.toBe(keyOf(gameRoute));
        expect(keyOf(gameRoute)).not.toBe(keyOf(libRoute));

        const tmpRoot = createScratchDir('archetype-scan-');
        const demoDir = deployFiles(path.join(tmpRoot, 'sample_demo_project'), {
            'src/index.ts': 'export const DEMO = 1;\n',
        });
        const demoReport = await scan({
            root: demoDir,
            cache: false,
            workers: 1,
            logLevel: 'silent',
        });
        expect(demoReport.summary.activatedReviewers?.archetype).toBe('demo');
        expect(demoReport.summary.activatedReviewers?.active).toContain('constants');
        expect(demoReport.summary.activatedReviewers?.active).not.toContain('architecture');

        const webDir = deployFiles(path.join(tmpRoot, 'web_app'), {
            'package.json': JSON.stringify({ name: 'web', dependencies: { express: '^4.18.0' } }),
            'src/server.ts': 'export function app() {}\n',
        });
        const webReport = await scan({
            root: webDir,
            cache: false,
            workers: 1,
            logLevel: 'silent',
        });
        expect(webReport.summary.activatedReviewers?.archetype).toBe('web');
        expect(webReport.summary.activatedReviewers?.active).toContain('security');

        const gameDir = deployFiles(path.join(tmpRoot, 'game_project'), {
            'project.godot': 'config_version=5\n',
            'scripts/player.gd': 'extends Node\nfunc _ready():\n\tpass\n',
        });
        const gameReport = await scan({
            root: gameDir,
            cache: false,
            workers: 1,
            logLevel: 'silent',
        });
        expect(gameReport.summary.activatedReviewers?.archetype).toBe('game');
        expect(gameReport.summary.activatedReviewers?.active).toContain('gdscript-modern');

        const libDir = deployFiles(path.join(tmpRoot, 'my_lib'), {
            'package.json': JSON.stringify({ name: 'my-lib', main: 'dist/index.js' }),
            'src/index.ts': 'export function lib() {}\n',
        });
        const libReport = await scan({
            root: libDir,
            cache: false,
            workers: 1,
            logLevel: 'silent',
        });
        expect(libReport.summary.activatedReviewers?.archetype).toBe('library');
        expect(libReport.summary.activatedReviewers?.active).toContain('architecture');
        expect(libReport.summary.activatedReviewers?.active).toContain('dependency-graph');

        const sparseReport = await scan({
            root: demoDir,
            sparseRouting: true,
            cache: false,
            workers: 1,
            logLevel: 'silent',
        } as Parameters<typeof scan>[0]);
        expect(sparseReport.summary.activatedReviewers?.archetype).toBe('demo');
    });

    it('supports disaggregated slice/prefill/decode serving and tiered analyzer pool residency', async () => {
        const sliceAuditResult = await handleSliceAudit(
            'src/math.ts',
            'export function add(a: number, b: number): number { return a + b; }',
            'export function add(a: number, b: number, c?: number): number { return a + b + (c || 0); }',
            [1],
        );
        expect(sliceAuditResult.slices.length).toBeGreaterThan(0);
        expect(sliceAuditResult.slices[0].symbolName).toBe('add');

        const daemonContext = createDaemonContext();
        const daemonConfig = {
            root: process.cwd(),
            include: ['src/**/*.ts'],
            analyzers: {
                constants: { enabled: true },
                hygiene: { enabled: true },
            },
        } as unknown as ScanConfig;
        const daemonInputs = [
            {
                filePath: 'src/demo.ts',
                oldContent: 'const MSG = "hello";\n',
                newContent: 'const MSG = "world";\n',
                lineBounds: [1, 2] as const,
            },
        ];

        const prefillResult = await handleAsymmetricScan(
            daemonContext,
            daemonConfig,
            daemonInputs,
            {
                prefillOnly: true,
            },
        );
        expect(prefillResult.fastVerdict.status).toBe('SPECULATIVE_PASSED');
        expect(prefillResult.deepStatus).toBe('SKIPPED');

        const fullResult = await handleAsymmetricScan(daemonContext, daemonConfig, daemonInputs, {
            prefillOnly: false,
        });
        expect(fullResult.fastVerdict.status).toBe('SPECULATIVE_PASSED');
        expect(fullResult.deepStatus).toBe('CONFIRMED');

        const pool = new WorkerPoolManager({ maxConcurrency: 2 });
        const hotObj = { kind: 'hot-constants' };
        pool.releaseTieredAnalyzer('constants', hotObj, true);
        expect(pool.acquireTieredAnalyzer('constants', true, () => ({ kind: 'fresh' }))).toBe(
            hotObj,
        );

        const coldObj = { kind: 'cold-concurrency' };
        pool.releaseTieredAnalyzer('concurrency', coldObj, false);
        const acquiredCold = pool.acquireTieredAnalyzer('concurrency', false, () => ({
            kind: 'fresh-cold',
        }));
        expect(acquiredCold.kind).toBe('fresh-cold');
    });
});
