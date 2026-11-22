/**
 * Module: Unit Tests — Elastic Staged Slice Complexity Budget Suite
 * File Path: tests/unit/diff/validate-elastic-staged-slice.test.ts
 * Architecture Role: Preserves all 9 elastic AST slice complexity & nesting assertions covering
 *     standard functions, flat dispatcher bonuses (CC <= 25), loop budget enforcement (CC <= 15),
 *     control-flow nesting boundaries (Depth <= 4), probe/parser archetypes, closure isolation,
 *     and low-blast-radius unexported vs exported elasticity.
 * Dependencies & Triggers: Vitest unit suite; consumes workspace root
 *     `scripts/common/validate-staged-slice.js`.
 * Responsibilities:
 *     1. Assert standard functions (CC=5, Depth=3) pass cleanly;
 *     2. Assert flat dispatchers (CC=18, Depth=2) pass by default and trigger `CPX-BUD-001` when
 *        `flatDispatcherBonus: false`;
 *     3. Assert loop functions (CC=16) trigger `CPX-BUD-001` and depth-5 nesting triggers
 *        `CPX-NEST-001`;
 *     4. Assert probe/archetype path heuristics, nested closure CC isolation, and unexported
 *        low-blast-radius vs exported complexity enforcement.
 * Exit Semantics & Design Rationale: Pure in-memory AST evaluation against the workspace SSOT
 *     module without mutating filesystem or git state.
 */

import { createRequire } from 'node:module';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

interface SliceFinding {
    rule: string;
    severity: string;
    message: string;
    line: number;
}

interface StagedSliceAnalyzer {
    analyzeSourceText: (
        content: string,
        filePath?: string,
        overrides?: Record<string, unknown>,
    ) => SliceFinding[];
}

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const WORKSPACE_ROOT = path.resolve(HERE_DIR, '../../../..');
const COMMON_SLICE_PATH = path.join(
    WORKSPACE_ROOT,
    'scripts',
    'common',
    'validate-staged-slice.js',
);
const loadCommonJs = createRequire(import.meta.url);
const { analyzeSourceText } = loadCommonJs(COMMON_SLICE_PATH) as StagedSliceAnalyzer;

const FLAT_DISPATCHER_CODE = [
    'function detectExtensionKind(ext: string): string {',
    "    if (ext === '.ts') return 'typescript';",
    "    if (ext === '.js') return 'javascript';",
    "    if (ext === '.json') return 'json';",
    "    if (ext === '.md') return 'markdown';",
    "    if (ext === '.rs') return 'rust';",
    "    if (ext === '.gd') return 'gdscript';",
    "    if (ext === '.py') return 'python';",
    "    if (ext === '.go') return 'go';",
    "    if (ext === '.html') return 'html';",
    "    if (ext === '.css') return 'css';",
    "    if (ext === '.yaml') return 'yaml';",
    "    if (ext === '.yml') return 'yaml';",
    "    if (ext === '.toml') return 'toml';",
    "    if (ext === '.sh') return 'shell';",
    "    if (ext === '.ps1') return 'powershell';",
    "    if (ext === '.c') return 'c';",
    "    if (ext === '.cpp') return 'cpp';",
    "    return 'unknown';",
    '}',
].join('\n');

const LOOP_COMPLEX_CODE = [
    'function complexLoopScanner(items: number[]): number {',
    '    let total = 0;',
    '    for (let idx = 0; idx < items.length; idx++) {',
    ...Array.from({ length: 14 }, (_, offset) => {
        const threshold = offset + 1;
        return `        if (items[idx] > ${threshold}) total += ${threshold};`;
    }),
    '    }',
    '    return total;',
    '}',
].join('\n');

const PROBE_ARCHETYPE_CODE = [
    'function sniffArchetypeFeature(content: string): string | null {',
    ...Array.from({ length: 17 }, (_, offset) => {
        const index = offset + 1;
        return `    if (content.includes('feat${index}')) return 'f${index}';`;
    }),
    '    return null;',
    '}',
].join('\n');

