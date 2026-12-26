/**
 * Module: Unit Tests — Rule Generalization Analyzers & Pyramid Integration
 * File Path: tests/unit/quality/validate-rule-generalization-pipeline.test.ts
 * Architecture Role: Verifies GOV-EXC-003 (TS/Python silent exceptions), ARCH-DISP-001,
 *   ARCH-DSP-002 (closure fragmentation + src/cli/cli-parser.ts pass), ARCH-TMP-001,
 *   HygieneAnalyzer / ArchitectureAnalyzer end-to-end emission, and pyramid/registry closure.
 * Dependencies & Triggers: Imports evolution helpers, HygieneAnalyzer, ArchitectureAnalyzer,
 *   classifyRuleLayer, RULE_REGISTRY, and validate-rule-generalization-fixtures.ts; vitest.
 * Responsibilities:
 *   1. Assert GOV-EXC-003 on TS/Python and ARCH-DISP-001/ARCH-DSP-002/ARCH-TMP-001 thresholds.
 *   2. Assert HygieneAnalyzer and ArchitectureAnalyzer emit HYG-WRAP-* / ARCH-DISP/DEC/TMP.
 *   3. Assert classifyRuleLayer tier assignments and getRule metadata for generalized rules.
 * Exit Semantics & Design Rationale: Pure in-memory tests plus read-only cli-parser.ts check.
 */

import * as fs from 'fs';
import * as path from 'path';
import type { SourceFile } from 'typescript';
import { describe, expect, it } from 'vitest';
import { ArchitectureAnalyzer } from '../../../src/analyzers/architecture';
import { HygieneAnalyzer } from '../../../src/analyzers/hygiene';
import {
    ARCH_DISP_RULE_ID,
    GOV_EXC_SILENT_RULE_ID,
    RULE_ARCH_TEMPLATE_COMPLEXITY,
    auditDispatchComplexity,
    auditTemplateComplexity,
    checkJsTsSilentExceptions,
    checkPythonSilentExceptions,
} from '../../../src/core/rules/evolution';
import { RULE_REGISTRY, getRule } from '../../../src/core/rules/registry';
import { classifyRuleLayer } from '../../../src/core/rules/universal-hierarchy/layer1Evaluator';
import type { AnalyzerContext } from '../../../src/core/types';
import {
    MONOLITHIC_SWITCH_SOURCE,
    TABLE_DISPATCH_SOURCE,
    TS_WRAP_BAD,
    TS_ZERO_ARG_DELEGATION_BAD,
    buildEvolutionCtx,
    buildMonolithicTemplateSource,
} from './validate-rule-generalization-fixtures';

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '..', '..', '..');

function makeAnalyzerCtx(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
): AnalyzerContext {
    return {
        filePath,
        content,
        config: {},
        options,
    } as unknown as AnalyzerContext;
}

