/**
 * Verifies project-level comment language profiling (`ProjectCommentProfiler`),
 * effective comment density (ECD-C), anti-gaming detection, semantic duty mismatch detection,
 * and `CommentAnalyzer` governance rules (`CMT-{LNG-001,LNG-002,VMD-001,INT-001}`).
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { AnalyzerContext } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const {
    defaultProjectCommentProfiler,
    evaluateEffectiveCommentDensity,
    matchCommentCodeDuty,
    detectScoreGaming,
    CommentAnalyzer,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

function buildCommentContext(
    filePath: string,
    content: string,
    options: Record<string, unknown>,
): AnalyzerContext {
    return {
        filePath,
        content,
        options,
        config: { commentLevel: 'standard' } as unknown as AnalyzerContext['config'],
        root: undefined as unknown as AnalyzerContext['root'],
        adapter: undefined as unknown as AnalyzerContext['adapter'],
    };
}

describe('comment governance, ECD-C density, and semantic duty validation', () => {
    it('profiles CJK/Latin comment ratios and dominant project conventions', () => {
        const enSource = [
            '/**',
            ' * Architectural Role: High performance in-memory LRU cache manager with eviction policies.',
            ' * Dependencies & Triggers: Consumes node memory buffer and timing primitives directly.',
            ' * Responsibilities: Maintain fast key-value lookups with strictly bounded memory capacity.',
            ' * Contract Invariants: Thread-safe, non-null keys, synchronous cache eviction and bounded storage.',
            ' */',
            'export class MemoryCache {}',
        ].join('\n');
        const enDist = defaultProjectCommentProfiler.profileSingleFile(enSource);

        expect(enDist.dominantLanguage).toBe('en');
        expect(enDist.latinRatio).toBeGreaterThanOrEqual(0.9);
        expect(enDist.cjkChars).toBe(0);

        const zhSource = [
            '/**',
            ' * 架构定位：内存级最近最少使用缓存管理器。',
            ' * 依赖与触发：消费基础内存缓冲区。',
            ' * 核心职责：维护高吞吐键值对快速查找并提供上限容量保护。',
            ' */',
            'export class MemoryCacheZh {}',
        ].join('\n');
        const zhDist = defaultProjectCommentProfiler.profileSingleFile(zhSource);

        expect(zhDist.dominantLanguage).toBe('zh-CN');
        expect(zhDist.cjkRatio).toBeGreaterThanOrEqual(0.85);

        const fileMap = new Map([
            ['src/core/cache.ts', enSource],
            ['src/core/store.ts', enSource],
            ['src/utils/math.ts', enSource],
            ['src/utils/algo.ts', enSource],
            ['src/compat/legacy.ts', zhSource],
        ]);
        const profile = defaultProjectCommentProfiler.profileProject(fileMap);

        expect(profile.totalFilesScanned).toBe(fileMap.size);
        expect(profile.globalDominantLanguage).toBe('en');
        expect(profile.overallDistribution.latinRatio).toBeGreaterThan(0.65);
    });

    it('rewards design rationales in ECD-C and flags water-logging in anti-gaming', () => {
        const highQualitySource = [
            '/**',
            ' * Why this is needed: We use a bounded ring buffer instead of a dynamic array',
            ' * because allocation pauses during GC hurt real-time audio latency.',
            ' * Invariant: Never throws under memory pressure; drops oldest frame when full.',
            ' * @param capacity Maximum number of buffer slots',
            ' * @returns Initialized ring buffer instance',
            ' */',
            'export function createRingBuffer(capacity: number) { return { capacity }; }',
        ].join('\n');
        const highMetrics = evaluateEffectiveCommentDensity(highQualitySource);

        expect(highMetrics.hasWaterLogging).toBe(false);
        expect(highMetrics.effectiveCommentRatio).toBeGreaterThanOrEqual(0.75);
        expect(highMetrics.categoryCounts.DESIGN_RATIONALE).toBeGreaterThanOrEqual(1);
        expect(highMetrics.categoryCounts.INVARIANT_BOUNDARY).toBeGreaterThanOrEqual(1);
        expect(highMetrics.categoryCounts.API_CONTRACT).toBeGreaterThanOrEqual(2);

        const waterLoggedSource = [
            '// get user id',
            'export function getUserId() { return 1; }',
            '',
            '// set user name',
            'export function setUserName(name: string) {}',
            '',
            '// return true',
            'export function isReady() { return true; }',
            '',
            '// todo: implement',
            'export function nextStep() {}',
            '',
            '// placeholder',
            'export function finalize() {}',
        ].join('\n');
        const waterMetrics = evaluateEffectiveCommentDensity(waterLoggedSource);

        expect(waterMetrics.hasWaterLogging).toBe(true);
        expect(waterMetrics.effectiveCommentRatio).toBeLessThan(0.4);
        expect(waterMetrics.categoryCounts.TRIVIAL_TRANSLATION).toBeGreaterThanOrEqual(2);
        expect(waterMetrics.categoryCounts.WATER_LOGGING).toBeGreaterThanOrEqual(2);

        const antiGaming = detectScoreGaming('src/sample.ts', waterLoggedSource);
        expect(antiGaming.hasGaming).toBe(true);
        expect(antiGaming.gamingKinds).toContain('tautological_comment_padding');
        expect(antiGaming.gamingPenalty).toBeGreaterThanOrEqual(10);
    });

    it('detects semantic contradictions between pure doc claims and side effects', () => {
        const docClaim =
            '/** Pure utility function with zero side effects; strictly read-only calculation. */';
        const mutationCode = [
            'export function computeTotals(items: unknown[]) {',
            '    this.lastProcessed = Date.now();',
            '    items.push({ processed: true });',
            '    return items.length;',
            '}',
        ].join('\n');
        const mismatches = matchCommentCodeDuty('computeTotals', docClaim, mutationCode, 10);

        expect(mismatches).toHaveLength(1);
        expect(mismatches[0].claimedContract).toBe('pure_function');
        expect(mismatches[0].message).toContain('side effects');
    });

    it('emits CMT-LNG-001 when diverging from configured language and stays silent when unset', () => {
        const analyzer = new CommentAnalyzer();
        const zhDivergentFile = [
            '/**',
            ' * 这是一个完全用中文书写的核心模块。',
            ' * 详细描述了所有的实现细节和内部数据结构说明。',
            ' */',
            'export function executeWork() {}',
        ].join('\n');

        const issuesLng = analyzer.analyze(
            undefined,
            buildCommentContext('src/core/worker.ts', zhDivergentFile, {
                enableLanguageGovernance: true,
                targetDominantLanguage: 'en',
            }),
        );
        const lngIssue = issuesLng.find((issue) => issue.rule === 'CMT-LNG-001');
        expect(lngIssue).toBeDefined();
        expect(lngIssue?.message).toContain('diverges from dominant project convention [en]');

        const issuesStandaloneZh = analyzer.analyze(
            undefined,
            buildCommentContext('src/core/worker_zh.ts', zhDivergentFile, {
                enableLanguageGovernance: true,
            }),
        );
        expect(issuesStandaloneZh.some((issue) => issue.rule === 'CMT-LNG-001')).toBe(false);
    });

    it('emits CMT-LNG-002, CMT-VMD-001, and CMT-INT-001 in CommentAnalyzer', () => {
        const analyzer = new CommentAnalyzer();

        const mixedFile = [
            '// First line in English explaining basic concepts and architecture',
            '// 第二行完全是中文解释，没有任何英文词汇存在于本行之中',
            '// Another detailed sentence describing the algorithm and data structures',
            '// 第四行又是大量的纯中文说明文字，用来解释各种细节逻辑和流程',
            'export function mixedWork() {}',
        ].join('\n');
        const issuesMixed = analyzer.analyze(
            undefined,
            buildCommentContext('src/core/mixed.ts', mixedFile, {
                enableLanguageGovernance: true,
            }),
        );
        expect(issuesMixed.some((issue) => issue.rule === 'CMT-LNG-002')).toBe(true);

        const waterLogFile = [
            '// get count',
            'export function getCount() { return 1; }',
            '// get total',
            'export function getTotal() { return 2; }',
            '// todo',
            'export function run() {}',
            '// placeholder',
            'export function stop() {}',
        ].join('\n');
        const issuesVmd = analyzer.analyze(
            undefined,
            buildCommentContext('src/core/water.ts', waterLogFile, {
                enableDensityGovernance: true,
            }),
        );
        expect(issuesVmd.some((issue) => issue.rule === 'CMT-VMD-001')).toBe(true);

        const mismatchFile = [
            '// Pure utility function with zero mutations',
            'export function clearCache() {',
            '    this.cache = null;',
            '}',
        ].join('\n');
        const issuesInt = analyzer.analyze(
            undefined,
            buildCommentContext('src/core/mismatch.ts', mismatchFile, {
                enableSemanticDutyCheck: true,
            }),
        );
        expect(issuesInt.some((issue) => issue.rule === 'CMT-INT-001')).toBe(true);
    });
});
