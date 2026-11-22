/**
 * Module: Unit Tests — Incremental MoE AST Slice Self-Audit
 * File Path: tests/unit/diff/validate-self-slice-audit.test.ts
 * Architecture Role: Verifies AST slice isolation on line deltas, Sparse MoE CED cold bypass
 *   bounds, combined slice expert dispatch unions, and `self-gate slice --smoke` CLI execution.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); imports
 *   `ASTSliceExtractor` and `SparseMoEGateRouter` from `src/core/router` and spawns built
 *   `dist/index.js self-gate slice --smoke --severity warning`.
 * Responsibilities:
 *   1. Assert ASTSliceExtractor isolates mutated function declarations with control-flow deltas;
 *   2. Assert SparseMoEGateRouter keeps doc-only activation `<= 25%` with `>= 15` bypassed experts;
 *   3. Assert combined literal-only slice routing activates constants/secrets and skips data-arch;
 *   4. Assert `dist/index.js self-gate slice --smoke --severity warning` exits 0 with PASS summary.
 * Exit Semantics & Design Rationale: Spawns the compiled CLI read-only in `--smoke` mode against
 *   the package root without mutating workspace artifacts.
 */

import { spawnSync } from 'node:child_process';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ASTSliceExtractor } from '../../../src/core/router/slice-extractor';
import { SparseMoEGateRouter } from '../../../src/core/router/sparseMoEGate';
import type { ASTSliceNode } from '../../../src/core/router/sliceTypes';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = path.resolve(TEST_DIR, '../../..');
const CLI_RUNNER = path.join(AUTO_ROOT, 'dist', 'index.js');
const DEMO_FILE = 'src/demo.ts';

describe('Incremental MoE AST Slice Self-Audit Validation', () => {
    it('extracts declaration AST slices on control-flow line deltas', () => {
        const extractor = new ASTSliceExtractor();
        const oldCode = [
            'export function computeTotal(values: number[]): number {',
            '    let total = 0;',
            '    for (const entry of values) {',
            '        total += entry;',
            '    }',
            '    return total;',
            '}',
        ].join('\n');

        const newCode = [
            'export function computeTotal(values: number[]): number {',
            '    let total = 0;',
            '    for (const entry of values) {',
            '        if (entry > 0) total += entry;',
            '    }',
            '    return total;',
            '}',
        ].join('\n');

        const slices = extractor.extractSlices(DEMO_FILE, oldCode, newCode, [4]);
        expect(slices.length).toBeGreaterThanOrEqual(1);
        const targetSlice = slices[0];
        expect(targetSlice.symbolName).toBe('computeTotal');
        expect(targetSlice.isExported).toBe(true);
        expect(targetSlice.featureVector.hasControlFlowMutation).toBe(true);
        expect(targetSlice.featureVector.isDocOnly).toBe(false);
    });

    it('enforces Sparse MoE cold bypass ratio bounds for doc-only slices', () => {
        const router = new SparseMoEGateRouter();
        const docSlice: ASTSliceNode = {
            sliceId: 'slice:test:docOnly:1',
            filePath: DEMO_FILE,
            startLine: 1,
            endLine: 10,
            nodeKind: 'FunctionDeclaration',
            symbolName: 'docFn',
            isExported: false,
            featureVector: {
                hasControlFlowMutation: false,
                hasAsyncMutation: false,
                hasIoMutation: false,
                hasTypeMutation: false,
                hasLiteralMutation: false,
                isDocOnly: true,
                hasSignatureMutation: false,
            },
            primaryKind: 'doc-comment',
        };

        const plan = router.routeSlice(docSlice);
        expect(plan.activeAnalyzers).toContain('comments');
        expect(plan.activeAnalyzers).toContain('docs');
        expect(plan.activeAnalyzers).not.toContain('complexity');
        expect(plan.activeAnalyzers).not.toContain('performance');
        expect(plan.activationRatio).toBeLessThanOrEqual(0.25);
        expect(plan.skippedAnalyzers.length).toBeGreaterThanOrEqual(15);
    });

    it('unions combined slice routing subsets for literal-only mutations', () => {
        const router = new SparseMoEGateRouter();
        const literalSlice: ASTSliceNode = {
            sliceId: 'slice:test:literalOnly:1',
            filePath: DEMO_FILE,
            startLine: 1,
            endLine: 5,
            nodeKind: 'FunctionDeclaration',
            symbolName: 'litFn',
            isExported: false,
            featureVector: {
                hasControlFlowMutation: false,
                hasAsyncMutation: false,
                hasIoMutation: false,
                hasTypeMutation: false,
                hasLiteralMutation: true,
                isDocOnly: false,
                hasSignatureMutation: false,
            },
            primaryKind: 'literal',
        };

        const combinedPlan = router.routeCombinedSlices([literalSlice]);
        expect(combinedPlan.activeAnalyzers).toContain('constants');
        expect(combinedPlan.activeAnalyzers).toContain('secrets');
        expect(combinedPlan.activeAnalyzers).not.toContain('data-architecture');
    });

    it('runs dist/index.js self-gate slice in smoke mode and exits 0 with PASS summary', () => {
        const proc = spawnSync(
            process.execPath,
            [CLI_RUNNER, 'self-gate', 'slice', '--smoke', '--severity', 'warning'],
            {
                cwd: AUTO_ROOT,
                encoding: 'utf8',
            },
        );
        expect(proc.status, proc.stderr || proc.stdout).toBe(0);
        expect(proc.stdout).toContain('targeted-scan');
        expect(proc.stdout).toContain('PASS');
    });
});
