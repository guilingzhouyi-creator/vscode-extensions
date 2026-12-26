/**
 * Module: Unit Tests — Compression Bounds Real-Corpus Zero-FP Guard
 * File Path: tests/unit/governance/compression-bounds-corpus.test.ts
 * Architecture Role: Regression guard verifying zero CMP-* compression false positives across
 *     twelve production source modules inside auto-refactor/src/.
 * Dependencies & Triggers: Consumes vitest, node fs/path/url, OxcAdapter, resolveConfig,
 *     createSourceFile, and GovernanceAnalyzer; runs via Vitest unit runs.
 * Responsibilities: Fail immediately if any guarded corpus path disappears, parse each file via
 *     OxcAdapter, and assert zero CMP-* issues from GovernanceAnalyzer.
 * Exit Semantics & Design Rationale: Read-only AST evaluation across checked-in source files;
 *     keeps total execution fast without spawning temp sandboxes or workers.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { GovernanceAnalyzer } from '../../../src/analyzers/governance';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { resolveConfig } from '../../../src/core/config/config';
import { createSourceFile } from '../../../src/utils/ast';

const PROJECT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../');

const REAL_CORPUS_PATHS: readonly string[] = [
    'src/core/ast/multilang.ts',
    'src/core/router/diffClassifier.ts',
    'src/analyzers/simplify.ts',
    'src/core/dependency-graph.ts',
    'src/core/governance/rules/exception-safety.ts',
    'src/core/diff/incremental-state.ts',
    'src/core/reporters.ts',
    'src/core/ast/oxc-adapter.ts',
    'src/daemon/server.ts',
    'src/index.ts',
    'src/analyzers/security.ts',
    'src/analyzers/comments.ts',
];

describe('Compression Bounds — Real-Corpus Zero-FP Guard', () => {
    it('emits zero CMP-* compression warnings across twelve production source files', () => {
        const adapter = new OxcAdapter();
        const config = resolveConfig({ root: PROJECT_ROOT });
        const analyzer = new GovernanceAnalyzer();
        const falsePositives: string[] = [];

        for (const relPath of REAL_CORPUS_PATHS) {
            const fullPath = path.join(PROJECT_ROOT, relPath);
            expect(fs.existsSync(fullPath)).toBe(true);

            const content = fs.readFileSync(fullPath, 'utf8');
            const sourceFile = createSourceFile(relPath, content);
            const parsed = adapter.parse(content, relPath);
            const issues = analyzer.analyze(sourceFile, {
                filePath: relPath,
                content,
                sourceFile,
                root: parsed.root,
                adapter,
                options: {},
                config,
            });

            for (const issue of issues) {
                if (issue.rule.startsWith('CMP-')) {
                    falsePositives.push(`${relPath}:${issue.location.start.line}:${issue.rule}`);
                }
            }
        }

        expect(falsePositives).toEqual([]);
    });
});
