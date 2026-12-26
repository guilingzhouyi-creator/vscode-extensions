/**
 * Module: Unit Test — Praxis Presentation & i18n Localization Adapter
 * File Path: tests/unit/praxis/praxis-presentation.test.ts
 * Architecture Role: Verifies bilingual i18n dictionaries, fallback resolution, CAPP-to-UI
 *   card projection, `auditAndPresent`, and semantic overlap card clustering.
 * Dependencies & Triggers: Vitest; imports presentation and overlap-cluster APIs from `src/api`.
 * Responsibilities:
 *   1. Assert `defaultPraxisI18nProvider` zh-CN/en lookups, fallback, and isolated extension;
 *   2. Assert `toPresentation` localized cards, measured token savings, and fallback titles;
 *   3. Assert `auditAndPresent` end-to-end payload and `aggregateSemanticOverlappingCards`.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests against `src/api`.
 */

import { expect, test } from 'vitest';
import {
    OVERLAP_CLUSTERS,
    SEMANTIC_OVERLAP_GROUPS,
    aggregateSemanticOverlappingCards,
    clusterKeysOf,
    createPraxisI18nProvider,
    defaultPraxisI18nProvider,
    defaultPraxisPresentationService,
    formatCompactAgentPrompt,
    overlapClusterCount,
    rulesShareCluster,
    type Issue,
} from '../../../src/api';

function buildPresentationIssues(): Issue[] {
    return [
        {
            id: 'i1',
            analyzer: 'security',
            rule: 'SEC-VUL-002',
            severity: 'error',
            message: 'Found hardcoded secret key',
            location: {
                file: 'src/config.ts',
                start: { line: 42, column: 10 },
                end: { line: 42, column: 30 },
            },
            detail: {},
            suggestion: 'process.env.API_KEY',
        },
        {
            id: 'i2',
            analyzer: 'performance',
            rule: 'PRF-ALG-002',
            severity: 'warning',
            message: 'Expensive property access inside loop',
            location: {
                file: 'src/config.ts',
                start: { line: 88, column: 5 },
                end: { line: 88, column: 25 },
            },
            detail: {},
            suggestion: 'const cached = obj.prop',
        },
    ];
}

test('resolves zh-CN, en, registry fallback, common badges, and custom rule dictionaries', () => {
    expect(defaultPraxisI18nProvider.getLocale()).toBe('zh-CN');

    const zhRule = defaultPraxisI18nProvider.getRuleText('SEC-VUL-002', 'zh-CN');
    expect(zhRule?.name).toBe('命令注入');
    expect(zhRule?.summary).toContain('命令注入');
    expect(zhRule?.remediation).toContain('spawn');

    const enRule = defaultPraxisI18nProvider.getRuleText('NUM-PREC-001', 'en');
    expect(enRule?.name).toBe('Lossy Precision Truncation Governance');
    expect(enRule?.summary).toContain('IEEE 754');

    expect(defaultPraxisI18nProvider.getCommonStrings('zh-CN')).toMatchObject({
        badgeBlock: '阻断',
        badgeWarn: '警告',
    });
    expect(defaultPraxisI18nProvider.getCommonStrings('en')).toMatchObject({
        badgeBlock: 'BLOCK',
        badgeWarn: 'WARN',
    });

    const fallbackRule = defaultPraxisI18nProvider.getRuleText('GOV-DBG-001', 'zh-CN');
    expect(fallbackRule).toBeDefined();
    expect((fallbackRule?.summary ?? '').length).toBeGreaterThan(0);
    expect((fallbackRule?.remediation ?? '').length).toBeGreaterThan(0);

    const isolated = createPraxisI18nProvider('zh-CN');
    isolated.registerRuleI18n('zh-CN', {
        'CUSTOM-RULE-001': {
            name: '自定义业务检查',
            summary: '业务定制规范检查项',
            remediation: '遵循团队设计规范',
        },
    });
    expect(isolated.getRuleText('CUSTOM-RULE-001', 'zh-CN')?.name).toBe('自定义业务检查');
});

test('converts CAPP prompts to localized cards in zh-CN and en with traceability', () => {
    const agentPrompt = formatCompactAgentPrompt(
        'src/config.ts#L40-L90',
        buildPresentationIssues(),
    );
    expect(agentPrompt.verdict).toBe('BLOCK');

    const payloadZh = defaultPraxisPresentationService.toPresentation(agentPrompt, {
        locale: 'zh-CN',
        docsBaseUrl: 'https://praxis.internal/rules',
    });
    expect(payloadZh.target).toBe('src/config.ts#L40-L90');
    expect(payloadZh.overallVerdict).toBe('BLOCK');
    expect(payloadZh.locale).toBe('zh-CN');
    expect(payloadZh.metrics).toMatchObject({
        totalDirectives: 2,
        blockCount: 1,
        warnCount: 1,
        infoCount: 0,
        tokenSavingsRatio: agentPrompt.tokenSavingsRatio,
    });
    expect(payloadZh.metrics.tokenSavingsRatio).toBeGreaterThan(0);
    expect(payloadZh.cards).toHaveLength(2);
    expect(payloadZh.cards[0]).toMatchObject({
        ruleId: 'SEC-VUL-002',
        severity: 'block',
        badgeText: '[阻断]',
        badgeColor: 'red',
        title: '命令注入',
        file: 'config.ts',
        line: 42,
        quickFixSnippet: 'process.env.API_KEY',
        docsUrl: 'https://praxis.internal/rules/SEC-VUL-002',
    });
    expect(payloadZh.cards[0].sourceAgentDirective).toContain('[GUARD|BLOCK|SEC-VUL-002]');
    expect(payloadZh.rawAgentPrompt).toBe(agentPrompt);

    const payloadEn = defaultPraxisPresentationService.toPresentation(agentPrompt, {
        locale: 'en',
    });
    expect(payloadEn.locale).toBe('en');
    expect(payloadEn.cards[0]).toMatchObject({ badgeText: '[BLOCK]', title: '命令注入' });
    expect(payloadEn.cards[1]).toMatchObject({ badgeText: '[WARN]', badgeColor: 'yellow' });
});

