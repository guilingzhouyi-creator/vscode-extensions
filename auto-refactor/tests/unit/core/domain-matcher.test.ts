/**
 * Module: Unit Test — Generalized Semantic Pattern Matching Kernel
 * File Path: tests/unit/core/domain-matcher.test.ts
 * Architecture Role: Verifies precision, boundary behavior, and determinism across all five
 *   generalized semantic pattern matchers and the domain-matcher validation/freeze facade.
 * Dependencies & Triggers: Consumes vitest and src/core/domain-matcher; executed via
 *   `vitest run` or `npm run validate-pattern-kernel`.
 * Responsibilities:
 *   1. Assert positive detections, compliant exemptions, and tracking-window bounds for
 *      Resource Lifecycle, Blocking Calls, Hot Path Allocations, Boundary Isolation, and
 *      Presentation Literals;
 *   2. Assert deterministic results without state leak across repeated invocations;
 *   3. Assert assertValidResourcePattern, freezeResourcePattern, and createDefaultResourcePattern.
 * Exit Semantics & Design Rationale: Pure in-memory deterministic unit suite; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    assertValidResourcePattern,
    createDefaultResourcePattern,
    freezeResourcePattern,
    matchBlockingCalls,
    matchBoundaryIsolation,
    matchHotPathAllocations,
    matchPresentationLiterals,
    matchResourceLifecycle,
    type BlockingCallPattern,
    type BoundaryIsolationPattern,
    type HotPathPattern,
    type PresentationLiteralPattern,
    type ResourceLifecyclePattern,
} from '../../../src/core/domain-matcher';

describe('Generalized Semantic Pattern Matching Kernel', () => {
    describe('1. Resource Lifecycle Pattern', () => {
        const lifecyclePattern: ResourceLifecyclePattern = {
            name: 'test-lifecycle',
            acquisitionPatterns: [/registerCommand\s*\(/, /addEventListener\s*\(/],
            containerPatterns: [/subscriptions\.push\s*\(/],
            trackingWindowLines: 5,
        };

        it('flags unregistered bare acquisitions and allows immediate container pushes', () => {
            const leakingCode = [
                'function activate(context) {',
                '    vscode.commands.registerCommand("ext.run", () => {});',
                '}',
            ];
            const violations = matchResourceLifecycle(leakingCode, lifecyclePattern);
            expect(violations).toHaveLength(1);
            expect(violations[0].line).toBe(2);
            expect(violations[0].reason).toBe('unregistered');

            const compliantImmediate = [
                'function activate(context) {',
                '    context.subscriptions.push(vscode.commands.registerCommand("ext.run", () => {}));',
                '}',
            ];
            expect(matchResourceLifecycle(compliantImmediate, lifecyclePattern)).toHaveLength(0);
        });

        it('tracks assigned variables across the exact trackingWindowLines boundary', () => {
            const compliantDeferred = [
                'function activate(context) {',
                '    const cmd = vscode.commands.registerCommand("ext.run", () => {});',
                '    doSomething();',
                '    context.subscriptions.push(cmd);',
                '}',
            ];
            expect(matchResourceLifecycle(compliantDeferred, lifecyclePattern)).toHaveLength(0);

            const pushAtExactWindowBoundary = [
                'function activate(context) {',
                '    const cmd = vscode.commands.registerCommand("ext.run", () => {});',
                '    step1();',
                '    step2();',
                '    step3();',
                '    step4();',
                '    context.subscriptions.push(cmd);',
                '}',
            ];
            expect(
                matchResourceLifecycle(pushAtExactWindowBoundary, lifecyclePattern),
            ).toHaveLength(0);

            const leakingDeferred = [
                'function activate(context) {',
                '    const cmd = vscode.commands.registerCommand("ext.run", () => {});',
                '    step1();',
                '    step2();',
                '    step3();',
                '    step4();',
                '    step5();',
                '    step6();',
                '    doOther();',
                '}',
            ];
            const violationsDeferred = matchResourceLifecycle(leakingDeferred, lifecyclePattern);
            expect(violationsDeferred).toHaveLength(1);
            expect(violationsDeferred[0].line).toBe(2);
            expect(violationsDeferred[0].reason).toBe('untracked');
            expect(violationsDeferred[0].resourceIdentifier).toBe('cmd');
        });

        it('validates and freezes resource lifecycle patterns via facade helpers', () => {
            expect(() => assertValidResourcePattern(null)).toThrow(TypeError);
            expect(() => assertValidResourcePattern({ name: '' })).toThrow(TypeError);
            const frozen = freezeResourcePattern({
                name: 'frozen-lifecycle',
                acquisitionPatterns: [/registerCommand\s*\(/],
                containerPatterns: [/subscriptions\.push\s*\(/],
            });
            expect(Object.isFrozen(frozen)).toBe(true);
            expect(Object.isFrozen(frozen.acquisitionPatterns)).toBe(true);
            const emptyDefault = createDefaultResourcePattern('empty-default');
            expect(emptyDefault.name).toBe('empty-default');
            expect(emptyDefault.acquisitionPatterns).toHaveLength(0);
        });
    });

    describe('2. Blocking Calls Pattern', () => {
        const blockingPattern: BlockingCallPattern = {
            name: 'test-blocking',
            blockingCalls: [/\bfs\.readFileSync\s*\(/, /\bfs\.writeFileSync\s*\(/],
        };

        it('flags synchronous blocking calls and passes async alternatives deterministically', () => {
            const blockingCode = [
                'async function loadConfig() {',
                '    const data = fs.readFileSync("/path/config.json");',
                '    return JSON.parse(data);',
                '}',
            ];
            const firstRun = matchBlockingCalls(blockingCode, blockingPattern);
            const secondRun = matchBlockingCalls(blockingCode, blockingPattern);
            expect(firstRun).toHaveLength(1);
            expect(firstRun[0].line).toBe(2);
            expect(firstRun[0].callName).toBe('fs.readFileSync');
            expect(secondRun).toEqual(firstRun);

            const nonBlockingCode = [
                'async function loadConfig() {',
                '    const data = await fs.promises.readFile("/path/config.json");',
                '    return JSON.parse(data);',
                '}',
            ];
            expect(matchBlockingCalls(nonBlockingCode, blockingPattern)).toHaveLength(0);
        });
    });

    describe('3. Hot Path Allocations Pattern', () => {
        const hotPathPattern: HotPathPattern = {
            name: 'test-hot-path',
            hotPathScopes: [/func _process\b/, /func _physics_process\b/],
            allocationPatterns: [/\.new\s*\(/, /\.duplicate\s*\(/],
            poolExemptions: [/pool\.acquire\s*\(/],
        };

        it('flags allocations inside hot scopes, honors pool exemptions, and exits on dedent', () => {
            const leakingHotPath = [
                'func _process(delta):',
                '    var effect = ParticleEffect.new()',
                '    effect.play()',
            ];
            const violations = matchHotPathAllocations(leakingHotPath, hotPathPattern);
            expect(violations).toHaveLength(1);
            expect(violations[0].line).toBe(2);
            expect(violations[0].scopeName).toBe('func _process');

            const compliantPooledHotPath = [
                'func _process(delta):',
                '    var effect = effect_pool.acquire()',
                '    effect.play()',
            ];
            expect(matchHotPathAllocations(compliantPooledHotPath, hotPathPattern)).toHaveLength(0);

            const coldScopeAfterDedent = [
                'func _process(delta):',
                '    var effect = effect_pool.acquire()',
                'func _ready():',
                '    var initEffect = ParticleEffect.new()',
            ];
            expect(matchHotPathAllocations(coldScopeAfterDedent, hotPathPattern)).toHaveLength(0);
        });
    });

    describe('4. Boundary Isolation Pattern', () => {
        const isolationPattern: BoundaryIsolationPattern = {
            name: 'test-isolation',
            sourceLayerIndicators: ['/domain/', '/logic/', '@domain'],
            forbiddenTargets: ['/frontend/', 'GameView', 'EventBus'],
            reason: 'Domain logic must remain decoupled from presentation layer',
        };

        it('detects forbidden target crossings inside protected layers and respects layer/header bounds', () => {
            const violatingDomain = [
                '# @domain pure business logic',
                'extends RefCounted',
                'func calculate_score():',
                '    EventBus.emit_signal("score_changed")',
                '    return 100',
            ];
            const violations = matchBoundaryIsolation(
                'src/domain/combat.gd',
                violatingDomain,
                isolationPattern,
            );
            expect(violations).toHaveLength(1);
            expect(violations[0].line).toBe(4);
            expect(violations[0].targetIdentifier).toBe('EventBus');

            const compliantDomain = [
                '# @domain pure business logic',
                'extends RefCounted',
                'func calculate_score():',
                '    return 100',
            ];
            expect(
                matchBoundaryIsolation('src/domain/combat.gd', compliantDomain, isolationPattern),
            ).toHaveLength(0);

            expect(
                matchBoundaryIsolation(
                    'src/frontend/hud.gd',
                    violatingDomain.slice(1),
                    isolationPattern,
                ),
            ).toHaveLength(0);

            const lateHeaderLines: string[] = Array.from({ length: 31 }, (_, idx) =>
                idx === 30 ? '# @domain late marker' : 'var neutral = 0',
            );
            lateHeaderLines.push('EventBus.emit_signal("late")');
            expect(
                matchBoundaryIsolation('src/neutral/helper.gd', lateHeaderLines, isolationPattern),
            ).toHaveLength(0);
        });
    });

    describe('5. Presentation Literal Pattern', () => {
        const literalPattern: PresentationLiteralPattern = {
            name: 'test-i18n',
            presentationSinks: [/window\.showErrorMessage\s*\(\s*(['"`][^'"`]+['"`])/],
            i18nWrappers: [/vscode\.l10n\.t\s*\(/, /l10n\.t\s*\(/],
        };

        it('flags bare presentation literals and allows wrapped i18n calls', () => {
            const violatingLiteral = [
                'function notifyError() {',
                '    window.showErrorMessage("Failed to load file");',
                '}',
            ];
            const violations = matchPresentationLiterals(violatingLiteral, literalPattern);
            expect(violations).toHaveLength(1);
            expect(violations[0].line).toBe(2);
            expect(violations[0].literalText).toBe('"Failed to load file"');

            const compliantLiteral = [
                'function notifyError() {',
                '    window.showErrorMessage(vscode.l10n.t("Failed to load file"));',
                '}',
            ];
            expect(matchPresentationLiterals(compliantLiteral, literalPattern)).toHaveLength(0);
        });
    });
});
