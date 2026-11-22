/**
 * Module: Unit Test Fixtures — Frontend Architecture & Modernization Governance
 * File Path: tests/unit/governance/frontend-architecture-fixtures.ts
 * Architecture Role: Supplies rule lists, trajectory recipe vectors, synthetic GDScript violation
 *     cases, source budget paths, and typed context builders for
 *     `tests/unit/governance/frontend-architecture-governance.test.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `path`, `src/core/ast/adapters`, `src/core/config`,
 *     and `src/core/types`.
 * Responsibilities: Keep frontend governance assertion tables modular and well under file ELOC
 *     budgets while preserving all legacy validation cases verbatim.
 * Exit Semantics & Design Rationale: Pure test fixtures without mutating workspace files.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type { AnalyzerContext } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { adapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');
const { resolveConfig } = requireFromHere(
    '../../../dist/core/config/config',
) as typeof import('../../../src/core/config/config');

/** Bad-to-Good trajectory diff vector checked against `TrajectoryRecipeExtractor`. */
export interface RecipeCaseSpec {
    caseLabel: string;
    trajectoryId: string;
    filePath: string;
    beforeContent: string;
    afterContent: string;
    category: string;
    prefix: string;
}

/** Synthetic GDScript fixture targeting a specific `GDM-*` rule identifier. */
export interface GdmViolationFixture {
    ruleId: string;
    filePath: string;
    sourceCode: string;
}

/** Original five GDM rules required in CASE-07 and CASE-08. */
export const ORIGINAL_GDM_RULES: readonly string[] = [
    'GDM-DEB-001',
    'GDM-FSM-001',
    'GDM-WEAK-001',
    'GDM-RES-001',
    'GDM-UNI-001',
];

/** Eight extended frontend governance GDM rules required in CASE-22..24. */
export const EXTENDED_GDM_RULES: readonly string[] = [
    'GDM-LOC-001',
    'GDM-EXT-001',
    'GDM-TOK-001',
    'GDM-BAR-001',
    'GDM-VRT-001',
    'GDM-I18N-001',
    'GDM-NOD-001',
    'GDM-BND-001',
];

/** Set of the 8 extended GDM rule IDs checked against `WebGames/frontend/views`. */
export const EXTENDED_GDM_RULE_SET: ReadonlySet<string> = new Set(EXTENDED_GDM_RULES);

/** Expected test declarations inside `WebGames/tests/guards/test_frontend_boundary_guard.gd`. */
export const EXPECTED_BOUNDARY_GUARD_TESTS: readonly string[] = [
    '_test_ui_buttons_debounce_discipline',
    '_test_fsm_zero_wild_state_mutations',
    '_test_ui_binding_registry_weakref_compliance',
    '_test_presentation_no_dto_in_place_mutation',
    '_test_views_responsive_layout_discipline',
];

/** Relative paths under `auto-refactor/` bounded under 900 LOC (CASE-14). */
export const BUDGET_SOURCE_PATHS: readonly string[] = [
    'src/core/scoring/modernization-formulas.ts',
    'src/core/scoring/dimension-literals.ts',
    'src/core/scoring/dimension-rule-table.ts',
    'src/core/trajectory/recipe-extractor.ts',
    'src/analyzers/gdscript-modern.ts',
];

/** Relative paths under `auto-refactor/` checked for zero banned jargon (CASE-15). */
export const JARGON_AUDIT_PATHS: readonly string[] = [
    'src/core/scoring/modernization-formulas.ts',
    'src/core/trajectory/recipe-extractor.ts',
    'src/analyzers/gdscript-modern.ts',
];

