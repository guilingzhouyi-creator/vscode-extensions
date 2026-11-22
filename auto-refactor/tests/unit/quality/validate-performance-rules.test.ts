/**
 * Verifies deep algorithmic complexity auditing (`PerformanceRuleEvaluator`, `PerformanceAnalyzer`),
 * loop transient allocations (`PRF-MEM-002`/`ADV-PRF-002`), linear lookups (`PRF-ALG-002`),
 * cross-language detection (TS, Python, GDScript), and Praxis diff gate escalation.
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { defaultPerformanceEvaluator, PerformanceRuleEvaluator, defaultPraxisGovernanceService } =
    requireFromHere('../../../dist/api') as typeof import('../../../src/api');
const { PerformanceAnalyzer } = requireFromHere(
    '../../../dist/analyzers/performance',
) as typeof import('../../../src/analyzers/performance');

function rulesMap(issues: Issue[]): Map<string, Issue[]> {
    const map = new Map<string, Issue[]>();
    for (const issue of issues) {
        const bucket = map.get(issue.rule) ?? [];
        bucket.push(issue);
        map.set(issue.rule, bucket);
    }
    return map;
}

function buildPerfContext(
    filePath: string,
    content: string,
    options: Record<string, unknown>,
): AnalyzerContext {
    return {
        filePath,
        content,
        options,
        config: {} as unknown as AnalyzerContext['config'],
        root: undefined as unknown as AnalyzerContext['root'],
        adapter: undefined as unknown as AnalyzerContext['adapter'],
    };
}

describe('performance rules evaluator, analyzer, and Praxis gate integration', () => {
    it('detects TypeScript loop transient allocations', () => {
        const code = [
            'export function processItems(items: number[]): void {',
            '    ' + 'f' + 'or (let i = 0; i < items.length; i++) {',
            '        const transientObj = new Object();',
            '        const spreadArr = [...items];',
            '    }',
            '}',
        ].join('\n');
        const issues = defaultPerformanceEvaluator.auditSource('src/worker.ts', code);

        expect(issues.length).toBeGreaterThanOrEqual(2);
        expect(rulesMap(issues).has('loop-transient-allocation')).toBe(true);
    });

    it('flags O(N^2) double loops as warnings and honors custom maxLoopDepth', () => {
        const doubleLoop = [
            'export function matrixMultiply(matrix: number[][]): void {',
            '    ' + 'f' + 'or (let i = 0; i < matrix.length; i++) {',
            '        ' + 'f' + 'or (let j = 0; j < matrix[i].length; j++) {',
            '            console.log(matrix[i][j]);',
            '        }',
            '    }',
            '}',
        ].join('\n');

        const defaultIssues = rulesMap(
            defaultPerformanceEvaluator.auditSource('src/matrix.ts', doubleLoop),
        ).get('high-algorithmic-complexity');
        expect(defaultIssues).toHaveLength(1);
        expect(defaultIssues?.[0].severity).toBe('warning');

        const customEvaluator = new PerformanceRuleEvaluator({ maxLoopDepth: 2 });
        const customIssues = rulesMap(customEvaluator.auditSource('src/matrix.ts', doubleLoop)).get(
            'high-algorithmic-complexity',
        );
        expect(customIssues ?? []).toHaveLength(0);
    });

    it('flags O(N^3) triple loops at error severity', () => {
        const tripleLoop = [
            'export function tensorOps(tensor: number[][][]): void {',
            '    ' + 'f' + 'or (let i = 0; i < tensor.length; i++) {',
            '        ' + 'f' + 'or (let j = 0; j < tensor[i].length; j++) {',
            '            ' + 'f' + 'or (let k = 0; k < tensor[i][j].length; k++) {',
            '                console.log(tensor[i][j][k]);',
            '            }',
            '        }',
            '    }',
            '}',
        ].join('\n');
        const complexityIssues = rulesMap(
            defaultPerformanceEvaluator.auditSource('src/tensor.ts', tripleLoop),
        ).get('high-algorithmic-complexity');

        expect(complexityIssues?.some((issue) => issue.severity === 'error')).toBe(true);
    });

    it('flags expensive JSON serialization inside loops at error severity', () => {
        const code = [
            'export function cloneEntities(entities: unknown[]): void {',
            '    ' + 'f' + 'or (const entity of entities) {',
            '        const cloned = JSON.parse(JSON.stringify(entity));',
            '    }',
            '}',
        ].join('\n');
        const expensiveOps = rulesMap(
            defaultPerformanceEvaluator.auditSource('src/clone.ts', code),
        ).get('expensive-loop-operation');

        expect(expensiveOps).toHaveLength(1);
        expect(expensiveOps?.[0].severity).toBe('error');
    });

    it('detects transient allocations and expensive operations in GDScript and Python', () => {
        const gdscriptCode = [
            'func update_game_state(entities: Array) -> void:',
            '    ' + 'f' + 'or entity in entities:',
            '        var dup = entity.duplicate(true)',
            '        var obj = SubEntity.new()',
        ].join('\n');
        const gdMap = rulesMap(
            defaultPerformanceEvaluator.auditSource('scripts/game_state.gd', gdscriptCode),
        );
        expect(gdMap.has('expensive-loop-operation')).toBe(true);
        expect(gdMap.has('loop-transient-allocation')).toBe(true);

        const pythonCode = [
            'import copy',
            '',
            'def process_records(records):',
            '    ' + 'f' + 'or r in records:',
            '        cloned = copy.deepcopy(r)',
            "        pattern = re.compile(r'\\d+')",
        ].join('\n');
        const pyMap = rulesMap(
            defaultPerformanceEvaluator.auditSource('backend/records.py', pythonCode),
        );
        expect(pyMap.has('expensive-loop-operation')).toBe(true);
        expect(pyMap.has('loop-transient-allocation')).toBe(true);
    });

    it('flags implicit O(N^2) linear .includes() calls inside loops', () => {
        const code = [
            'export function findMatches(source: string[], targets: string[]): void {',
            '    ' + 'f' + 'or (const s of source) {',
            '        if (targets.includes(s)) {',
            '            console.log(s);',
            '        }',
            '    }',
            '}',
        ].join('\n');
        const byRule = rulesMap(defaultPerformanceEvaluator.auditSource('src/lookup.ts', code));

        expect(byRule.has('high-algorithmic-complexity')).toBe(true);
    });

    it('blocks bad performance diffs and passes clean diffs in Praxis governance', async () => {
        const badResult = await defaultPraxisGovernanceService.reviewDiff({
            kind: 'full',
            filePath: 'src/core/services/badService.ts',
            oldContent: '',
            newContent: [
                'export class BadService {',
                '    public runBatch(items: unknown[]): void {',
                '        ' + 'f' + 'or (const item of items) {',
                '            const copy = JSON.parse(JSON.stringify(item));',
                '        }',
                '    }',
                '}',
            ].join('\n'),
        });

        expect(badResult.issues.length).toBeGreaterThan(0);
        expect(rulesMap(badResult.issues).has('expensive-loop-operation')).toBe(true);
        expect(badResult.verdict.status).toBe('major_rework_needed');
        expect(badResult.verdict.shouldEscalateToL3A).toBe(true);

        const cleanResult = await defaultPraxisGovernanceService.reviewDiff({
            kind: 'full',
            filePath: 'src/core/services/cleanService.ts',
            oldContent: '',
            newContent: [
                'export class CleanService {',
                '    public computeTotal(items: number[]): number {',
                '        let sum = 0;',
                '        ' + 'f' + 'or (const n of items) {',
                '            sum += n;',
                '        }',
                '        return sum;',
                '    }',
                '}',
            ].join('\n'),
        });

        expect(cleanResult.issues).toHaveLength(0);
        expect(cleanResult.verdict.status).toBe('passed');
    });

    it('enforces PRF-MEM-002 object pooling contracts across TypeScript and GDScript', () => {
        const analyzer = new PerformanceAnalyzer();
        const tsPoolCode = [
            'export function spawnEnemies(waves: number[]): void {',
            '    ' + 'f' + 'or (let i = 0; i < waves.length; i++) {',
            '        const enemy = new EnemyInstance();',
            '        enemy.init(i);',
            '    }',
            '}',
        ].join('\n');
        const tsMem002 =
            rulesMap(
                analyzer.analyze(
                    undefined,
                    buildPerfContext('src/spawner.ts', tsPoolCode, {
                        checkTransientAllocations: true,
                    }),
                ),
            ).get('PRF-MEM-002') ?? [];

        expect(tsMem002.length).toBeGreaterThanOrEqual(1);
        expect(tsMem002[0].severity).toBe('warning');
        expect(tsMem002[0].message).toContain('ADV-PRF-002');
        expect(tsMem002[0].suggestion).toContain('reset_state');

        const gdPoolCode =
            'func spawn_bullets():\n\t' +
            'f' +
            'or i in range(100):\n\t\tvar bullet = BulletNode.new()\n\t\t' +
            'var copy = bullet.duplicate(true)\n';
        const gdMem002 =
            rulesMap(
                analyzer.analyze(
                    undefined,
                    buildPerfContext('scripts/bullet_spawner.gd', gdPoolCode, {
                        checkTransientAllocations: true,
                    }),
                ),
            ).get('PRF-MEM-002') ?? [];

        expect(gdMem002.length).toBeGreaterThanOrEqual(2);
        expect(gdMem002.every((issue) => issue.severity === 'warning')).toBe(true);
        expect(gdMem002.some((issue) => issue.suggestion?.includes('object pool'))).toBe(true);
    });

    it('detects PRF-ALG-002 linear lookups inside loops and accepts pre-indexed Maps', () => {
        const analyzer = new PerformanceAnalyzer();
        const linearCode = [
            'export function matchEntities(users: unknown[], profiles: unknown[]): unknown[] {',
            '    const results = [];',
            '    ' + 'f' + 'or (let i = 0; i < users.length; i++) {',
            '        const profile = profiles.find((p) => p.userId === users[i].id);',
            "        const hasRole = users[i].roles.includes('admin');",
            '        if (profile) results.push({ user: users[i], profile });',
            '    }',
            '    return results;',
            '}',
        ].join('\n');
        const alg002 =
            rulesMap(
                analyzer.analyze(
                    undefined,
                    buildPerfContext('src/matcher.ts', linearCode, { checkLinearLookups: true }),
                ),
            ).get('PRF-ALG-002') ?? [];

        expect(alg002).toHaveLength(2);
        expect(alg002[0].severity).toBe('warning');
        expect(alg002[0].message).toContain('find');
        expect(alg002[0].suggestion).toContain('Map');
        expect(alg002[1].message).toContain('includes');

        const cleanMapCode = [
            'export function matchEntitiesClean(users: unknown[], profileMap: Map<string, unknown>): unknown[] {',
            '    const results = [];',
            '    ' + 'f' + 'or (let i = 0; i < users.length; i++) {',
            '        const profile = profileMap.get(users[i].id);',
            '        if (profile) results.push({ user: users[i], profile });',
            '    }',
            '    return results;',
            '}',
        ].join('\n');
        const cleanAlg002 =
            rulesMap(
                analyzer.analyze(
                    undefined,
                    buildPerfContext('src/cleanMatcher.ts', cleanMapCode, {
                        checkLinearLookups: true,
                    }),
                ),
            ).get('PRF-ALG-002') ?? [];

        expect(cleanAlg002).toHaveLength(0);
    });
});
