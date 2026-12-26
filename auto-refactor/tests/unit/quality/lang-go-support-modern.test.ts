/**
 * Module: Unit Tests — Go Modernization Analyzer & Scan Pipeline Integration
 * File Path: tests/unit/quality/lang-go-support-modern.test.ts
 * Architecture Role: Locks `go-modern` analyzer rules (`GOM-ERR-001`, `GOM-CTX-001`,
 *   `GOM-STYLE-001/002/003`), opt-in scoping, and end-to-end Go file scanning split from
 *   `validate-go-support.js` to stay within ELOC budgets.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` (`scan`).
 * Responsibilities:
 *   1. Assert all five `GOM-*` rules fire on legacy Go code and stay silent on compliant Go;
 *   2. Assert non-Go files are ignored and `go-modern` stays off until declared;
 *   3. Assert `.go` files scan end-to-end through `complexity` without `LANG-UNSUPPORTED`.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` workspaces cleaned in `finally`.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());

const GO_LEGACY_FIXTURE = [
    'package badcode',
    '',
    'import (',
    '\t"context"',
    '\t"errors"',
    '\t"os"',
    ')',
    '',
    '// self is a bad receiver name.',
    'type BadReceiver struct{}',
    '',
    'func (self *BadReceiver) DoSomething() error {',
    '\treturn nil',
    '}',
    '',
    'func openFile(name string, ctx context.Context) (*os.File, error) {',
    '\tvar openErr error',
    '\tf, _ := os.Open(name) // unchecked error',
    '\treturn f, openErr',
    '}',
    '',
    'func main() {',
    '\tresult, _ := openFile("test.txt", context.Background())',
    '\t_ = result',
    '}',
    '',
].join('\n');

const GO_GOOD_FIXTURE = [
    '// Package goodcode demonstrates idiomatic Go patterns.',
    'package goodcode',
    '',
    'import (',
    '\t"context"',
    '\t"os"',
    ')',
    '',
    '// GoodService provides services.',
    'type GoodService struct{}',
    '',
    'func (s *GoodService) DoWork(ctx context.Context) error {',
    '\treturn nil',
    '}',
    '',
    'func openFile(ctx context.Context, name string) (*os.File, error) {',
    '\tf, err := os.Open(name)',
    '\tif err != nil {',
    '\t\treturn nil, err',
    '\t}',
    '\treturn f, nil',
    '}',
    '',
    'func main() {',
    '\tctx := context.Background()',
    '\tf, err := openFile(ctx, "test.txt")',
    '\tif err != nil {',
    '\t\tpanic(err)',
    '\t}',
    '\tdefer f.Close()',
    '}',
    '',
].join('\n');

const GO_PIPELINE_FIXTURE = [
    '// Package pipeline validates end-to-end Go complexity scanning.',
    'package pipeline',
    '',
    'func evaluateRoute(code int, retries int) int {',
    '\tfor attempt := 0; attempt < retries; attempt++ {',
    '\t\tswitch code {',
    '\t\tcase 200:',
    '\t\t\treturn attempt',
    '\t\tdefault:',
    '\t\t\tcontinue',
    '\t\t}',
    '\t}',
    '\treturn -1',
    '}',
    '',
].join('\n');

async function scanFixture(
    files: Record<string, string>,
    analyzers: Record<string, unknown>,
): Promise<Issue[]> {
    const root = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-go-'));
    try {
        for (const [rel, content] of Object.entries(files)) {
            const abs = path.join(root, rel);
            fs.mkdirSync(path.dirname(abs), { recursive: true });
            fs.writeFileSync(abs, content, 'utf8');
        }
        const configFile = path.join(root, 'auto-refactor.config.json');
        fs.writeFileSync(
            configFile,
            JSON.stringify({ include: ['**/*'], analyzers }, null, 2),
            'utf8',
        );
        const report = await scan({
            root,
            configFile,
            logLevel: 'silent',
            cache: false,
            daemon: 'off',
            respectGitignore: false,
            workers: 1,
        });
        return report.issues;
    } finally {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
}

describe('Go Modernization Analyzer & Pipeline Integration', () => {
    it('flags all five GOM rules on legacy Go and keeps compliant, decoy, and opt-out runs clean', async () => {
        const legacyIssues = await scanFixture(
            { 'src/badcode.go': GO_LEGACY_FIXTURE },
            { 'go-modern': { enabled: true } },
        );
        const byRule = (rule: string): number[] =>
            legacyIssues
                .filter((i) => i.rule === rule)
                .map((i) => i.location.start.line)
                .sort((a, b) => a - b);

        expect(byRule('GOM-ERR-001').length).toBeGreaterThanOrEqual(2);
        expect(byRule('GOM-CTX-001').length).toBeGreaterThanOrEqual(1);
        expect(byRule('GOM-STYLE-001').length).toBeGreaterThanOrEqual(1);
        expect(byRule('GOM-STYLE-002').length).toBeGreaterThanOrEqual(1);
        expect(byRule('GOM-STYLE-003').length).toBeGreaterThanOrEqual(1);

        const goodIssues = await scanFixture(
            { 'src/goodcode.go': GO_GOOD_FIXTURE },
            { 'go-modern': { enabled: true } },
        );
        expect(
            goodIssues
                .filter((i) => i.rule.startsWith('GOM-'))
                .map((i) => `${i.rule}:${i.location.start.line}`),
        ).toEqual([]);

        const decoyIssues = await scanFixture(
            { 'src/decoy.ts': 'const x = "_, err := f()"; // not Go' },
            { 'go-modern': { enabled: true } },
        );
        expect(decoyIssues.filter((i) => i.rule.startsWith('GOM-'))).toEqual([]);

        const offIssues = await scanFixture({ 'src/badcode.go': GO_LEGACY_FIXTURE }, {});
        expect(offIssues.filter((i) => i.rule.startsWith('GOM-'))).toEqual([]);
    });

    it('processes Go files end-to-end without LANG-UNSUPPORTED under complexity analysis', async () => {
        const issues = await scanFixture(
            { 'src/main.go': GO_PIPELINE_FIXTURE },
            { complexity: { enabled: true } },
        );
        expect(issues.filter((i) => i.rule === 'LANG-UNSUPPORTED')).toEqual([]);
        expect(issues.every((i) => typeof i.rule === 'string' && i.rule.length > 0)).toBe(true);
    });
});
