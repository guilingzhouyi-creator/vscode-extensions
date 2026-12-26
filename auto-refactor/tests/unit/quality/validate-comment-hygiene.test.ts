/**
 * Verifies language-agnostic comment hygiene rules: mojibake (`CMT-MOJI-001`),
 * comment width and opt-in directive exemptions (`CMT-WID-001`), separator consistency
 * (`CMT-SEP-001`), small-module banners (`CMT-BAN-001`), and level gating.
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import type { AnalyzerContext, CommentLevel, Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { CommentAnalyzer } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

const HEADER = [
    '/**',
    ' * Module: Probe',
    ' * File Path: src/probe.ts',
    ' * Architecture Role: Fixture',
    ' * Dependencies & Triggers: none',
    ' * Responsibilities: fixture',
    ' * Exit Semantics & Design Rationale: fixture',
    ' */',
];

const analyzer = new CommentAnalyzer();

function analyzeComment(
    content: string,
    level: CommentLevel,
    extraOptions: Record<string, unknown> = {},
): Issue[] {
    const context: AnalyzerContext = {
        filePath: 'src/probe.ts',
        content,
        options: { level, ...extraOptions },
        config: { commentLevel: level } as unknown as AnalyzerContext['config'],
        root: undefined as unknown as AnalyzerContext['root'],
        adapter: undefined as unknown as AnalyzerContext['adapter'],
    };
    return analyzer.analyze(undefined, context);
}

function rulesOf(content: string, level: CommentLevel): Set<string> {
    return new Set(analyzeComment(content, level).map((issue) => issue.rule));
}

describe('comment hygiene rules', () => {
    it('detects replacement character mojibake (CMT-MOJI-001) at error severity', () => {
        const mojibake = HEADER.concat(['const cafe = "\uFFFD";']).join('\n');
        const issues = analyzeComment(mojibake, 'standard').filter(
            (issue) => issue.rule === 'CMT-MOJI-001',
        );

        expect(issues).toHaveLength(1);
        expect(issues[0].severity).toBe('error');
    });

    it('enforces comment width on comments only while exempting tool directives', () => {
        const longComment = HEADER.concat(['// ' + 'x'.repeat(130), 'export const ok = 1;']).join(
            '\n',
        );
        const directive = HEADER.concat([
            '// eslint-disable-next-line no-console ' + 'y'.repeat(120),
            'export const ok = 1;',
        ]).join('\n');
        const longCode = HEADER.concat([
            'export const longCodeLine = "' + 'z'.repeat(140) + '";',
        ]).join('\n');

        expect(rulesOf(longComment, 'standard').has('CMT-WID-001')).toBe(true);
        expect(rulesOf(directive, 'standard').has('CMT-WID-001')).toBe(false);
        expect(rulesOf(longCode, 'standard').has('CMT-WID-001')).toBe(false);
    });

    it('requires directive tokens to be project-declared rather than hardcoded', () => {
        const projectDirective = HEADER.concat([
            '// acme:ignore-next-line reason="generated" ' + 'w'.repeat(80),
            'export const ok = 1;',
        ]).join('\n');

        expect(rulesOf(projectDirective, 'standard').has('CMT-WID-001')).toBe(true);
        const declared = analyzeComment(projectDirective, 'standard', {
            directiveTokens: ['acme:ignore-next-line'],
        });
        expect(declared.some((issue) => issue.rule === 'CMT-WID-001')).toBe(false);
    });

    it('flags mixed separator styles (CMT-SEP-001) while keeping bare dividers exempt', () => {
        const mixed = HEADER.concat([
            '# ── Section A ──',
            'export const a = 1;',
            '# ──────── Section B',
            'export const b = 2;',
        ]).join('\n');
        const bareOnly = HEADER.concat([
            '# ──────────────────',
            'export const a = 1;',
            '// ──────────────────',
        ]).join('\n');

        expect(rulesOf(mixed, 'standard').has('CMT-SEP-001')).toBe(true);
        expect(rulesOf(bareOnly, 'standard').has('CMT-SEP-001')).toBe(false);
    });

    it('scopes banner prohibitions (CMT-BAN-001) to modules below 150 lines', () => {
        const smallBanner = ['# ══════════════════', 'export const a = 1;'].join('\n');
        const largeBanner = [
            '# ══════════════════',
            ...Array.from({ length: 160 }, (_, i) => `export const value${i} = ${i};`),
        ].join('\n');

        expect(rulesOf(smallBanner, 'standard').has('CMT-BAN-001')).toBe(true);
        expect(rulesOf(largeBanner, 'standard').has('CMT-BAN-001')).toBe(false);
    });

    it('gates stylistic rules behind standard while running CMT-MOJI-001 from basic', () => {
        const longComment = HEADER.concat(['// ' + 'x'.repeat(130), 'export const ok = 1;']).join(
            '\n',
        );
        const mojibake = HEADER.concat(['const cafe = "\uFFFD";']).join('\n');
        const basicRules = rulesOf(longComment, 'basic');

        expect(basicRules.has('CMT-MOJI-001')).toBe(false);
        expect(basicRules.has('CMT-WID-001')).toBe(false);
        expect(basicRules.has('CMT-BAN-001')).toBe(false);
        expect(basicRules.has('CMT-SEP-001')).toBe(false);
        expect(rulesOf(mojibake, 'basic').has('CMT-MOJI-001')).toBe(true);
    });
});