describe('Rule Generalization Analyzers, Dispatchers & Pyramid Integration', () => {
    it('evaluates GOV-EXC-003 silent exception patterns and dispatch/template complexity rules', () => {
        const tsBadViolations = checkJsTsSilentExceptions([
            'try {',
            '    doWork();',
            '} catch (err) {',
            '    void 0;',
            '}',
        ]);
        expect(tsBadViolations).toHaveLength(1);
        expect(tsBadViolations[0].ruleId).toBe(GOV_EXC_SILENT_RULE_ID);

        const tsGoodViolations = checkJsTsSilentExceptions([
            'try {',
            '    doWork();',
            '} catch (err) {',
            '    // best-effort cleanup on shutdown',
            '}',
        ]);
        expect(tsGoodViolations).toHaveLength(0);

        const pyBadViolations = checkPythonSilentExceptions([
            'try:',
            '    do_work()',
            'except Exception as e:',
            '    _ = e',
        ]);
        expect(pyBadViolations).toHaveLength(1);
        expect(pyBadViolations[0].ruleId).toBe(GOV_EXC_SILENT_RULE_ID);

        const pyGoodViolations = checkPythonSilentExceptions([
            'try:',
            '    do_work()',
            'except Exception as e:',
            '    # expected during shutdown',
            '    pass',
        ]);
        expect(pyGoodViolations).toHaveLength(0);

        const dispCtx = buildEvolutionCtx('', 'src/dispatcher.ts', { maxDispatchBranches: 8 });
        const badDispIssues = auditDispatchComplexity(
            MONOLITHIC_SWITCH_SOURCE,
            'src/dispatcher.ts',
            dispCtx,
        );
        expect(badDispIssues).toHaveLength(1);
        expect(badDispIssues[0].rule).toBe(ARCH_DISP_RULE_ID);
        expect(
            auditDispatchComplexity(TABLE_DISPATCH_SOURCE, 'src/dispatcher.ts', dispCtx),
        ).toHaveLength(0);

        const closureEntries = Array.from(
            { length: 20 },
            (_, i) => `    'flag-${i + 1}': (opt, v) => { opt.f${i + 1} = v; },`,
        ).join('\n');
        const badClosureTable = `const BOOL_SETTERS: Record<string, (opt: any, v: boolean) => void> = {\n${closureEntries}\n};`;
        const closureCtx = buildEvolutionCtx(badClosureTable, 'src/dispatcher.ts', {
            maxDispatcherClosures: 15,
        });
        const closureFinding = auditDispatchComplexity(
            badClosureTable,
            'src/dispatcher.ts',
            closureCtx,
        ).find((i) => i.rule === 'ARCH-DSP-002');
        expect(closureFinding?.detail.closureCount).toBe(20);

        const cliContent = fs.readFileSync(
            path.join(AUTO_REFACTOR_ROOT, 'src', 'cli', 'cli-parser.ts'),
            'utf8',
        );
        const cliClosures = auditDispatchComplexity(
            cliContent,
            'src/cli/cli-parser.ts',
            closureCtx,
        ).filter((i) => i.rule === 'ARCH-DSP-002');
        expect(cliClosures).toHaveLength(0);

        const badTemplate = buildMonolithicTemplateSource(140);
        const templateCtx = buildEvolutionCtx(
            badTemplate,
            'src/presentation/dashboard-template.ts',
            {
                maxTemplateFunctionLines: 100,
                minTemplateTagCount: 8,
            },
        );
        const templateIssue = auditTemplateComplexity(
            badTemplate,
            'src/presentation/dashboard-template.ts',
            templateCtx,
        ).find((i) => i.rule === RULE_ARCH_TEMPLATE_COMPLEXITY);
        expect(templateIssue?.detail.ruleId).toBe('ARCH-TMP-001');

        const goodComponent =
            'function renderMetricCard(title: string, value: number): string {\n    return `<div class="metric-card"><span>${title}</span><b>${value}</b></div>`;\n}';
        expect(
            auditTemplateComplexity(goodComponent, 'src/presentation/metric-card.ts', templateCtx),
        ).toHaveLength(0);
    });

    it('integrates HygieneAnalyzer, ArchitectureAnalyzer, rule pyramid, and RULE_REGISTRY', () => {
        const hygiene = new HygieneAnalyzer();
        const wrapIssues = hygiene.analyze(
            undefined,
            makeAnalyzerCtx('src/test-wrapper.ts', TS_WRAP_BAD),
        );
        expect(wrapIssues.some((i) => i.rule === 'HYG-WRAP-001')).toBe(true);

        const redundantIssues = hygiene.analyze(
            undefined,
            makeAnalyzerCtx('src/test-redundant.ts', TS_ZERO_ARG_DELEGATION_BAD),
        );
        const redundantFinding = redundantIssues.find((i) => i.rule === 'HYG-WRAP-002');
        expect(redundantFinding?.severity).toBe('info');

        const arch = new ArchitectureAnalyzer();
        const emptySourceFile = undefined as unknown as SourceFile;
        const dispIssues = arch.analyze(
            emptySourceFile,
            makeAnalyzerCtx('src/domain/dispatcher.ts', MONOLITHIC_SWITCH_SOURCE, {
                maxDispatchBranches: 8,
            }),
        );
        expect(dispIssues.some((i) => i.rule === 'ARCH-DISP-001')).toBe(true);

        const decoupleIssues = arch.analyze(
            emptySourceFile,
            makeAnalyzerCtx(
                'src/domain/analyzer-service.ts',
                "import { Parser } from 'oxc-parser';\nexport class CustomService {}",
            ),
        );
        expect(decoupleIssues.some((i) => i.rule === 'ARCH-DEC-002')).toBe(true);

        const templateMonolith = buildMonolithicTemplateSource(130);
        const templateIssues = arch.analyze(
            emptySourceFile,
            makeAnalyzerCtx('src/presentation/view.ts', templateMonolith, {
                maxTemplateFunctionLines: 100,
                minTemplateTagCount: 8,
            }),
        );
        expect(templateIssues.some((i) => i.rule === 'ARCH-TMP-001')).toBe(true);

        expect(classifyRuleLayer('HYG-WRAP-001')).toBe('layer1_universal');
        expect(classifyRuleLayer('HYG-WRAP-002')).toBe('layer1_universal');
        expect(classifyRuleLayer('ARCH-DISP-001')).toBe('layer1_universal');
        expect(classifyRuleLayer('ARCH-DEC-002')).toBe('layer1_universal');
        expect(classifyRuleLayer('ARCH-TMP-001')).toBe('layer1_universal');
        expect(classifyRuleLayer('GOV-EXC-003')).toBe('layer2_family');

        const expectedRegistryRows: Array<[string, string, string?]> = [
            ['HYG-WRAP-001', 'hygiene'],
            ['HYG-WRAP-002', 'hygiene', 'info'],
            ['GOV-EXC-003', 'governance'],
            ['ARCH-DISP-001', 'architecture'],
            ['ARCH-DEC-002', 'architecture'],
            ['ARCH-TMP-001', 'architecture'],
        ];
        for (const [ruleId, analyzerName, expectedSeverity] of expectedRegistryRows) {
            const registered = getRule(ruleId);
            expect(registered?.analyzer).toBe(analyzerName);
            expect(registered?.canonical).toBe(true);
            if (expectedSeverity) {
                expect(registered?.defaultSeverity).toBe(expectedSeverity);
            }
        }
        expect(RULE_REGISTRY.length).toBeGreaterThan(0);
    });
});
