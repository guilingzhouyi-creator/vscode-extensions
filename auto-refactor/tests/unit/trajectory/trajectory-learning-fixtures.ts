/**
 * Module: Test Fixtures — Trajectory Learning & Modernization Patterns
 * File Path: tests/unit/trajectory/trajectory-learning-fixtures.ts
 * Architecture Role: Provides typed Bad-to-Good trajectory cases (CASE-01..12), candidate
 *     matching snippets (CASE-14), and oscillation revision sequences (CASE-15) for Vitest.
 * Dependencies & Triggers: Imported by `trajectory-recipe-extraction.test.ts` and
 *     `trajectory-scoring-regression.test.ts`.
 * Responsibilities: Centralize deterministic code-evolution fixtures so tests assert all 12
 *     recipe categories without duplicated assertion blocks.
 * Exit Semantics & Design Rationale: Pure immutable data definitions with zero I/O.
 */

import type { PraxisTrajectoryLearningInput } from '../../../src/core/trajectory/recipe-types';
import { makeScore } from './trajectory-regression-fixtures';

/** Structured recipe-extraction test case definition. */
export interface RecipeCaseSpec {
    label: string;
    category: string;
    recipePrefix: string;
    expectedOps: readonly string[];
    input: PraxisTrajectoryLearningInput;
}

/** Shared HudMutationManager code with legacy shim retained (CASE-07 after / CASE-09 before). */
const HUD_SHIM_MANAGER_CODE = [
    'class HudMutationManager:',
    '    func apply_mutation_context(context: HudMutationContextDTO) -> bool:',
    '        if not context or not context.is_valid(): return false',
    '        return _execute_context(context)',
    '    func apply_mutation(source_id: String, target_id: String, channel_type: int, ' +
        'delta_amount: float, timestamp: int, extra_flags: Dictionary) -> bool:',
    '        var context = HudMutationContextDTO.from_stat_mutation(source_id, target_id, ' +
        'channel_type, delta_amount, timestamp, extra_flags)',
    '        return apply_mutation_context(context)',
].join('\n');

