/**
 * Module: Unit Test — Polyglot Parity Suite (Go, Python, Bash, Unknown Discovery)
 * File Path: tests/unit/analyzers/polyglot-parity.test.ts
 * Architecture Role: Verifies nested Go AST construction (`GoAdapter` -> `CPX-NEST-001`,
 *   `GOV-LOG-001`, `high-complexity`), `gofmt` tab exemption (`HYG-IND-001`), Go modernization
 *   false-positive guards (`GOM-CTX-001`, `GOM-ERR-001`), Python loop allocations (`PRF-MEM-001`),
 *   Bash dynamic eval (`SH-SEC-001`) and function naming (`HYG-NAM-001`), and fail-closed
 *   unsupported language contracts (`file-discovery` + `LANG-UNSUPPORTED`).
 * Dependencies & Triggers: vitest; imports GoAdapter, ComplexityAnalyzer, GovernanceAnalyzer,
 *   HygieneAnalyzer, PerformanceAnalyzer, ShellLintAnalyzer, GoModernAnalyzer, file-discovery.
 * Responsibilities: Lock polyglot detection parity with zero regressions across Wave 2 fixes.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests plus isolated temp directory test.
 */

import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { describe, it, expect } from 'vitest';
import { GoAdapter } from '../../../src/core/ast/go-adapter';
import { NodeKind, type NormalizedNode } from '../../../src/core/ast/multilang';
import { FileMetricCollector, runStreaming } from '../../../src/core/ast/traverse';
import { ComplexityAnalyzer } from '../../../src/analyzers/complexity';
import { GovernanceAnalyzer } from '../../../src/analyzers/governance';
import { HygieneAnalyzer } from '../../../src/analyzers/hygiene';
import { PerformanceAnalyzer } from '../../../src/analyzers/performance';
import { ShellLintAnalyzer } from '../../../src/analyzers/shell-lint';
import { GoModernAnalyzer } from '../../../src/analyzers/go-modern';
import { collectFiles, DEFAULT_EXT, globToRegExp } from '../../../src/core/file-discovery';
import { EXTENSION_ADAPTER_IDS } from '../../../src/core/ast/adapters';
import type { AnalyzerContext } from '../../../src/core/types';

function createContext(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
): AnalyzerContext {
    return {
        filePath,
        content,
        options,
        config: {},
    };
}

function measureControlFlowDepth(node: NormalizedNode, depth = 0): number {
    let maxDepth = depth;
    for (const child of node.children ?? []) {
        if (child.functionLike) continue;
        const nextDepth =
            child.kind === NodeKind.ControlFlow ||
            (Boolean(child.increasesNesting) && child.kind !== NodeKind.Block)
                ? depth + 1
                : depth;
        const childMax = measureControlFlowDepth(child, nextDepth);
        if (childMax > maxDepth) {
            maxDepth = childMax;
        }
    }
    return maxDepth;
}

