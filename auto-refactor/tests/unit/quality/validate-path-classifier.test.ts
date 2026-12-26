/**
 * Module: Unit Test — Polyglot Path Classifier Verification
 * File Path: tests/unit/quality/validate-path-classifier.test.ts
 * Architecture Role: Asserts correctness and polyglot parity of unified PathClassifier,
 *   verifying tests, fixtures, mocks, benchmarks, scripts, documentation, and generated code.
 * Dependencies & Triggers: Consumes vitest and src/api path classification exports;
 *   executed via `vitest run` or `test-parallel` filter `validate-path-classifier`.
 * Responsibilities: Assert polyglot test detection, fixture/mock, benchmark, script/gate,
 *   documentation, generated artifact classification, and architectural exemption predicates.
 * Exit Semantics & Design Rationale: Pure in-memory classification assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    PathClassifier,
    classifyFilePath,
    isBenchmarkPath,
    isDocumentationPath,
    isExemptFromArchitectureRules,
    isFixtureOrMockPath,
    isGeneratedOrDistPath,
    isScriptOrGatePath,
    isTestFilePath,
} from '../../../src/api';

describe('Polyglot PathClassifier Suite', () => {
    it('identifies polyglot test paths while rejecting production source paths', () => {
        const positiveTests = [
            'src/analyzers/security.test.ts',
            'src/core/ast/parser.spec.ts',
            'components/Button.test.tsx',
            'components/Modal.spec.jsx',
            'tests/unit/test-codec.js',
            'src/__tests__/scanner.ts',
            'tests/integration/audit.rs',
            'crates/fg-core/tests/quarantine.rs',
            'tests/test_engine.py',
            'engine/core_test.py',
            'game/character_test.gd',
            'tests/battle_system_test.gd',
            'server/router_test.go',
        ];

        for (const p of positiveTests) {
            expect(isTestFilePath(p)).toBe(true);
            expect(PathClassifier.isTest(p)).toBe(true);
        }

        const negativeTests = [
            'src/core/analyzer.ts',
            'src/analyzers/client-exposure.ts',
            'engine/combat_system.gd',
            'server/handler.go',
            'crates/fg-gate/src/lib.rs',
            'scripts/common/sync-doc-metrics.js',
        ];

        for (const p of negativeTests) {
            expect(isTestFilePath(p)).toBe(false);
        }
    });

    it('classifies fixture, benchmark, script, documentation, and generated paths', () => {
        const fixturePaths = [
            'tests/fixtures/sample-config.json',
            'auto-refactor/fixtures/corrupt-ast.ts',
            'src/__mocks__/fs-extra.ts',
            'testdata/input-corpus.txt',
            'tests/samples/legacy-module.js',
        ];
        for (const p of fixturePaths) {
            expect(isFixtureOrMockPath(p)).toBe(true);
            expect(classifyFilePath(p)).toBe('fixture');
        }

        const benchPaths = [
            'benches/hashing_benchmark.rs',
            'scripts/benchmark.js',
            'src/perf.bench.ts',
            'benchmarks/throughput.go',
            'tests/.bench/latency.ts',
        ];
        for (const p of benchPaths) {
            expect(isBenchmarkPath(p)).toBe(true);
            expect(classifyFilePath(p)).toBe('benchmark');
        }

        const scriptPaths = [
            'scripts/ps1/audit-all.ps1',
            'scripts/common/validate-code-density.js',
            'bin/auto-refactor.js',
            '.github/workflows/ci.yml',
            '.githooks/pre-commit',
            'tools/export-corpus.py',
        ];
        for (const p of scriptPaths) {
            expect(isScriptOrGatePath(p)).toBe(true);
            expect(classifyFilePath(p)).toBe('script');
        }

        const docPaths = [
            'docs/01-architecture.md',
            'README.md',
            'docs/system-spec/rule-catalog.md',
            'auto-refactor/DOCS.md',
            'notes/release-summary.txt',
        ];
        for (const p of docPaths) {
            expect(isDocumentationPath(p)).toBe(true);
            expect(classifyFilePath(p)).toBe('documentation');
        }

        const distPaths = [
            'dist/api.js',
            'node_modules/typescript/lib/typescript.js',
            'target/release/taxis.exe',
            'build/bundle.js',
            'src/constants/rule-catalog.generated.ts',
        ];
        for (const p of distPaths) {
            expect(isGeneratedOrDistPath(p)).toBe(true);
            expect(classifyFilePath(p)).toBe('generated');
        }
    });

    it('enforces architecture rule exemptions across source vs non-production categories', () => {
        expect(isExemptFromArchitectureRules('src/core/scanner.ts')).toBe(false);
        expect(isExemptFromArchitectureRules('tests/unit/scanner.test.ts')).toBe(true);
        expect(isExemptFromArchitectureRules('scripts/audit.ps1')).toBe(true);
        expect(isExemptFromArchitectureRules('fixtures/data.json')).toBe(true);
        expect(isExemptFromArchitectureRules('dist/api.js')).toBe(true);
    });
});