/** Twelve canonical Bad-to-Good recipe extraction fixtures (CASE-01..CASE-12). */
export const RECIPE_EXTRACTION_CASES: readonly RecipeCaseSpec[] = [
    {
        label: 'CASE-01 extract-method (REC-SPLIT)',
        category: 'extract-method',
        recipePrefix: 'REC-SPLIT-',
        expectedOps: ['split-function'],
        input: {
            trajectoryId: 'trj-split-001',
            filePath: 'src/orders.ts',
            beforeContent: [
                'function processBatchOrder(orders: any[], config: any) {',
                '    let total = 0;',
                '    for (let i = 0; i < orders.length; i++) {',
                '        const item = orders[i];',
                '        if (item.active) {',
                '            if (item.price > 100) { total += item.price * 0.9; }',
                '            else if (item.price > 50) { total += item.price * 0.95; }',
                '            else { total += item.price; }',
                '        }',
                '    }',
                '    return total;',
                '}',
                ...Array.from({ length: 10 }, (_, idx) => `// Line ${idx + 14}`),
            ].join('\n'),
            afterContent: [
                'function calculateItemDiscount(item: any): number {',
                '    if (!item.active) return 0;',
                '    if (item.price > 100) return item.price * 0.9;',
                '    if (item.price > 50) return item.price * 0.95;',
                '    return item.price;',
                '}',
                'function processBatchOrder(orders: any[], config: any) {',
                '    return orders.reduce((sum, item) => sum + calculateItemDiscount(item), 0);',
                '}',
            ].join('\n'),
            beforeScore: makeScore(65),
            afterScore: makeScore(88),
            language: 'typescript',
        },
    },
    {
        label: 'CASE-02 parameter-object (REC-PARAM)',
        category: 'parameter-object',
        recipePrefix: 'REC-PARAM-',
        expectedOps: ['introduce-parameter-object'],
        input: {
            trajectoryId: 'trj-param-002',
            filePath: 'src/chart.ts',
            beforeContent: [
                'function renderChart(containerId: string, width: number, height: number, ' +
                    'theme: string, showLegend: boolean, animate: boolean, palette: string[]) {',
                '    return true;',
                '}',
                ...Array.from({ length: 6 }, (_, idx) => `// Line ${idx + 5}`),
            ].join('\n'),
            afterContent: [
                'interface ChartOptions { width: number; height: number; theme: string; ' +
                    'showLegend: boolean; animate: boolean; palette: string[]; }',
                'function renderChart(containerId: string, options: ChartOptions) ' +
                    '{ return true; }',
            ].join('\n'),
            beforeScore: makeScore(70),
            afterScore: makeScore(92),
            language: 'typescript',
        },
    },
    {
        label: 'CASE-03 strategy-dispatch (REC-STRAT)',
        category: 'strategy-dispatch',
        recipePrefix: 'REC-STRAT-',
        expectedOps: ['extract-strategy'],
        input: {
            trajectoryId: 'trj-strat-003',
            filePath: 'src/events.ts',
            beforeContent: [
                'function handleEvent(type: string, data: any) {',
                '    switch (type) {',
                "        case 'click': return doClick(data);",
                "        case 'hover': return doHover(data);",
                "        case 'keydown': return doKeydown(data);",
                "        case 'keyup': return doKeyup(data);",
                '        default: return null;',
                '    }',
                '}',
                ...Array.from({ length: 6 }, (_, idx) => `// Line ${idx + 11}`),
            ].join('\n'),
            afterContent: [
                'const EVENT_HANDLERS: Record<string, (data: any) => any> = ' +
                    '{ click: doClick, hover: doHover, keydown: doKeydown, keyup: doKeyup };',
                'function handleEvent(type: string, data: any) {',
                '    const handler = EVENT_HANDLERS[type];',
                '    return handler ? handler(data) : null;',
                '}',
            ].join('\n'),
            beforeScore: makeScore(60),
            afterScore: makeScore(89),
            language: 'typescript',
        },
    },
    {
        label: 'CASE-04 object-pool-lifecycle (REC-POOL)',
        category: 'object-pool-lifecycle',
        recipePrefix: 'REC-POOL-',
        expectedOps: ['introduce-object-pool', 'inject-reset-state'],
        input: {
            trajectoryId: 'trj-pool-004',
            filePath: 'src/particles.gd',
            beforeContent: [
                'class CombatParticleEffect:',
                '    var position: Vector2',
                '    var velocity: Vector2',
                '    func init_particle(pos: Vector2, vel: Vector2) -> void:',
                '        position = pos',
                '        velocity = vel',
                ...Array.from({ length: 8 }, (_, idx) => `// Line ${idx + 8}`),
            ].join('\n'),
            afterContent: [
                'class CombatParticleEffect:',
                '    var position: Vector2',
                '    var velocity: Vector2',
                '    static var _pool: Array = []',
                '    func reset_state() -> void:',
                '        position = Vector2.ZERO',
                '        velocity = Vector2.ZERO',
                '    static func acquire(pos: Vector2, vel: Vector2) -> CombatParticleEffect:',
                '        var p = _pool.pop_back() if not _pool.is_empty() ' +
                    'else CombatParticleEffect.new()',
                '        p.position = pos',
                '        p.velocity = vel',
                '        return p',
                '    func release() -> void:',
                '        reset_state()',
                '        _pool.push_back(self)',
            ].join('\n'),
            beforeScore: makeScore(58),
            afterScore: makeScore(90),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-05 cas-reentrancy-guard (REC-CAS)',
        category: 'cas-reentrancy-guard',
        recipePrefix: 'REC-CAS-',
        expectedOps: ['inject-cas-guard'],
        input: {
            trajectoryId: 'trj-cas-005',
            filePath: 'src/battle/engine.gd',
            beforeContent: [
                'class BattleEngine:',
                '    func execute_turn() -> void:',
                '        _process_turn_phases()',
                ...Array.from({ length: 5 }, (_, idx) => `// Line ${idx + 5}`),
            ].join('\n'),
            afterContent: [
                'class BattleEngine:',
                '    var _is_executing: bool = false',
                '    func execute_turn() -> void:',
                '        if _is_executing: return',
                '        _is_executing = true',
                '        _process_turn_phases()',
                '        _is_executing = false',
            ].join('\n'),
            beforeScore: makeScore(66),
            afterScore: makeScore(93),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-06 config-cache-invalidation (REC-HOTCFG)',
        category: 'config-cache-invalidation',
        recipePrefix: 'REC-HOTCFG-',
        expectedOps: ['inject-cache-invalidation'],
        input: {
            trajectoryId: 'trj-hotcfg-006',
            filePath: 'src/combat/evaluator.gd',
            beforeContent: [
                'class CombatEvaluator:',
                '    func evaluate_stats(item_id: String) -> Dictionary:',
                '        return GameConfig.get_item(item_id)',
                ...Array.from({ length: 8 }, (_, idx) => `// Line ${idx + 5}`),
            ].join('\n'),
            afterContent: [
                'class CombatEvaluator:',
                '    static var _cached_stats: Dictionary = {}',
                '    static var _cache_version: int = -1',
                '    static func invalidate_cache() -> void:',
                '        _cached_stats.clear()',
                '        _cache_version = -1',
                '    func _ensure_combat_cache() -> void:',
                '        if _cache_version == GameConfig.config_reload_version: return',
                '        invalidate_cache()',
                '        _cache_version = GameConfig.config_reload_version',
                '    func evaluate_stats(item_id: String) -> Dictionary:',
                '        _ensure_combat_cache()',
                '        return _cached_stats.get(item_id, {})',
            ].join('\n'),
            beforeScore: makeScore(68),
            afterScore: makeScore(94),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-07 dto-context-aggregation (REC-DTO)',
        category: 'dto-context-aggregation',
        recipePrefix: 'REC-DTO-',
        expectedOps: ['introduce-dto-context'],
        input: {
            trajectoryId: 'trj-dto-007',
            filePath: 'src/hud/mutation_manager.gd',
            beforeContent: [
                'class HudMutationManager:',
                '    func apply_mutation(source_id: String, target_id: String, ' +
                    'channel_type: int, delta_amount: float, timestamp: int, ' +
                    'extra_flags: Dictionary) -> bool:',
                '        return _execute_mutation(source_id, target_id, channel_type, ' +
                    'delta_amount, timestamp, extra_flags)',
                ...Array.from({ length: 8 }, (_, idx) => `// Line ${idx + 5}`),
            ].join('\n'),
            afterContent: HUD_SHIM_MANAGER_CODE,
            beforeScore: makeScore(62),
            afterScore: makeScore(91),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-08 hook-decoupling (REC-HOOK)',
        category: 'hook-decoupling',
        recipePrefix: 'REC-HOOK-',
        expectedOps: ['inject-hook-dispatch'],
        input: {
            trajectoryId: 'trj-hook-008',
            filePath: 'src/session/flow.gd',
            beforeContent: [
                'class GameSessionFlow:',
                '    func advance_flow(step: int) -> void:',
                '        if step == 1: _show_character_create()',
                '        elif step == 2: _start_prologue_cutscene()',
                '        elif step == 3: _mount_hud_interface()',
                ...Array.from({ length: 4 }, (_, idx) => `// Line ${idx + 7}`),
            ].join('\n'),
            afterContent: [
                'class GameSessionFlow:',
                '    func advance_flow(step: int) -> void:',
                '        var context = { "step": step, "session": self }',
                '        HookRegistry.dispatch_hook("session_lifecycle_step", context)',
            ].join('\n'),
            beforeScore: makeScore(64),
            afterScore: makeScore(93),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-09 shim-elimination (REC-PURGE)',
        category: 'shim-elimination',
        recipePrefix: 'REC-PURGE-',
        expectedOps: ['remove-stale-shim'],
        input: {
            trajectoryId: 'trj-purge-009',
            filePath: 'src/hud/mutation_manager.gd',
            beforeContent: HUD_SHIM_MANAGER_CODE,
            afterContent: [
                'class HudMutationManager:',
                '    func apply_mutation_context(context: HudMutationContextDTO) -> bool:',
                '        return _execute_context(context)',
            ].join('\n'),
            beforeScore: makeScore(82),
            afterScore: makeScore(98),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-10 direct-modern-migration (REC-DIRECT)',
        category: 'direct-modern-migration',
        recipePrefix: 'REC-DIRECT-',
        expectedOps: ['bypass-shim-to-direct'],
        input: {
            trajectoryId: 'trj-direct-010',
            filePath: 'src/battle/caller.gd',
            beforeContent: [
                'func on_battle_damaged(actor: Actor, target: Target, amount: float):',
                '    mutation_mgr.apply_mutation(actor.id, target.id, 1, amount, ' +
                    'Time.get_ticks_msec(), {})',
            ].join('\n'),
            afterContent: [
                'func on_battle_damaged(actor: Actor, target: Target, amount: float):',
                '    var ctx = HudMutationContextDTO.create(actor.id, target.id, 1, amount)',
                '    mutation_mgr.apply_mutation_context(ctx)',
            ].join('\n'),
            beforeScore: makeScore(75),
            afterScore: makeScore(95),
            language: 'gdscript',
        },
    },
    {
        label: 'CASE-11 deprecation-lifecycle (REC-DEPR)',
        category: 'deprecation-lifecycle',
        recipePrefix: 'REC-DEPR-',
        expectedOps: ['inject-deprecated-annotation'],
        input: {
            trajectoryId: 'trj-depr-011',
            filePath: 'src/finance/tax.ts',
            beforeContent: [
                'function calculateTaxLegacy(amount: number, state: string): number {',
                '    return amount * 0.05;',
                '}',
            ].join('\n'),
            afterContent: [
                '/**',
                ' * @deprecated [Since v1.4.0, Sunset v2.0.0] Use TaxCalculator.compute(TaxContext).',
                ' */',
                'function calculateTaxLegacy(amount: number, state: string): number {',
                '    return amount * 0.05;',
                '}',
            ].join('\n'),
            beforeScore: makeScore(72),
            afterScore: makeScore(90),
            language: 'typescript',
        },
    },
    {
        label: 'CASE-12 zero-cost-modernization (REC-ZCOST)',
        category: 'zero-cost-modernization',
        recipePrefix: 'REC-ZCOST-',
        expectedOps: ['introduce-zero-cost-view'],
        input: {
            trajectoryId: 'trj-zcost-012',
            filePath: 'src/engine/eval.ts',
            beforeContent: [
                'function evaluateContext(rawInput: any): any {',
                '    var boxed = { "source": rawInput.source, "value": rawInput.val };',
                '    return solver.solve(boxed);',
                '}',
            ].join('\n'),
            afterContent: [
                'function evaluateContext(rawInput: TypedContextView): any {',
                '    return solver.solve_direct(rawInput);',
                '}',
            ].join('\n'),
            beforeScore: makeScore(68),
            afterScore: makeScore(96),
            language: 'typescript',
        },
    },
];
