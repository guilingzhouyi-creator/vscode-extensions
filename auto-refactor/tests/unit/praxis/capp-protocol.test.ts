/**
 * Module: Unit Tests — Compact Agent Prompt Protocol (CAPP) & Slice Audit
 * File Path: tests/unit/praxis/capp-protocol.test.ts
 * Architecture Role: Verifies the Compact Agent Prompt Protocol contract and the
 *   `auditAgentSlice` localized governance pipeline through the built `dist/api` surface.
 * Dependencies & Triggers: Vitest suite; loads built runtime `dist/api` (`formatCompactGuardDirective`,
 *   `formatCompactAgentPrompt`, `defaultPraxisSliceAuditService`).
 * Responsibilities:
 *   1. Assert `formatCompactGuardDirective` conforms to `[GUARD|<SEV>|<RULE>] <FILE>:<LINE>`
 *      without doubled sentence terminators;
 *   2. Assert `formatCompactAgentPrompt` computes reproducible `tokenSavingsRatio` and emits
 *      `PASS` on an empty slice with zero saving;
 *   3. Assert `defaultPraxisSliceAuditService.auditAgentSlice` returns a valid CAPP payload.
 * Exit Semantics & Design Rationale: Pure in-memory assertions against built runtime exports.
 */

import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';
import {
    estimateNarrowTokens,
    estimateTokens,
    measureJsonBaseline,
} from '../../../src/core/guidance/token-estimate';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { formatCompactGuardDirective, formatCompactAgentPrompt, defaultPraxisSliceAuditService } =
    requireFromHere('../../../dist/api') as typeof import('../../../src/api');

describe('Compact Agent Prompt Protocol (CAPP) & Slice Audit', () => {
    it('formats an actionable single-line directive without doubled terminators', () => {
        const mockIssue: Issue = {
            id: 'perf:PRF-IO-001:src/core/cache.ts:243',
            analyzer: 'performance',
            rule: 'PRF-IO-001',
            severity: 'error',
            message: "Synchronous 'fs.readFileSync' blocks event loop.",
            location: {
                file: 'src/core/cache.ts',
                start: { line: 243, column: 15 },
                end: { line: 243, column: 35 },
            },
            detail: {},
            suggestion: "await fs.promises.readFile(path, 'utf8')",
        };

        const directive = formatCompactGuardDirective(mockIssue);
        expect(directive.severity).toBe('BLOCK');
        expect(directive.ruleId).toBe('PRF-IO-001');
        expect(directive.file).toBe('cache.ts');
        expect(directive.line).toBe(243);
        expect(directive.renderedDirective).toBe(
            "[GUARD|BLOCK|PRF-IO-001] cache.ts:243 -> Synchronous 'fs.readFileSync' blocks event loop. Fix: await fs.promises.readFile(path, 'utf8').",
        );
        expect(directive.renderedDirective.includes('..')).toBe(false);
    });

    it('synthesizes CAPP prompt with reproducible token savings and PASS verdict on clear slice', () => {
        const issues: Issue[] = [
            {
                id: 'i1',
                analyzer: 'performance',
                rule: 'PRF-IO-001',
                severity: 'error',
                message: 'Sync IO in async method',
                location: {
                    file: 'src/core/cache.ts',
                    start: { line: 243, column: 1 },
                    end: { line: 243, column: 20 },
                },
                detail: {},
                suggestion: 'Use await readFile',
            },
            {
                id: 'i2',
                analyzer: 'governance',
                rule: 'GOV-TYP-006',
                severity: 'warning',
                message: 'Missing return type on exported function',
                location: {
                    file: 'src/core/cache.ts',
                    start: { line: 240, column: 1 },
                    end: { line: 240, column: 20 },
                },
                detail: {},
                suggestion: 'Add : Promise<void>',
            },
        ];

        const prompt = formatCompactAgentPrompt('src/core/cache.ts#L240-245', issues);
        expect(prompt.protocolVersion).toBe('1.0');
        expect(prompt.verdict).toBe('BLOCK');
        expect(prompt.directives).toHaveLength(2);

        const estimatedTokens = estimateTokens(prompt.compactPromptText);
        const baselineTokens = estimateNarrowTokens(
            Math.max(prompt.compactPromptText.length, measureJsonBaseline(issues)),
        );
        const expectedRatio = Number(
            (1 - estimatedTokens / Math.max(1, baselineTokens)).toFixed(2),
        );
        expect(prompt.tokenSavingsRatio).toBe(expectedRatio);
        expect(prompt.tokenSavingsRatio).toBeGreaterThan(0);
        expect(prompt.compactPromptText.length).toBeLessThan(JSON.stringify(issues).length);
        expect(prompt.compactPromptText).toContain(
            '[CAPP:v1.0] src/core/cache.ts#L240-245 -> BLOCK',
        );

        const clearPrompt = formatCompactAgentPrompt('src/core/cache.ts#L240-245', []);
        expect(clearPrompt.verdict).toBe('PASS');
        expect(clearPrompt.directives).toHaveLength(0);
        expect(clearPrompt.tokenSavingsRatio).toBe(0);
        expect(clearPrompt.compactPromptText).toContain('(all clear)');
    });

    it('audits an incremental slice via defaultPraxisSliceAuditService', async () => {
        const oldCode = `export function compute(): number {\n  return 42;\n}`;
        const newCode = `export function compute(): number {\n  const x = 42;\n  return x;\n}`;

        const verdict = await defaultPraxisSliceAuditService.auditAgentSlice({
            filePath: 'src/example.ts',
            oldContent: oldCode,
            newContent: newCode,
            changedLines: [2],
        });

        expect(verdict.protocolVersion).toBe('1.0');
        expect(verdict.verdict === 'PASS' || verdict.verdict === 'WARN').toBe(true);
    });
});
