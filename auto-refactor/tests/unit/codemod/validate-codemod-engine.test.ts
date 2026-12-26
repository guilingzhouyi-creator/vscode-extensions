/**
 * Module: Unit Tests — Codemod Engine & Automated Repair Transforms
 * File Path: tests/unit/codemod/validate-codemod-engine.test.ts
 * Architecture Role: Verifies line-ending preservation, indentation helpers, coordinate-to-offset
 *   mapping, overlap conflict filtering, built-in AST repair transforms, and PatchEngine unified
 *   diff / dry-run / rule whitelist behavior.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes public
 *   exports from `src/core/codemod`.
 * Responsibilities:
 *   1. Assert FormatPreserver line-ending detection, normalization, and block indentation;
 *   2. Assert TextEditApplier coordinate mapping, single edits, and overlapping edit resolution;
 *   3. Assert built-in transforms (unused-imports, extract-constant, simplify-boolean,
 *      jsdoc-template, trampoline detection and inlining);
 *   4. Assert PatchEngine unified diff formatting, dry-run patching, and rule whitelist filtering.
 * Exit Semantics & Design Rationale: Pure deterministic in-memory assertions with zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    FormatPreserver,
    PatchEngine,
    TextEditApplier,
    createExtractConstantFix,
    createJsDocTemplateFix,
    createSimplifyBooleanFix,
    createTrampolineInlineFix,
    createUnusedImportFix,
    detectVacuousTrampoline,
} from '../../../src/core/codemod';

const SAMPLE_RULE_SOURCE =
    "import { used, unused } from './dep';\n\nfunction calculate() {\n    return 42;\n}\n";

describe('Codemod Engine Validation Suite', () => {
    it('preserves line endings and computes indentation via FormatPreserver', () => {
        const lfText = 'line1\nline2\nline3\n';
        const crlfText = 'line1\r\nline2\r\nline3\r\n';

        expect(FormatPreserver.detectLineEnding(lfText)).toBe('\n');
        expect(FormatPreserver.detectLineEnding(crlfText)).toBe('\r\n');
        expect(FormatPreserver.normalizeLineEndings('a\r\nb\nc', '\n')).toBe('a\nb\nc');
        expect(FormatPreserver.indentBlock('foo\nbar\nbaz', '    ', '\n')).toBe(
            'foo\n    bar\n    baz',
        );
        expect(FormatPreserver.getLineIndentation('    const x = 1;')).toBe('    ');
        expect(FormatPreserver.getLineIndentation('\t\tfunction f() {}')).toBe('\t\t');
        expect(FormatPreserver.getLineIndentation('noIndent();')).toBe('');
    });

    it('maps coordinates to offsets and drops overlapping edits safely in TextEditApplier', () => {
        const source = 'function test() {\n    const a = 10;\n    return a;\n}\n';
        const lineOffsets = TextEditApplier.buildLineOffsets(source);

        // Line 2: "    const a = 10;\n" (startCol 15 -> '1', endCol 17 -> after '0')
        const offsetStart = TextEditApplier.coordinateToOffset(lineOffsets, 2, 15, source.length);
        const offsetEnd = TextEditApplier.coordinateToOffset(lineOffsets, 2, 17, source.length);
        expect(source.slice(offsetStart, offsetEnd)).toBe('10');

        const singleEdit = TextEditApplier.applyEdits(source, [
            { startLine: 2, startCol: 15, endLine: 2, endCol: 17, newText: 'DEFAULT_MAX' },
        ]);
        expect(singleEdit.appliedCount).toBe(1);
        expect(singleEdit.skippedCount).toBe(0);
        expect(singleEdit.content).toContain('const a = DEFAULT_MAX;');

        const conflictEdit = TextEditApplier.applyEdits(source, [
            { startLine: 2, startCol: 5, endLine: 2, endCol: 17, newText: 'const b = 20;' },
            { startLine: 2, startCol: 11, endLine: 2, endCol: 13, newText: 'c' },
        ]);
        expect(conflictEdit.appliedCount).toBe(1);
        expect(conflictEdit.skippedCount).toBe(1);
        expect(conflictEdit.content).toContain('const b = 20;');
    });

    it('emits compliant descriptors for built-in AST transforms and trampoline inlining', () => {
        const context = PatchEngine.createContext('sample.ts', SAMPLE_RULE_SOURCE);

        const unusedImportFix = createUnusedImportFix(context, {
            line: 1,
            unusedSymbol: 'unused',
        });
        expect(unusedImportFix.ruleId).toBe('HYG-DED-001');
        expect(unusedImportFix.safetyLevel).toBe('guaranteed');

        const extractConstFix = createExtractConstantFix(context, {
            line: 4,
            startCol: 12,
            endCol: 14,
            literalValue: '42',
            suggestedName: 'MAGIC_ANSWER',
        });
        expect(extractConstFix.ruleId).toBe('magic-number');
        expect(extractConstFix.edits).toHaveLength(2);

        const boolFix = createSimplifyBooleanFix(context, {
            line: 4,
            startCol: 12,
            endCol: 24,
            replacementText: 'isReady',
        });
        expect(boolFix.ruleId).toBe('SIM-BOOL-001');
        expect(boolFix.edits[0].newText).toBe('isReady');

        const jsdocFix = createJsDocTemplateFix(context, {
            line: 3,
            summary: 'Calculates the primary domain metric.',
            params: [],
            returns: 'Computed metric integer.',
            concurrency: 'Single-thread async cooperative execution',
        });
        expect(jsdocFix.ruleId).toBe('CMT-DOC-001');
        expect(jsdocFix.edits[0].newText).toContain('/**');
        expect(jsdocFix.edits[0].newText).toContain('Calculates the primary domain metric.');
        expect(jsdocFix.edits[0].newText).toContain(
            'Concurrency: Single-thread async cooperative execution.',
        );

        const detection = detectVacuousTrampoline('export * from "./sub-module";\n');
        expect(detection.isTrampoline).toBe(true);
        expect(detection.reexports).toEqual(['./sub-module']);

        const consumerCode = "import { Item } from './core/data-structures';\n";
        const consumerContext = PatchEngine.createContext('src/consumer.ts', consumerCode);
        const inlineFix = createTrampolineInlineFix(consumerContext, {
            trampolinePath: './core/data-structures',
            targetModulePath: './core/data-structures/lru-cache',
        });
        expect(inlineFix.ruleId).toBe('ARCH-ABS-001');
        expect(inlineFix.edits).toHaveLength(1);
        const patched = TextEditApplier.applyEdits(consumerCode, inlineFix.edits);
        expect(patched.content).toBe("import { Item } from './core/data-structures/lru-cache';\n");
    });

    it('generates unified diffs, dry-run patches, and respects rule whitelists in PatchEngine', () => {
        const engine = new PatchEngine();
        const source = 'line 1\nline 2\nline 3\n';
        const diff = engine.generateUnifiedDiff(
            'test.ts',
            source,
            'line 1\nline modified\nline 3\n',
        );

        expect(diff).toContain('--- a/test.ts');
        expect(diff).toContain('+++ b/test.ts');
        expect(diff).toContain('-line 2');
        expect(diff).toContain('+line modified');

        const context = PatchEngine.createContext('test.ts', source);
        const fix = createExtractConstantFix(context, {
            line: 2,
            startCol: 6,
            endCol: 7,
            literalValue: '2',
            suggestedName: 'TWO',
        });

        const dryRunOutcome = engine.applyFixes('test.ts', source, [fix], { dryRun: true });
        expect(dryRunOutcome.appliedFixCount).toBe(2);
        expect(dryRunOutcome.skippedConflictCount).toBe(0);
        expect(dryRunOutcome.unifiedDiff.length).toBeGreaterThan(0);
        expect(dryRunOutcome.patchedContent).toContain('const TWO = 2;');

        const filteredOutcome = engine.applyFixes('test.ts', source, [fix], {
            dryRun: true,
            rules: ['OTHER-RULE'],
        });
        expect(filteredOutcome.appliedFixCount).toBe(0);
        expect(filteredOutcome.unifiedDiff).toBe('');
    });
});
