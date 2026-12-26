/**
 * Module: Unit Tests — Context-Aware Elastic Complexity Budget
 * File Path: tests/unit/governance/validate-elastic-complexity-budget.test.ts
 * Architecture Role: Verifies Elastic Complexity Budget (ECB) multipliers, algorithmic proof
 *   exemptions, CPX-BUD-001 / CPX-JST-001 emission, and file-level cumulative budgets.
 * Dependencies & Triggers: Imports evaluateElasticComplexityBudget and
 *   evaluateFileCumulativeBudget; executed under vitest.
 * Responsibilities:
 *   1. Assert language multipliers (rust, gd, ts), role multipliers (tool_script, cli),
 *      and blast-radius multipliers (exported vs private helper).
 *   2. Assert algorithmic-proof exemptions, CPX-JST-001, CPX-BUD-001, and cumulative budgets.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests covering all 8 legacy suites.
 */

import { describe, expect, it } from 'vitest';
import {
    evaluateElasticComplexityBudget,
    evaluateFileCumulativeBudget,
} from '../../../src/core/intelligence/elastic-complexity-budget';

describe('Elastic Complexity Budget', () => {
    it('applies language multipliers and normalized extension aliases (rust/rs, gdscript/gd, ts)', () => {
        const rustResult = evaluateElasticComplexityBudget(
            {
                name: 'match_tokens',
                filePath: 'src/parser.rs',
                language: 'rust',
                cc: 14,
                loc: 40,
                maxDepth: 2,
                startLine: 1,
                startColumn: 1,
            },
            10,
            20,
        );
        expect(rustResult.isExceeded).toBe(false);
        expect(rustResult.multipliers.language).toBeGreaterThan(1.0);

        const tsResult = evaluateElasticComplexityBudget(
            {
                name: 'handleRequest',
                filePath: 'src/api/handler.ts',
                language: 'typescript',
                cc: 14,
                loc: 40,
                maxDepth: 4,
                startLine: 1,
                startColumn: 1,
            },
            10,
            20,
        );
        expect(tsResult.isExceeded).toBe(true);

        const rsShort = evaluateElasticComplexityBudget(
            {
                name: 'parse_stream',
                filePath: 'src/lib.rs',
                language: 'rs',
                cc: 15,
                loc: 30,
                maxDepth: 2,
                startLine: 1,
                startColumn: 1,
            },
            10,
            20,
        );
        const gdShort = evaluateElasticComplexityBudget(
            {
                name: '_on_event',
                filePath: 'scripts/hero.gd',
                language: 'gd',
                cc: 13,
                loc: 30,
                maxDepth: 2,
                startLine: 1,
                startColumn: 1,
            },
            10,
            20,
        );
        expect(rsShort.multipliers.language).toBeGreaterThan(1.2);
        expect(gdShort.multipliers.language).toBeGreaterThan(1.1);
        expect(rsShort.isExceeded).toBe(false);
        expect(gdShort.isExceeded).toBe(false);
    });

    it('applies role, domain algorithmic proof, and blast-radius multipliers', () => {
        const toolResult = evaluateElasticComplexityBudget(
            {
                name: 'migrate_legacy_data',
                filePath: 'scripts/migrate.ts',
                language: 'ts',
                cc: 13,
                loc: 50,
                maxDepth: 2,
                startLine: 1,
                startColumn: 1,
                role: 'tool_script',
            },
            10,
            20,
        );
        expect(toolResult.multipliers.role).toBe(1.4);
        expect(toolResult.isExceeded).toBe(false);

        const cliResult = evaluateElasticComplexityBudget(
            {
                name: 'dispatchCommand',
                filePath: 'src/cli/dispatcher.ts',
                language: 'ts',
                cc: 15,
                loc: 50,
                maxDepth: 3,
                startLine: 1,
                startColumn: 1,
                role: 'application_cli',
            },
            10,
            20,
        );
        expect(cliResult.multipliers.role).toBe(0.8);
        expect(cliResult.isExceeded).toBe(true);

        const algoResult = evaluateElasticComplexityBudget(
            {
                name: 'traverse_ast_nodes',
                filePath: 'src/core/ast/traverse.ts',
                language: 'ts',
                cc: 18,
                loc: 60,
                maxDepth: 2,
                startLine: 1,
                startColumn: 1,
                role: 'headless_domain_core',
                hasDocContract: true,
            },
            10,
            20,
        );
        expect(algoResult.hasAlgorithmicProof).toBe(true);
        expect(algoResult.multipliers.domain).toBe(1.35);
        expect(algoResult.isUnjustified).toBe(false);

        const privateFn = {
            name: 'internalHelper',
            filePath: 'src/core/helper.ts',
            language: 'ts',
            cc: 17,
            loc: 40,
            maxDepth: 2,
            startLine: 1,
            startColumn: 1,
            isExported: false,
        };
        const privateResult = evaluateElasticComplexityBudget(privateFn, 12, 20);
        const exportedResult = evaluateElasticComplexityBudget(
            { ...privateFn, name: 'publicApi', isExported: true },
            12,
            20,
        );
        expect(privateResult.multipliers.blastRadius).toBe(1.2);
        expect(exportedResult.multipliers.blastRadius).toBe(1.0);
        expect(privateResult.isExceeded).toBe(false);
        expect(exportedResult.isExceeded).toBe(true);
    });

    it('emits CPX-JST-001, CPX-BUD-001, and file-level cumulative budget findings', () => {
        const nestedResult = evaluateElasticComplexityBudget(
            {
                name: 'processOrder',
                filePath: 'src/services/order.ts',
                language: 'ts',
                cc: 16,
                loc: 80,
                maxDepth: 5,
                startLine: 10,
                startColumn: 1,
            },
            10,
            20,
        );
        expect(nestedResult.isUnjustified).toBe(true);
        const jstIssue = nestedResult.issues.find((i) => i.rule === 'CPX-JST-001');
        expect(jstIssue?.message).toContain('depth 5');

        const overBudgetResult = evaluateElasticComplexityBudget(
            {
                name: 'monolithicHandler',
                filePath: 'src/handlers/huge.ts',
                language: 'ts',
                cc: 25,
                loc: 120,
                maxDepth: 4,
                startLine: 1,
                startColumn: 1,
            },
            10,
            20,
        );
        const budIssue = overBudgetResult.issues.find((i) => i.rule === 'CPX-BUD-001');
        expect(budIssue?.severity).toBe('error');

        expect(evaluateFileCumulativeBudget('src/small.ts', 80, [3, 4, 2])).toBeNull();
        const heavyIssue = evaluateFileCumulativeBudget(
            'src/accumulated.ts',
            250,
            [12, 11, 10, 9, 8, 7, 6],
        );
        expect(heavyIssue?.rule).toBe('CPX-BUD-001');
    });
});
