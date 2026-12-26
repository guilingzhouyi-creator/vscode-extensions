/**
 * Test Suite: Rule Registry Codemod Metadata & Project Neutrality Generalization
 * File Path: tests/unit/rules/codemod-metadata-and-neutrality.test.ts
 * Role: Verifies single-source fixable/codemodId metadata in RULE_REGISTRY and
 *   generalized config/singleton/gate/telemetry patterns across project-neutral modules.
 */

import { afterEach, describe, expect, it } from 'vitest';
import {
    FIXABLE_RULE_CODEMOD_MAP,
    RULE_REGISTRY,
    getCodemodForRule,
    getFixableRules,
    getRule,
} from '../../../src/core/rules/registry';
import { auditConfigDrivenArchitecture } from '../../../src/core/architecture/config-driven-architecture';
import { GDScriptAdapter } from '../../../src/core/ast/gdscript-adapter';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';
import { GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN } from '../../../src/core/constants/regex-patterns';
import { LoopInvariantRule } from '../../../src/core/governance/rules/performance';
import { generateGateScaffold } from '../../../src/core/governance/gate-scaffold';
import { auditAstSliceGuard } from '../../../src/core/governance/gate-scenario-evaluators';
import type { RepoArchetypeContext } from '../../../src/core/governance/repo-archetype';
import { loadDiffBoundsContract } from '../../../src/core/scoring/diff-bounds-contract';
import { resolveLanguageProfile } from '../../../src/core/governance/language-profiles';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

function collectStringLiterals(node: NormalizedNode, out: NormalizedNode[] = []): NormalizedNode[] {
    if (node.kind === NodeKind.StringLiteral) {
        out.push(node);
    }
    if (node.children) {
        for (const child of node.children) {
            collectStringLiterals(child, out);
        }
    }
    return out;
}

function makeMockArchetypeContext(overrides?: Partial<RepoArchetypeContext>): RepoArchetypeContext {
    return {
        root: '/tmp/neutral-repo',
        archetypes: ['node'],
        primaryArchetype: 'node',
        topology: {
            isMonorepo: false,
            monorepoType: 'none',
            projectCount: 1,
            subprojects: [],
            detectionSource: 'single-root',
        },
        manifests: { packageJson: true },
        scriptsAvailable: ['test'],
        hooks: {
            hookDir: '.githooks',
            allHookFiles: ['.githooks/commit-msg'],
        },
        ci: {
            platform: 'github',
            workflowFiles: [],
            workflowContents: {},
        },
        gateScripts: {
            files: [],
            contents: {},
        },
        ...overrides,
    };
}

describe('Single-source fixable & codemodId rule metadata', () => {
    it('maps every FIXABLE_RULE_CODEMOD_MAP entry into the 377-rule registry', () => {
        expect(RULE_REGISTRY).toHaveLength(377);

        const mapEntries = Object.entries(FIXABLE_RULE_CODEMOD_MAP);
        expect(mapEntries.length).toBeGreaterThan(0);

        for (const [ruleId, expectedCodemodId] of mapEntries) {
            const rule = getRule(ruleId);
            expect(rule).toBeDefined();
            expect(rule?.fixable).toBe(true);
            expect(rule?.codemodId).toBe(expectedCodemodId);
            expect(getCodemodForRule(ruleId)).toBe(expectedCodemodId);
        }
    });

    it('returns non-empty fixable rules with consistent descriptors', () => {
        const fixableRules = getFixableRules();
        expect(fixableRules.length).toBe(Object.keys(FIXABLE_RULE_CODEMOD_MAP).length);

        for (const rule of fixableRules) {
            expect(rule.fixable).toBe(true);
            expect(typeof rule.codemodId).toBe('string');
            expect(rule.codemodId?.length).toBeGreaterThan(0);
            expect(FIXABLE_RULE_CODEMOD_MAP[rule.id]).toBe(rule.codemodId);
        }

        expect(getCodemodForRule('GOV-EXC-001')).toBeUndefined();
        expect(getCodemodForRule('NON-EXISTENT-999')).toBeUndefined();
    });
});

