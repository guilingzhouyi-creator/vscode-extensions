/**
 * Module: Unit Test — Dual-Faced Presentation & Standard Terminology Governance
 * File Path: tests/unit/praxis/dual-faced-presentation.test.ts
 * Architecture Role: Verifies standard terminology SSOT alignment, CAPP 2.0 agent-facing
 *   directives, Praxis UI localized cards, and 100% dual-faced data symmetry.
 * Dependencies & Triggers: Vitest; imports reporter/terminology APIs from `src/api` and
 *   `ZH_CN_TAXONOMY` / `ZH_CN_ACTION_VERBS` from the zh-CN presentation dictionary.
 * Responsibilities:
 *   1. Assert defect taxonomies, action verbs, zh-CN entries, and `resolveRuleTaxonomy` mappings;
 *   2. Assert `toCapp`, `formatCompactGuardDirective`, `toAgentReview`, and `render` parity;
 *   3. Assert `toPraxisPresentation` zh-CN/en cards and 100% `fromScanReport` symmetry.
 * Exit Semantics & Design Rationale: Pure in-memory assertions without external fixtures.
 */

import path from 'node:path';
import { expect, test } from 'vitest';
import {
    ACTION_VERB_SPECS,
    DEFECT_TAXONOMY_SPECS,
    defaultPraxisPresentationService,
    formatCompactAgentPrompt,
    formatCompactGuardDirective,
    isStandardActionVerb,
    render,
    resolveConfig,
    resolveRuleTaxonomy,
    toAgentReview,
    toCapp,
    toPraxisPresentation,
    type DefectTaxonomyCategory,
    type Issue,
    type ScanReport,
} from '../../../src/api';
import {
    ZH_CN_ACTION_VERBS,
    ZH_CN_TAXONOMY,
} from '../../../src/core/praxis/presentation/dictionaries/zh-cn';

const TAXONOMY_CODES: readonly DefectTaxonomyCategory[] = [
    'ARCH_LAYER',
    'CTRL_FLOW',
    'NUM_PREC',
    'TEST_MODERN',
    'GOV_NORM',
    'SEC_GUARD',
];

const SAMPLE_REPORT_ISSUES: Issue[] = [
    {
        id: 'num:NUM-PREC-001:src/score.ts:42',
        analyzer: 'governance',
        rule: 'NUM-PREC-001',
        severity: 'warning',
        message: 'Lossy precision rounding Math.round(v * 10) / 10 detected.',
        location: {
            file: 'src/score.ts',
            start: { line: 42, column: 12 },
            end: { line: 42, column: 40 },
        },
        detail: {},
        suggestion: 'Use standard 0.01 precision rounding.',
        actionable: {
            action: 'align_numeric_precision',
            code: 'AR:NUM:001',
            taxonomy: 'NUM_PREC',
            safeToAutomate: true,
            templateSnippet: 'Math.round(val * 100) / 100 + 0',
            targetArguments: {
                matchedExpression: 'Math.round(v * 10) / 10',
                standardPrecision: 0.01,
            },
        },
    },
    {
        id: 'test:TST-FLT-001:tests/unit/score.test.ts:88',
        analyzer: 'test-modernity',
        rule: 'TST-FLT-001',
        severity: 'warning',
        message: "Fragile floating-point assertion: asserts naked float literal '0.85'.",
        location: {
            file: 'tests/unit/score.test.ts',
            start: { line: 88, column: 5 },
            end: { line: 88, column: 60 },
        },
        detail: {},
        suggestion: 'Use tolerance assertion toBeCloseTo.',
        actionable: {
            action: 'replace_with_tolerance_assertion',
            code: 'AR:TST:004',
            taxonomy: 'TEST_MODERN',
            safeToAutomate: true,
            templateSnippet: 'expect(actual).toBeCloseTo(0.85, 2);',
            targetArguments: { targetLiteral: '0.85', toleranceDecimals: 2 },
        },
    },
    {
        id: 'gov:GOV-SAN-002:src/core/notes.ts:15',
        analyzer: 'governance',
        rule: 'GOV-SAN-002',
        severity: 'warning',
        message: "Promotional or non-objective prose '完美无瑕' detected in docstring.",
        location: {
            file: 'src/core/notes.ts',
            start: { line: 15, column: 8 },
            end: { line: 15, column: 20 },
        },
        detail: {},
        suggestion: 'Use objective factual statements.',
        actionable: {
            action: 'sanitize_prose_terminology',
            code: 'AR:GOV:001',
            taxonomy: 'GOV_NORM',
            safeToAutomate: false,
            templateSnippet: 'State verifiable technical scope and bounds.',
            targetArguments: { forbiddenTerm: '完美无瑕', category: 'hyperbolic_affirmative' },
        },
    },
    {
        id: 'cpx:high-complexity:src/engine.ts:120',
        analyzer: 'complexity',
        rule: 'high-complexity',
        severity: 'error',
        message: 'Function processTask has cyclomatic complexity 18 (threshold 10).',
        location: {
            file: 'src/engine.ts',
            start: { line: 120, column: 1 },
            end: { line: 180, column: 2 },
        },
        detail: {},
        suggestion: 'Extract pure predicate helpers or use strategy lookup map.',
        actionable: {
            action: 'apply_guard_clause',
            code: 'AR:CPX:001',
            taxonomy: 'CTRL_FLOW',
            safeToAutomate: false,
            templateSnippet: 'if (!condition) return defaultValue;',
            targetArguments: {
                cyclomaticComplexity: 18,
                threshold: 10,
                functionName: 'processTask',
            },
        },
    },
];

