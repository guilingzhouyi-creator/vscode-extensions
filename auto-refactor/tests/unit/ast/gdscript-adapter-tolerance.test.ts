/**
 * Module: Unit Test — GDScript Adapter Literal & Tolerance Semantics
 * File Path: tests/unit/ast/gdscript-adapter-tolerance.test.ts
 * Architecture Role: Validates that GDScriptAdapter correctly classifies dictionary keys,
 *   subscript expressions, and engine API calls as tolerated while maintaining strict detection
 *   on real hardcoded strings and magic literals.
 * Dependencies & Triggers: Consumes vitest, GDScriptAdapter, and NodeKind; executed via
 *   `vitest run` or `test-parallel` filter `validate-gdscript-adapter-tolerance`.
 * Responsibilities: Exercise positive and negative parsing fixtures for GDScript tolerance rules.
 * Exit Semantics & Design Rationale: Pure in-memory AST parsing tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { GDScriptAdapter } from '../../../src/core/ast/gdscript-adapter';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';

const adapter = new GDScriptAdapter();

/**
 * Recursively collect all string and numeric literal nodes from a normalized AST.
 *
 * @param node - Current normalized AST node.
 * @param result - Accumulator array for discovered literal nodes.
 * @returns Collected literal nodes in pre-order traversal.
 */
function collectLiterals(node: NormalizedNode, result: NormalizedNode[] = []): NormalizedNode[] {
    if (node.kind === NodeKind.StringLiteral || node.kind === NodeKind.NumericLiteral) {
        result.push(node);
    }
    if (node.children) {
        for (const child of node.children) {
            collectLiterals(child, result);
        }
    }
    return result;
}

describe('GDScriptAdapter Literal Tolerance Semantics', () => {
    it('tolerates dictionary keys while keeping dictionary string values untolerated', () => {
        const dictCode = `
func setup_data():
    var config = {
        "max_speed": 250,
        "hero_title": "GrandChampion"
    }
`;
        const dictAst = adapter.parse(dictCode, 'sample_dict.gd');
        const dictLits = collectLiterals(dictAst.root);

        const maxSpeedLit = dictLits.find((lit) => lit.text === 'max_speed');
        expect(maxSpeedLit).toBeDefined();
        expect(maxSpeedLit?.tolerated).toBe(true);

        const heroTitleLit = dictLits.find((lit) => lit.text === 'hero_title');
        expect(heroTitleLit).toBeDefined();
        expect(heroTitleLit?.tolerated).toBe(true);

        const grandChampLit = dictLits.find((lit) => lit.text === 'GrandChampion');
        expect(grandChampLit).toBeDefined();
        expect(grandChampLit?.tolerated).toBe(false);
    });

    it('tolerates subscript indices while keeping standalone array literal elements untolerated', () => {
        const subscriptCode = `
func access_item(data):
    var val = data["target_stat"]
    var arr = ["first_tag_item", "second_tag_item"]
    var elem = arr[0]
`;
        const subAst = adapter.parse(subscriptCode, 'sample_subscript.gd');
        const subLits = collectLiterals(subAst.root);

        const targetStatLit = subLits.find((lit) => lit.text === 'target_stat');
        expect(targetStatLit).toBeDefined();
        expect(targetStatLit?.tolerated).toBe(true);

        const firstTagLit = subLits.find((lit) => lit.text === 'first_tag_item');
        expect(firstTagLit).toBeDefined();
        expect(firstTagLit?.tolerated).toBe(false);

        const zeroIndexLit = subLits.find(
            (lit) => lit.text === '0' && lit.kind === NodeKind.NumericLiteral,
        );
        expect(zeroIndexLit).toBeDefined();
        expect(zeroIndexLit?.tolerated).toBe(true);
    });

    it('tolerates engine API calls such as get, emit_signal, is_action_pressed, and play', () => {
        const engineCode = `
func process_input():
    var is_active = node.get("visible_state")
    emit_signal("combat_turn_started")
    if is_action_pressed("custom_ui_attack"):
        play("attack_animation")
`;
        const engAst = adapter.parse(engineCode, 'sample_engine.gd');
        const engLits = collectLiterals(engAst.root);

        const visibleStateLit = engLits.find((lit) => lit.text === 'visible_state');
        expect(visibleStateLit).toBeDefined();
        expect(visibleStateLit?.tolerated).toBe(true);

        const signalLit = engLits.find((lit) => lit.text === 'combat_turn_started');
        expect(signalLit).toBeDefined();
        expect(signalLit?.tolerated).toBe(true);

        const actionLit = engLits.find((lit) => lit.text === 'custom_ui_attack');
        expect(actionLit).toBeDefined();
        expect(actionLit?.tolerated).toBe(true);

        const animLit = engLits.find((lit) => lit.text === 'attack_animation');
        expect(animLit).toBeDefined();
        expect(animLit?.tolerated).toBe(true);
    });
});