const PRIVATE_HELPER_CODE = [
    'function resolveInternalMapping(alpha: number, beta: number, gamma: number): number {',
    '    if (alpha > 0) {',
    '        if (beta > 0) {',
    ...Array.from({ length: 14 }, (_, offset) => {
        const value = offset + 1;
        return `            if (gamma === ${value}) return ${value};`;
    }),
    '        }',
    '    }',
    '    return 0;',
    '}',
].join('\n');

describe('Elastic staged slice validator complexity & nesting suite', () => {
    it('passes a standard function within base CC <= 15 and Depth <= 4 budgets', () => {
        const standardCode = [
            'function processItems(items: string[]): number {',
            '    let count = 0;',
            '    for (const item of items) {',
            '        if (item.length > 5) {',
            "            count += item.startsWith('A') ? 2 : 1;",
            '        }',
            '    }',
            '    return count;',
            '}',
        ].join('\n');

        const findings = analyzeSourceText(standardCode, 'src/service/worker.ts');
        expect(findings).toHaveLength(0);
    });

    it('grants flat dispatcher elastic complexity bonus up to 25 and blocks when disabled', () => {
        const elasticFindings = analyzeSourceText(FLAT_DISPATCHER_CODE, 'src/core/detect.ts');
        expect(elasticFindings).toHaveLength(0);

        const strictFindings = analyzeSourceText(FLAT_DISPATCHER_CODE, 'src/core/detect.ts', {
            flatDispatcherBonus: false,
        });
        expect(strictFindings).toHaveLength(1);
        expect(strictFindings[0].rule).toBe('CPX-BUD-001');
    });

    it('blocks functions with loops exceeding base complexity limit (CC = 16 > 15)', () => {
        const findings = analyzeSourceText(LOOP_COMPLEX_CODE, 'src/calc/loop.ts');
        expect(findings).toHaveLength(1);
        expect(findings[0].rule).toBe('CPX-BUD-001');
    });

    it('flags 5 levels of nested if statements with CPX-NEST-001 (Depth 5 > 4)', () => {
        const deepNestingCode = [
            'function deepNestingFunction(a: boolean, b: boolean, c: boolean, d: boolean, e: boolean): void {',
            '    if (a) {',
            '        if (b) {',
            '            if (c) {',
            '                if (d) {',
            '                    if (e) {',
            "                        console.log('Depth 5 violation');",
            '                    }',
            '                }',
            '            }',
            '        }',
            '    }',
            '}',
        ].join('\n');

        const findings = analyzeSourceText(deepNestingCode, 'src/deep/nest.ts');
        expect(findings.some((finding) => finding.rule === 'CPX-NEST-001')).toBe(true);
    });

    it('applies elastic probe/parser archetype budget automatically from file path', () => {
        const probeFindings = analyzeSourceText(
            PROBE_ARCHETYPE_CODE,
            'src/core/governance/repo-archetype.ts',
        );
        expect(probeFindings).toHaveLength(0);
    });

    it('isolates nested closure branching so inner closures do not inflate outer function CC', () => {
        const outerWithInner = [
            'function outerHandler(list: number[]): number[] {',
            '    if (list.length === 0) return [];',
            '    return list.map((item) => {',
            '        if (item > 10) return item * 2;',
            '        if (item > 5) return item + 1;',
            '        return item;',
            '    });',
            '}',
        ].join('\n');

        const findings = analyzeSourceText(outerWithInner, 'src/mapping/list.ts');
        expect(findings).toHaveLength(0);
    });

    it('grants low-blast-radius elastic bonus to unexported helpers while blocking exported counterparts', () => {
        const privateFindings = analyzeSourceText(PRIVATE_HELPER_CODE, 'src/internal/mapping.ts');
        expect(privateFindings).toHaveLength(0);

        const exportedFindings = analyzeSourceText(
            `export ${PRIVATE_HELPER_CODE}`,
            'src/internal/mapping.ts',
        );
        expect(exportedFindings).toHaveLength(1);
        expect(exportedFindings[0].rule).toBe('CPX-BUD-001');
    });
});