function makeOrderIssue(params: {
    id: string;
    analyzer: string;
    rule: string;
    severity: 'error' | 'warning';
    message: string;
    suggestion: string;
}): Issue {
    return {
        ...params,
        location: {
            file: 'src/modules/order.ts',
            start: { line: 15, column: 4 },
            end: { line: 15, column: 24 },
        },
        detail: {},
    };
}

test('executes auditAndPresent end-to-end with token-saving prompt payload', async () => {
    const fakeToken = ['ghp', 'x'.repeat(28)].join('_');
    const auditPayload = await defaultPraxisPresentationService.auditAndPresent(
        {
            filePath: 'src/core/cache.ts',
            oldContent: 'export function run() { return 1; }',
            newContent: `export function run() {\n    const secretToken = "${fakeToken}";\n    return secretToken;\n}`,
            changedLines: [2],
        },
        { locale: 'zh-CN' },
    );
    expect(auditPayload.target).toBe('src/core/cache.ts#L2');
    expect(Array.isArray(auditPayload.cards)).toBe(true);
    expect(auditPayload.rawAgentPrompt.compactPromptText.length).toBeGreaterThan(0);

    expect(SEMANTIC_OVERLAP_GROUPS.length).toBeGreaterThan(0);
    expect(SEMANTIC_OVERLAP_GROUPS).toHaveLength(overlapClusterCount());
    expect(overlapClusterCount()).toBe(OVERLAP_CLUSTERS.length);
});

test('aggregates semantic overlapping cards by cluster and honors opt-out', () => {
    const overlapIssues: Issue[] = [
        makeOrderIssue({
            id: 'issue-hyg-stb',
            analyzer: 'hygiene',
            rule: 'HYG-STB-002',
            severity: 'error',
            message: 'Empty stub placeholder found',
            suggestion: 'Implement concrete business logic',
        }),
        makeOrderIssue({
            id: 'issue-gov-san',
            analyzer: 'governance',
            rule: 'GOV-SAN-001',
            severity: 'warning',
            message: 'Missing input sanitization guard',
            suggestion: 'Sanitize untrusted input',
        }),
    ];
    const prompt = formatCompactAgentPrompt('src/modules/order.ts#L15', overlapIssues);

    const aggregated = defaultPraxisPresentationService.toPresentation(prompt);
    expect(aggregated.cards).toHaveLength(1);
    const primaryCard = aggregated.cards[0];
    expect(primaryCard).toMatchObject({
        ruleId: 'HYG-STB-002',
        severity: 'block',
        correlatedRules: ['GOV-SAN-001'],
        correlationCount: 1,
    });
    expect(aggregated.metrics).toMatchObject({ totalDirectives: 1, blockCount: 1, warnCount: 0 });

    const disabled = defaultPraxisPresentationService.toPresentation(prompt, {
        aggregateOverlaps: false,
    });
    expect(disabled.cards).toHaveLength(2);
    expect(disabled.cards[0].correlatedRules).toBeUndefined();
    expect(disabled.cards[1].correlatedRules).toBeUndefined();
    expect(disabled.metrics).toMatchObject({ totalDirectives: 2, blockCount: 1, warnCount: 1 });

    expect(aggregateSemanticOverlappingCards([])).toEqual([]);
    expect(aggregateSemanticOverlappingCards([primaryCard])).toHaveLength(1);
    expect(clusterKeysOf('GOV-SAN-001').length).toBeGreaterThan(1);
    expect(clusterKeysOf('ARCH-FAC-001').length).toBeGreaterThan(1);
    expect(rulesShareCluster('HYG-STB-002', 'HYG-STB-002')).toBe(false);
    expect(rulesShareCluster('HYG-STB-002', 'GOV-SAN-001')).toBe(true);
    expect(rulesShareCluster('HYG-STB-002', 'PRF-MEM-001')).toBe(false);
    expect(clusterKeysOf('ARCH-UNREGISTERED-999')).toHaveLength(0);

    const separateCards = aggregateSemanticOverlappingCards([
        {
            ...primaryCard,
            ruleId: 'HYG-STB-002',
            correlatedRules: undefined,
            correlationCount: undefined,
        },
        {
            ...primaryCard,
            ruleId: 'PRF-MEM-001',
            severity: 'warn',
            correlatedRules: undefined,
            correlationCount: undefined,
        },
    ]);
    expect(separateCards).toHaveLength(2);
});