function createSampleScanReport(): ScanReport {
    return {
        version: '0.4.0',
        tool: 'auto-refactor',
        root: path.resolve(__dirname, '..', '..', '..'),
        generatedAt: '2026-10-04T12:00:00.000Z',
        config: resolveConfig({}),
        summary: {
            filesScanned: 4,
            issuesTotal: 4,
            durationMs: 45,
            bySeverity: { error: 1, warning: 3, info: 0 },
            byAnalyzer: { governance: 2, 'test-modernity': 1, complexity: 1 },
            warnings: [],
        },
        fileMetrics: [],
        issues: SAMPLE_REPORT_ISSUES,
    };
}

test('verifies Standard Terminology SSOT, zh-CN alignment, and rule taxonomy routing', () => {
    for (const cat of TAXONOMY_CODES) {
        const spec = DEFECT_TAXONOMY_SPECS[cat];
        expect(spec.code).toBe(cat);
        expect(spec.title.length).toBeGreaterThan(0);
        expect(spec.description.length).toBeGreaterThan(0);
        const localized = ZH_CN_TAXONOMY[cat];
        expect(localized.title.length).toBeGreaterThan(0);
        expect(localized.description.length).toBeGreaterThan(0);
    }

    for (const verb of Object.keys(ACTION_VERB_SPECS)) {
        expect(typeof ZH_CN_ACTION_VERBS[verb]).toBe('string');
        expect(ZH_CN_ACTION_VERBS[verb].length).toBeGreaterThan(0);
    }

    const taxonomyMappings: Array<[string, DefectTaxonomyCategory]> = [
        ['NUM-PREC-001', 'NUM_PREC'],
        ['TST-FLT-001', 'TEST_MODERN'],
        ['ADV-CMP-001', 'CTRL_FLOW'],
        ['ADV-NST-001', 'CTRL_FLOW'],
        ['ARCH-FAC-001', 'ARCH_LAYER'],
        ['SEC-CST-001', 'SEC_GUARD'],
        ['SIM-CMP-001', 'CTRL_FLOW'],
        ['SIM-FLAT-002', 'CTRL_FLOW'],
        ['SIM-DED-001', 'GOV_NORM'],
        ['SIM-INH-001', 'GOV_NORM'],
        ['ADV-BND-001', 'ARCH_LAYER'],
        ['ADV-DEC-001', 'ARCH_LAYER'],
        ['ADV-RNG-001', 'SEC_GUARD'],
        ['ADV-TYP-001', 'GOV_NORM'],
    ];
    for (const [ruleId, expected] of taxonomyMappings) {
        expect(resolveRuleTaxonomy(ruleId)).toBe(expected);
    }

    expect(Object.keys(ACTION_VERB_SPECS).length).toBeGreaterThanOrEqual(16);
    expect(isStandardActionVerb('align_numeric_precision')).toBe(true);
    expect(isStandardActionVerb('replace_with_tolerance_assertion')).toBe(true);
    expect(isStandardActionVerb('sanitize_prose_terminology')).toBe(true);
    expect(isStandardActionVerb('apply_guard_clause')).toBe(true);
    expect(isStandardActionVerb('unknown_action_verb')).toBe(false);
});