/** Trajectory diff vectors for CASE-09..12. */
export const CORE_FRONTEND_RECIPE_SPECS: readonly RecipeCaseSpec[] = [
    {
        caseLabel: 'CASE-09',
        trajectoryId: 'traj-deb-001',
        filePath: 'views/test_view.gd',
        beforeContent: '\nfunc _ready():\n  submit_btn.pressed.connect(_on_submit)\n',
        afterContent: '\nfunc _ready():\n  submit_btn.debounced_pressed.connect(_on_submit)\n',
        category: 'interaction-debounce',
        prefix: 'REC-DEB',
    },
    {
        caseLabel: 'CASE-10',
        trajectoryId: 'traj-fsm-001',
        filePath: 'views/test_ctrl.gd',
        beforeContent: '\nfunc trigger_combat():\n  _current_state = State.COMBAT\n',
        afterContent: '\nfunc trigger_combat():\n  fsm.transition_to(State.COMBAT, {})\n',
        category: 'state-machine-discipline',
        prefix: 'REC-FSM',
    },
    {
        caseLabel: 'CASE-11',
        trajectoryId: 'traj-weak-001',
        filePath: 'infra/registry.gd',
        beforeContent: '\nfunc register_listener(node):\n  _observers.append(node)\n',
        afterContent: '\nfunc register_listener(node):\n  _observers.append(weakref(node))\n',
        category: 'weakref-observer',
        prefix: 'REC-WEAK',
    },
    {
        caseLabel: 'CASE-12',
        trajectoryId: 'traj-uni-001',
        filePath: 'views/shop_view.gd',
        beforeContent: '\nfunc _on_buy():\n  snapshot.gold -= 100\n',
        afterContent: '\nfunc _on_buy():\n  dispatch_intent("purchase_item", 100)\n',
        category: 'unidirectional-flow',
        prefix: 'REC-UNI',
    },
];

/** Trajectory diff vectors for CASE-21 (`REC-BAR`, `REC-TOK`, `REC-EXT`). */
export const COMPONENT_RECIPE_SPECS: readonly RecipeCaseSpec[] = [
    {
        caseLabel: 'CASE-21',
        trajectoryId: 'traj-bar-001',
        filePath: 'views/hud_view.gd',
        beforeContent: 'var bar = ProgressBar.new()\nbar.value = 50\n',
        afterContent: 'var bar = KStatusBar.new()\nbar.set_progress(0.5)\n',
        category: 'status-bar-component',
        prefix: 'REC-BAR',
    },
    {
        caseLabel: 'CASE-21',
        trajectoryId: 'traj-tok-001',
        filePath: 'views/card_view.gd',
        beforeContent: 'var c = Color("#ff0000")\nlabel.modulate = c\n',
        afterContent: 'var c = DesignTokens.COLOR_ACCENT\nlabel.modulate = c\n',
        category: 'token-standardization',
        prefix: 'REC-TOK',
    },
    {
        caseLabel: 'CASE-21',
        trajectoryId: 'traj-ext-001',
        filePath: 'views/profile_view.gd',
        beforeContent: 'extends Control\nfunc _ready(): pass\n',
        afterContent: 'extends BaseScreen\nfunc _ready(): pass\n',
        category: 'screen-base-inheritance',
        prefix: 'REC-EXT',
    },
];

/** Trajectory diff vectors for CASE-28 (`REC-VRT`, `REC-I18N`, `REC-NOD`, `REC-BND`). */
export const PRESENTATION_RECIPE_SPECS: readonly RecipeCaseSpec[] = [
    {
        caseLabel: 'CASE-28',
        trajectoryId: 'traj-vrt-001',
        filePath: 'views/market_view.gd',
        beforeContent: 'for item in items:\n\tlist.add_child(item)\n',
        afterContent: 'var vlist = KVirtualList.new()\nvlist.sync(items)\n',
        category: 'virtual-list-pooling',
        prefix: 'REC-VRT',
    },
    {
        caseLabel: 'CASE-28',
        trajectoryId: 'traj-i18n-001',
        filePath: 'views/login_view.gd',
        beforeContent: 'label.text = "Hello World"\n',
        afterContent: 'label.text = tr("HELLO_WORLD")\n',
        category: 'i18n-localization',
        prefix: 'REC-I18N',
    },
    {
        caseLabel: 'CASE-28',
        trajectoryId: 'traj-nod-001',
        filePath: 'views/dialog_view.gd',
        beforeContent: 'var p = get_parent()\n',
        afterContent: '@onready var p = %HeaderNode\n',
        category: 'explicit-node-unique',
        prefix: 'REC-NOD',
    },
    {
        caseLabel: 'CASE-28',
        trajectoryId: 'traj-bnd-001',
        filePath: 'views/trade_view.gd',
        beforeContent: 'GameState.mutate_currency(10)\n',
        afterContent: 'func apply_snapshot(snap):\n\tupdate_ui(snap)\n',
        category: 'presentation-decoupling',
        prefix: 'REC-BND',
    },
];