describe('Polyglot Parity Suite', () => {
    describe('Go Nested AST, Complexity, Governance & gofmt Tabs', () => {
        const deepGoCode = [
            '// Package worker provides nested job execution.',
            'package worker',
            '',
            'func ProcessDeepBatch(items []int) int {',
            '\ttotal := 0',
            '\tfor _, item := range items {',
            '\t\tif item > 0 {',
            '\t\t\tif item%2 == 0 {',
            '\t\t\t\tif item < 100 {',
            '\t\t\t\t\tif item != 42 {',
            '\t\t\t\t\t\tif item > 10 {',
            '\t\t\t\t\t\t\ttotal += item',
            '\t\t\t\t\t\t}',
            '\t\t\t\t\t}',
            '\t\t\t\t}',
            '\t\t\t}',
            '\t\t}',
            '\t}',
            '\treturn total',
            '}',
            '',
        ].join('\n');

        it('builds nested Go AST (depth >= 5) and fires CPX-NEST-001 and GOV-LOG-001', () => {
            const adapter = new GoAdapter();
            const filePath = 'pkg/worker/nested.go';
            const ast = adapter.parse(deepGoCode, filePath);

            const fnNode = ast.root.children?.find(
                (n) => n.kind === NodeKind.Function && n.name === 'ProcessDeepBatch',
            );
            expect(fnNode).toBeDefined();
            expect(fnNode?.start?.line).toBe(4);
            expect(fnNode?.end?.line).toBe(20);

            const cfDepth = measureControlFlowDepth(fnNode!);
            expect(cfDepth).toBeGreaterThanOrEqual(6);

            const ctx: AnalyzerContext = {
                filePath,
                content: deepGoCode,
                options: { complexityWarn: 5, complexityFail: 10 },
                config: {},
                root: ast.root,
                adapter,
            };
            const collector = new FileMetricCollector();
            const complexity = new ComplexityAnalyzer();
            const governance = new GovernanceAnalyzer();
            const issues = runStreaming(adapter, ast.root, [
                { analyzer: collector, ctx },
                { analyzer: complexity, ctx },
                { analyzer: governance, ctx },
            ]);

            expect(collector.metric?.maxNestingDepth).toBeGreaterThanOrEqual(5);
            expect(issues.some((i) => i.rule === 'CPX-NEST-001')).toBe(true);
            expect(issues.some((i) => i.rule === 'GOV-LOG-001')).toBe(true);
            expect(issues.some((i) => i.rule === 'high-complexity')).toBe(true);
        });

        it('keeps else-if chains flat and handles interface{} params without brace drift', () => {
            const code = [
                'package router',
                '',
                'func Dispatch(kind int, payload interface{}) int {',
                '\tif kind == 1 {',
                '\t\treturn 10',
                '\t} else if kind == 2 {',
                '\t\treturn 20',
                '\t} else if kind == 3 {',
                '\t\treturn 30',
                '\t} else {',
                '\t\treturn 0',
                '\t}',
                '}',
                '',
            ].join('\n');
            const ast = new GoAdapter().parse(code, 'pkg/router/dispatch.go');
            const fnNode = ast.root.children?.find((n) => n.name === 'Dispatch');
            expect(fnNode).toBeDefined();
            expect(fnNode?.end?.line).toBe(13);
            expect(measureControlFlowDepth(fnNode!)).toBe(1);
        });

        it('exempts gofmt tab indentation in .go files from HYG-IND-001', () => {
            const hygiene = new HygieneAnalyzer();
            const issues = hygiene.analyze(
                undefined,
                createContext('pkg/worker/nested.go', deepGoCode),
            );
            expect(issues.some((i) => i.rule === 'HYG-IND-001')).toBe(false);
        });

        it('avoids false positives on return-type context.Context and for-range blank index in go-modern', () => {
            const goModern = new GoModernAnalyzer();
            const cleanGo = [
                '// Package ctxutil provides context helpers.',
                'package ctxutil',
                '',
                'import "context"',
                '',
                'type Provider struct{}',
                '',
                'func (p *Provider) NewContext(id int) (context.Context, error) {',
                '\titems := []string{"alpha", "beta"}',
                '\tfor i, _ := range items {',
                '\t\t_ = i',
                '\t}',
                '\treturn context.Background(), nil',
                '}',
                '',
            ].join('\n');
            const issues = goModern.analyze(
                undefined,
                createContext('pkg/ctxutil/provider.go', cleanGo),
            );
            expect(issues).toHaveLength(0);
        });
    });

    describe('Python Loop Allocation Detection (PRF-MEM-001)', () => {
        const perf = new PerformanceAnalyzer();

        it('flags [0] * 100, list(), dict(), set(), and re.compile() inside Python loops', () => {
            const pyCode = [
                'import re',
                '',
                'def process_batches(items):',
                '    for i in range(42):',
                '        arr = [0] * 100',
                '        pat = re.compile(r"^\\d+")',
                '        seen = set(items)',
                '        cloned = list(items)',
                '        mapping = dict(a=1)',
                '    while items:',
                '        buf = [None] * 16',
                '        items.pop()',
                '',
            ].join('\n');

            const issues = perf.analyze(
                undefined,
                createContext('pkg/batch_runner.py', pyCode, { checkTransientAllocations: true }),
            );
            const memIssues = issues.filter((i) => i.rule === 'PRF-MEM-001');
            expect(memIssues.length).toBe(6);
        });

        it('produces zero PRF-MEM-001 false positives outside loops or on subscript multiplication', () => {
            const pyClean = [
                'import re',
                '',
                'PRECOMPILED = re.compile(r"^\\d+")',
                'TEMPLATE = [0] * 100',
                'ITEMS = list(range(10))',
                '',
                'def compute(matrix, pairs):',
                '    total = 0',
                '    vals = [x * 2 for x in pairs]',
                '    for row in matrix:',
                '        total += row[0] * 100',
                '        cache.set(row[0], total)',
                '    return total, vals',
                '',
            ].join('\n');

            const issues = perf.analyze(
                undefined,
                createContext('pkg/clean_math.py', pyClean, { checkTransientAllocations: true }),
            );
            const memIssues = issues.filter((i) => i.rule === 'PRF-MEM-001');
            expect(memIssues).toHaveLength(0);
        });
    });

    describe('Bash Shell Auditing (SH-SEC-001 & HYG-NAM-001)', () => {
        const shellLint = new ShellLintAnalyzer();
        const hygiene = new HygieneAnalyzer();

        it('flags dynamic eval "$1", eval "$var", and eval $var with SH-SEC-001 without false positives on strings', () => {
            const badBash = [
                '#!/usr/bin/env bash',
                'set -euo pipefail',
                'eval "$1"',
                'eval "$user_cmd"',
                'eval $raw_cmd',
                'printf "%s\\n" "avoid eval $var inside quoted message"',
                '',
            ].join('\n');

            const issues = shellLint.analyze(undefined, createContext('scripts/run.bash', badBash));
            const secIssues = issues.filter((i) => i.rule === 'SH-SEC-001');
            expect(secIssues).toHaveLength(3);
            expect(secIssues.map((i) => i.location.start.line)).toEqual([3, 4, 5]);
        });

        it('flags non-snake_case Bash functions with HYG-NAM-001 while permitting snake_case and _helper_fn', () => {
            const bashScript = [
                '#!/usr/bin/env bash',
                'set -euo pipefail',
                '',
                'badCamelFunc() {',
                '    printf "%s\\n" "bad"',
                '}',
                '',
                'function BadPascalFunc {',
                '    printf "%s\\n" "bad"',
                '}',
                '',
                '_helper_fn() {',
                '    printf "%s\\n" "ok"',
                '}',
                '',
                'snake_case_fn() {',
                '    _helper_fn',
                '}',
                '',
            ].join('\n');

            const issues = hygiene.analyze(undefined, createContext('scripts/deploy.sh', bashScript));
            const namIssues = issues.filter((i) => i.rule === 'HYG-NAM-001');
            expect(namIssues).toHaveLength(2);
            expect(namIssues.map((i) => i.detail.function)).toEqual([
                'badCamelFunc',
                'BadPascalFunc',
            ]);
        });
    });

    describe('Unsupported Language Discovery & Fail-Closed Contract', () => {
        it('skips unknown extensions like .cpp during allow-listed discovery while remaining fail-closed at the language guard', () => {
            const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-polyglot-disc-'));
            try {
                fs.writeFileSync(path.join(tmpRoot, 'sample.cpp'), 'int main() { return 0; }\n');
                fs.writeFileSync(path.join(tmpRoot, 'main.go'), 'package main\nfunc main() {}\n');

                const files = collectFiles(tmpRoot, [globToRegExp('**/*')], [], null);
                expect(files).toEqual(['main.go']);
                expect(DEFAULT_EXT.includes('.cpp')).toBe(false);
                expect(EXTENSION_ADAPTER_IDS['.cpp']).toBeUndefined();
                expect(EXTENSION_ADAPTER_IDS['.go']).toBe('go');
            } finally {
                fs.rmSync(tmpRoot, { recursive: true, force: true });
            }
        });
    });
});