test('verifies Agent-facing CAPP 2.0 directives, markdown review, and render routes', () => {
    const report = createSampleScanReport();
    const cappText = toCapp(report);
    expect(cappText).toContain('[CAPP:v');
    expect(cappText).toContain('NUM-PREC-001');
    expect(cappText).toContain('action:align_numeric_precision');
    expect(cappText).toContain('[safe=true]');

    const directive = formatCompactGuardDirective(report.issues[0]);
    expect(directive.ruleId).toBe('NUM-PREC-001');
    expect(directive.actionable).toMatchObject({
        action: 'align_numeric_precision',
        safeToAutomate: true,
    });

    const agentPrompt = formatCompactAgentPrompt('test-scope', report.issues);
    expect(agentPrompt.tokenSavingsRatio).toBeGreaterThanOrEqual(0.65);
    expect(agentPrompt.verdict).toBe('BLOCK');

    const markdownReview = toAgentReview(report);
    expect(markdownReview).toContain('# Static Analysis Review Directives for AI Agent');
    expect(markdownReview).toContain('### [WARNING|NUM-PREC-001]');
    expect(markdownReview).toContain('Action: `align_numeric_precision`');
    expect(markdownReview).toContain('Math.round(val * 100) / 100 + 0');
    expect(markdownReview).toContain('### [ERROR|high-complexity]');
    expect(render(report, 'agent')).toBe(markdownReview);
    expect(render(report, 'capp')).toBe(cappText);
});

test('projects localized zh-CN and en Praxis UI cards from ScanReport', () => {
    const report = createSampleScanReport();
    const payload = JSON.parse(toPraxisPresentation(report, { locale: 'zh-CN' })) as {
        overallVerdict: string;
        locale: string;
        metrics: { totalDirectives: number; blockCount: number; warnCount: number };
        cards: Array<Record<string, unknown>>;
    };
    expect(payload.overallVerdict).toBe('BLOCK');
    expect(payload.locale).toBe('zh-CN');
    expect(payload.metrics).toMatchObject({ totalDirectives: 4, blockCount: 1, warnCount: 3 });
    expect(payload.cards).toHaveLength(4);
    expect(payload.cards.find((card) => card.ruleId === 'NUM-PREC-001')).toMatchObject({
        badgeColor: 'yellow',
        badgeText: '[警告]',
        title: '数值截断精度失衡',
        taxonomy: 'NUM_PREC',
        actionVerb: 'align_numeric_precision',
        safeToAutomate: true,
        quickFixSnippet: 'Math.round(val * 100) / 100 + 0',
    });
    expect(payload.cards.find((card) => card.ruleId === 'TST-FLT-001')).toMatchObject({
        title: '脆弱浮点等值断言',
        taxonomy: 'TEST_MODERN',
        actionVerb: 'replace_with_tolerance_assertion',
        quickFixSnippet: 'expect(actual).toBeCloseTo(0.85, 2);',
    });
    expect(payload.cards.find((card) => card.ruleId === 'GOV-SAN-002')).toMatchObject({
        title: '源码与注释技术用语客观化',
        taxonomy: 'GOV_NORM',
        actionVerb: 'sanitize_prose_terminology',
        safeToAutomate: false,
    });
    expect(payload.cards.find((card) => card.ruleId === 'high-complexity')).toMatchObject({
        badgeColor: 'red',
        badgeText: '[阻断]',
        taxonomy: 'CTRL_FLOW',
    });

    const enPayload = JSON.parse(toPraxisPresentation(report, { locale: 'en' })) as typeof payload;
    expect(enPayload.locale).toBe('en');
    expect(enPayload.cards.find((card) => card.ruleId === 'NUM-PREC-001')).toMatchObject({
        badgeText: '[WARN]',
        title: 'Lossy Precision Truncation Governance',
    });
    const renderedPraxis = render(report, 'praxis');
    expect(renderedPraxis.startsWith('{') && renderedPraxis.endsWith('}')).toBe(true);
});

test('preserves 100% dual-faced symmetry between Agent CAPP and Praxis UI cards', () => {
    const report = createSampleScanReport();
    const symmetricPayload = defaultPraxisPresentationService.fromScanReport(report, {
        locale: 'zh-CN',
    });
    const agentPrompt = formatCompactAgentPrompt(report.root, report.issues);
    expect(symmetricPayload.cards).toHaveLength(agentPrompt.directives.length);
    for (let i = 0; i < symmetricPayload.cards.length; i++) {
        const card = symmetricPayload.cards[i];
        const directive = agentPrompt.directives[i];
        expect(card.ruleId).toBe(directive.ruleId);
        expect(card.line).toBe(directive.line);
        expect(card.sourceAgentDirective).toBe(directive.renderedDirective);
        if (directive.actionable) {
            expect(card.actionVerb).toBe(directive.actionable.action);
            expect(card.safeToAutomate).toBe(directive.actionable.safeToAutomate);
            expect(card.quickFixSnippet).toBe(directive.actionable.templateSnippet);
        }
    }
    expect(symmetricPayload.rawAgentPrompt.directives).toHaveLength(agentPrompt.directives.length);
});