/** Synthetic GDScript snippets exercising 7 line/pattern GDM rules in CASE-23. */
export const GDM_VIOLATION_FIXTURES: readonly GdmViolationFixture[] = [
    {
        ruleId: 'GDM-EXT-001',
        filePath: 'views/account_view.gd',
        sourceCode: 'extends Control\nfunc _ready():\n\tpass\n',
    },
    {
        ruleId: 'GDM-TOK-001',
        filePath: 'views/hud_view.gd',
        sourceCode: 'extends BaseScreen\nfunc _ready():\n\tvar accentColor = Color("#ff2233")\n',
    },
    {
        ruleId: 'GDM-BAR-001',
        filePath: 'views/profile_view.gd',
        sourceCode: 'extends BaseScreen\nfunc _ready():\n\tvar statusBar = ProgressBar.new()\n',
    },
    {
        ruleId: 'GDM-VRT-001',
        filePath: 'views/market_view.gd',
        sourceCode:
            'extends BaseScreen\nfunc _ready():\n\tfor x in items:\n\t\tlist.add_child(item)\n',
    },
    {
        ruleId: 'GDM-I18N-001',
        filePath: 'views/login_view.gd',
        sourceCode: 'extends BaseScreen\nfunc _ready():\n\ttitle = "Welcome to Kalar"\n',
    },
    {
        ruleId: 'GDM-NOD-001',
        filePath: 'views/shop_view.gd',
        sourceCode: 'extends BaseScreen\nfunc _ready():\n\tvar parentNode = get_parent()\n',
    },
    {
        ruleId: 'GDM-BND-001',
        filePath: 'views/trade_view.gd',
        sourceCode: 'extends BaseScreen\nfunc _ready():\n\tGameState.mutate_gold(10)\n',
    },
];

const SHARED_DEFAULT_CONFIG = resolveConfig({});

/**
 * Construct a strict `AnalyzerContext` for GDScript analysis without mock casts.
 *
 * @param filePath - File path relative to project root or absolute `.gd` path.
 * @param content - GDScript source contents.
 * @returns Strictly typed `AnalyzerContext` ready for `GdscriptModernAnalyzer`.
 */
export function buildGdscriptContext(filePath: string, content: string): AnalyzerContext {
    const adapter = adapterFor(filePath);
    const parsed = adapter.parse(filePath, content);
    return {
        filePath,
        content,
        root: parsed.root,
        adapter,
        config: SHARED_DEFAULT_CONFIG,
        options: {},
    };
}

/**
 * Recursively collect every `.gd` source file path under `directoryPath`.
 *
 * @param directoryPath - Root directory to traverse.
 * @returns Sorted list of `.gd` file paths.
 */
export function collectGdscriptFiles(directoryPath: string): string[] {
    const collectedPaths: string[] = [];
    const entries = fs.readdirSync(directoryPath, { withFileTypes: true });
    for (const dirEntry of entries) {
        const fullPath = path.join(directoryPath, dirEntry.name);
        if (dirEntry.isDirectory()) {
            collectedPaths.push(...collectGdscriptFiles(fullPath));
        } else if (fullPath.endsWith('.gd')) {
            collectedPaths.push(fullPath);
        }
    }
    return collectedPaths.sort();
}
