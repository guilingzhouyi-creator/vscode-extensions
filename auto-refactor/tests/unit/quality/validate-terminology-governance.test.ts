/**
 * Module: Unit Test — Terminology Constraints & Governance Engine
 * File Path: tests/unit/quality/validate-terminology-governance.test.ts
 * Architecture Role: Unit suite verifying cross-analyzer terminology constraints,
 *   lexicon sanitization/whitelisting, scoring deduction mappings, and sparse activation.
 * Dependencies & Triggers: Consumes vitest, terminology-engine, CommentAnalyzer, DocsAnalyzer,
 *   DIMENSION_RULES, buildFileAuditIndex, and activateSparseAnalyzers; executed via `vitest run`
 *   or `test-parallel` filter `validate-terminology-governance`.
 * Responsibilities:
 *   1. Verify masking of code spans, formulas, rule IDs, and technical whitelists.
 *   2. Verify bidirectional bilingual detection across all 4 prohibited categories.
 *   3. Assert CommentAnalyzer (CMT-TRM-001) and DocsAnalyzer (DOC-TRM-001) behavior.
 *   4. Verify scoring table mappings and preflight index sparse activation.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { CommentAnalyzer } from '../../../src/analyzers/comments';
import { DocsAnalyzer } from '../../../src/analyzers/docs';
import { NodeKind } from '../../../src/core/ast/multilang';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { getDefaultConfig } from '../../../src/core/config/config';
import {
    auditTerminologyProse,
    sanitizeLineForTerminology,
} from '../../../src/core/governance/terminology-engine';
import { buildFileAuditIndex } from '../../../src/core/preflight/audit-index';
import { activateSparseAnalyzers } from '../../../src/core/preflight/sparse-activator';
import { DIMENSION_RULES } from '../../../src/core/scoring/dimension-rule-table';
import type { AnalyzerContext, CommentLevel, Issue } from '../../../src/core/types';

function createAnalyzerContext(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
    commentLevel?: CommentLevel,
): AnalyzerContext {
    const config = getDefaultConfig('.');
    if (commentLevel !== undefined) {
        config.commentLevel = commentLevel;
    }
    return {
        filePath,
        content,
        root: { kind: NodeKind.SourceFile, children: [] },
        adapter: new OxcAdapter(),
        config,
        options,
    };
}

describe('Terminology Constraints & Governance Engine Suite', () => {
    it('masks code spans, formulas, and rule IDs while preserving technical terms', () => {
        const maskedCode = sanitizeLineForTerminology(
            'Use `absolute path` or `temporary buffer` in functions.',
        );
        expect(maskedCode).not.toContain('absolute path');
        expect(maskedCode).toContain('__CODE_SPAN__');

        const maskedFormula = sanitizeLineForTerminology(
            'When calculating $\\Delta Q = 100\\%$, keep stability.',
        );
        expect(maskedFormula).not.toContain('100%');

        const maskedRule = sanitizeLineForTerminology('Rule CMT-TRM-001 protects comment quality.');
        expect(maskedRule).toContain('__RULE_ID__');

        expect(
            auditTerminologyProse('系统采用绝对路径与临时缓冲区进行全量编译和垃圾回收。'),
        ).toHaveLength(0);
        expect(
            auditTerminologyProse(
                'Garbage-collected runtimes allocate temporary objects using absolute coordinates.',
            ),
        ).toHaveLength(0);
        expect(auditTerminologyProse('在暂存区中对占位符进行切片审查。')).toHaveLength(0);
    });

    it('detects all 4 prohibited terminology categories in Chinese and English', () => {
        const tempZhFindings = auditTerminologyProse('这是一个临时方案，先这样凑合用一下。');
        expect(tempZhFindings.length).toBeGreaterThanOrEqual(2);
        expect(tempZhFindings.some((finding) => finding.category === 'temporary')).toBe(true);

        const tempEnFindings = auditTerminologyProse('This is a hacky fix for now.');
        expect(tempEnFindings.length).toBeGreaterThanOrEqual(1);
        expect(tempEnFindings.some((finding) => finding.term === 'hacky')).toBe(true);

        const tempBatchFindings = auditTerminologyProse('Testing with temp fix for pass 1 in w1.');
        expect(tempBatchFindings.length).toBeGreaterThanOrEqual(2);
        expect(tempBatchFindings.some((finding) => finding.category === 'temporary')).toBe(true);

        const hypAffZhFindings =
            auditTerminologyProse('本系统实现工业级极致性能，零缺陷且绝对化安全。');
        expect(hypAffZhFindings.length).toBeGreaterThanOrEqual(2);

        const hypAffEnFindings = auditTerminologyProse(
            'Provides a bulletproof and flawless architecture that is state-of-the-art.',
        );
        expect(hypAffEnFindings.length).toBeGreaterThanOrEqual(2);

        const hypNegZhFindings = auditTerminologyProse('旧模块代码一团糟，是一堆毫无价值的废物。');
        expect(hypNegZhFindings.length).toBeGreaterThanOrEqual(2);

        const hypNegEnFindings = auditTerminologyProse(
            'The legacy parser is total crap and garbage.',
        );
        expect(hypNegEnFindings.length).toBeGreaterThanOrEqual(1);

        const metaZhFindings = auditTerminologyProse(
            '调整文案语调为低调中肯、求真务实，移除宣扬性词汇。',
        );
        expect(metaZhFindings.length).toBeGreaterThanOrEqual(2);

        const metaEnFindings = auditTerminologyProse(
            'We need to tone down the text and stay humble with pragmatic wording.',
        );
        expect(metaEnFindings.length).toBeGreaterThanOrEqual(1);
    });

    it('enforces CMT-TRM-001 inside CommentAnalyzer without flagging clean six-field headers', () => {
        const analyzer = new CommentAnalyzer();

        const cleanSource = [
            '/**',
            ' * Module: Test',
            ' * File Path: src/example.ts',
            ' * Architecture Role: Test Module',
            ' * Dependencies & Triggers: none',
            ' * Responsibilities: Provides test functions',
            ' * Exit Semantics & Design Rationale: Deterministic',
            ' */',
            'export const value = 42;',
        ].join('\n');

        const cleanIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/example.ts', cleanSource, { level: 'standard' }, 'standard'),
        );
        expect(cleanIssues.filter((issue) => issue.rule === 'CMT-TRM-001')).toHaveLength(0);

        const dirtySource = [
            '/**',
            ' * Module: Test',
            ' * File Path: src/example.ts',
            ' * Architecture Role: Test Module',
            ' * Dependencies & Triggers: none',
            ' * Responsibilities: Provides test functions',
            ' * Exit Semantics & Design Rationale: Deterministic',
            ' */',
            '// 临时方案，凑合处理',
            'export const value = 42;',
        ].join('\n');

        const dirtyIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/example.ts', dirtySource, { level: 'standard' }, 'standard'),
        );
        const cmtTrmDirty = dirtyIssues.filter((issue) => issue.rule === 'CMT-TRM-001');
        expect(cmtTrmDirty.length).toBeGreaterThanOrEqual(1);
        expect(cmtTrmDirty[0].severity).toBe('warning');
    });

    it('enforces DOC-TRM-001 inside DocsAnalyzer while exempting code fences', () => {
        const analyzer = new DocsAnalyzer();

        const cleanDoc = [
            '# Technical Architecture Specification',
            '',
            'This module coordinates file preprocessing and incremental indexing.',
            '',
            '```ts',
            '// Code fences are exempt from terminology matching',
            'const temporary = true;',
            '```',
        ].join('\n');

        const cleanIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('docs/spec.md', cleanDoc),
        );
        expect(cleanIssues.filter((issue) => issue.rule === 'DOC-TRM-001')).toHaveLength(0);

        const dirtyDoc = [
            '# Product Overview',
            '',
            '这是一套工业级极致天花板架构，彻底解决所有崩溃。',
        ].join('\n');

        const dirtyIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('docs/spec.md', dirtyDoc),
        );
        const docTrmDirty = dirtyIssues.filter((issue) => issue.rule === 'DOC-TRM-001');
        expect(docTrmDirty.length).toBeGreaterThanOrEqual(1);
        expect(docTrmDirty[0].severity).toBe('warning');
    });

    it('maps CMT-TRM-001 and DOC-TRM-001 into expected quality scoring dimensions', () => {
        const cmtFinding: Issue = {
            id: 'comments:CMT-TRM-001:src/a.ts:1',
            analyzer: 'comments',
            rule: 'CMT-TRM-001',
            message: 'Comment prose contains non-objective terminology',
            severity: 'warning',
            location: {
                file: 'src/a.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
            detail: {},
        };

        const cmtDeductions = DIMENSION_RULES.filter(
            (entry) => entry.analyzer === 'comments' && entry.covers(cmtFinding),
        );
        expect(cmtDeductions.length).toBeGreaterThan(0);
        expect(cmtDeductions[0].dimension).toBe('commentQuality');

        const docFinding: Issue = {
            id: 'docs:DOC-TRM-001:docs/a.md:1',
            analyzer: 'docs',
            rule: 'DOC-TRM-001',
            message: 'Documentation prose contains non-objective terminology',
            severity: 'warning',
            location: {
                file: 'docs/a.md',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
            detail: {},
        };

        const docDeductions = DIMENSION_RULES.filter(
            (entry) => entry.analyzer === 'docs' && entry.covers(docFinding),
        );
        expect(docDeductions.length).toBeGreaterThan(0);
        expect(docDeductions[0].dimension).toBe('standardization');
    });

    it('marks terminology sensitivity in preflight index and activates comments analyzer', () => {
        const docEntry = buildFileAuditIndex(
            'docs/overview.md',
            '# System Architecture\nProvides core system design documentation.',
        );
        expect(docEntry.risk.isTerminologySensitive).toBe(true);

        const codeWithHighComments = [
            '// Architectural comment line 1',
            '// Architectural comment line 2',
            '// Architectural comment line 3',
            'export const value = 1;',
        ].join('\n');
        const codeEntry = buildFileAuditIndex('src/core/helper.ts', codeWithHighComments);
        expect(codeEntry.risk.isTerminologySensitive).toBe(true);

        const sparsePlan = activateSparseAnalyzers(
            ['comments', 'docs', 'complexity', 'hygiene'],
            [codeEntry, docEntry],
            {
                mode: 'CHANGESET',
                reason: 'Git modified files',
                targetFiles: ['src/core/helper.ts', 'docs/overview.md'],
            },
            new Set(['src/core/helper.ts', 'docs/overview.md']),
        );

        expect(sparsePlan.selectedFiles).toContain('src/core/helper.ts');
        expect(sparsePlan.fileAnalyzerMap['src/core/helper.ts'] ?? []).toContain('comments');
    });
});