describe('Generalized config and singleton pattern matching', () => {
    it('tolerates both GameConfig.* and generic *Config.* calls in GDScriptAdapter', () => {
        const adapter = new GDScriptAdapter();
        const code = [
            'func load_settings():',
            '    var a = GameConfig.get_hp("hero_hp")',
            '    var b = AppConfig.get_rate("base_rate")',
            '    var c = Config.get_flag("pvp_mode")',
            '    var d = "unextracted_stray_literal"',
        ].join('\n');

        const ast = adapter.parse(code, 'settings.gd');
        const literals = collectStringLiterals(ast.root);
        const byText = new Map(literals.map((lit) => [lit.text, lit]));

        expect(byText.get('hero_hp')?.tolerated).toBe(true);
        expect(byText.get('base_rate')?.tolerated).toBe(true);
        expect(byText.get('pvp_mode')?.tolerated).toBe(true);
        expect(byText.get('unextracted_stray_literal')?.tolerated).toBe(false);

        const customAdapter = new GDScriptAdapter({
            tolerantSingletonPrefixes: ['SettingsStore'],
        });
        const customAst = customAdapter.parse(
            'var k = SettingsStore.fetch("custom_key")',
            'custom.gd',
        );
        const customLits = collectStringLiterals(customAst.root);
        expect(customLits.find((lit) => lit.text === 'custom_key')?.tolerated).toBe(true);
    });

    it('matches both legacy and generic non-Variant singleton calls in regex-patterns', () => {
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('GameConfig.get_hp()')).toBe(true);
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('AppConfig.get_rate()')).toBe(true);
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('Config.get_flag()')).toBe(true);
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('DeterministicRNG.randi()')).toBe(true);
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('SeededRNG.next()')).toBe(true);
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('UniqueIdGenerator.next_id()')).toBe(
            true,
        );
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('EntityIdGenerator.create()')).toBe(
            true,
        );

        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('player.hp')).toBe(false);
        expect(GDSCRIPT_NON_VARIANT_SINGLETONS_PATTERN.test('myConfig.value')).toBe(false);
    });

    it('triggers LoopInvariantRule on both GameConfig.get_* and generic *Config.get_* inside loops', () => {
        const triggers = Array.isArray(LoopInvariantRule.textTrigger)
            ? LoopInvariantRule.textTrigger
            : [LoopInvariantRule.textTrigger ?? ''];
        const sampleLines = [
            'for (let i = 0; i < 10; i++) {',
            '    const hp = GameConfig.get_hp("hero");',
            '    const rate = AppConfig.get_rate("tax");',
            '    const flag = Config.get_flag("enabled");',
            '}',
        ];
        const content = sampleLines.join('\n');
        expect(triggers.some((token) => content.includes(token))).toBe(true);

        const analyzerCtx: AnalyzerContext = {
            filePath: 'src/tick.ts',
            content,
            lines: sampleLines,
            options: {},
        };
        const violations = LoopInvariantRule.checkFile?.({
            node: {
                kind: NodeKind.SourceFile,
                start: { line: 1, column: 1 },
                end: { line: 5, column: 1 },
            },
            ctx: analyzerCtx,
            depth: 0,
            className: null,
            binding: null,
            capabilities: resolveLanguageProfile('src/tick.ts'),
            filePath: 'src/tick.ts',
            content,
            lines: sampleLines,
            masked: sampleLines,
        });

        expect(violations).not.toBeNull();
        expect(violations?.length).toBe(3);
    });

    it('supports configurable scatteredConfigPatterns in auditConfigDrivenArchitecture', () => {
        const files = [
            { filePath: 'src/domain/a.ts', content: 'const x = MySettings.read("a");' },
            { filePath: 'src/domain/b.ts', content: 'const y = MySettings.read("b");' },
            { filePath: 'src/domain/c.ts', content: 'const z = MySettings.read("c");' },
        ];

        const defaultResult = auditConfigDrivenArchitecture(files);
        expect(defaultResult.issues.some((issue) => issue.rule === 'ARCH-CFG-005')).toBe(false);

        const customResult = auditConfigDrivenArchitecture(
            files,
            { fileCount: 3, domainCount: 1 },
            { scatteredConfigPatterns: ['MySettings.'] },
        );
        expect(customResult.issues.some((issue) => issue.rule === 'ARCH-CFG-005')).toBe(true);
    });
});

describe('Parameterized gate paths and telemetry ledger overrides', () => {
    const originalLedgerEnv = process.env.AR_TELEMETRY_LEDGER_PATH;

    afterEach(() => {
        if (originalLedgerEnv === undefined) {
            delete process.env.AR_TELEMETRY_LEDGER_PATH;
        } else {
            process.env.AR_TELEMETRY_LEDGER_PATH = originalLedgerEnv;
        }
    });

    it('parameterizes pre-commit runner paths in generateGateScaffold and auditAstSliceGuard', () => {
        const context = makeMockArchetypeContext();
        const defaultScaffold = generateGateScaffold(context);
        expect(
            defaultScaffold.suggestedStructure.runnerScripts.some(
                (script) => script.filePath === 'scripts/pre-commit-gate.ps1',
            ),
        ).toBe(true);

        const customScaffold = generateGateScaffold(context, 'GUARD-SYS-001', {
            scriptsDir: 'tools/gates',
            preCommitPwshPath: 'tools/gates/custom-pre-commit.ps1',
        });
        expect(
            customScaffold.suggestedStructure.runnerScripts.some(
                (script) => script.filePath === 'tools/gates/custom-pre-commit.ps1',
            ),
        ).toBe(true);
        const preCommitHook = customScaffold.suggestedStructure.hooks.find(
            (hook) => hook.name === 'pre-commit',
        );
        expect(preCommitHook?.content).toContain('tools/gates/custom-pre-commit.ps1');

        const defaultIssues: Issue[] = [];
        auditAstSliceGuard(context, defaultIssues);
        expect(defaultIssues).toHaveLength(1);
        expect(defaultIssues[0].location.file).toBe('scripts/pre-commit-gate.sh');

        const customIssues: Issue[] = [];
        auditAstSliceGuard(context, customIssues, {
            defaultPreCommitScriptPath: 'tools/gates/pre-commit.sh',
        });
        expect(customIssues[0].location.file).toBe('tools/gates/pre-commit.sh');
    });

    it('honors AR_TELEMETRY_LEDGER_PATH and parameter overrides with clean fallback', () => {
        delete process.env.AR_TELEMETRY_LEDGER_PATH;
        const baseline = loadDiffBoundsContract();
        expect(baseline.ledgers.taxisRelative).toBe('.taxis/telemetry/admission_ledger.ndjson');

        process.env.AR_TELEMETRY_LEDGER_PATH = '.telemetry/custom_ledger.ndjson';
        const fromEnv = loadDiffBoundsContract();
        expect(fromEnv.ledgers.taxisRelative).toBe('.telemetry/custom_ledger.ndjson');

        const fromParam = loadDiffBoundsContract({
            telemetryLedgerPath: '.custom/param_ledger.ndjson',
        });
        expect(fromParam.ledgers.taxisRelative).toBe('.custom/param_ledger.ndjson');

        delete process.env.AR_TELEMETRY_LEDGER_PATH;
        const fallback = loadDiffBoundsContract();
        expect(fallback.ledgers.taxisRelative).toBe('.taxis/telemetry/admission_ledger.ndjson');
    });
});
