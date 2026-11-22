/**
 * Module: Unit Tests — Secrets Analyzer & Security Subprocess Integration
 * File Path: tests/unit/security/validate-security.test.ts
 * Architecture Role: Verifies SecretsAnalyzer default signatures, preflight benign/lookalike
 *   immunity, custom/extra pattern extensions, high-throughput latency, and CLI security-level
 *   subprocess propagation.
 * Dependencies & Triggers: Vitest suite; imports `SecretsAnalyzer`, `adapterFor`,
 *   `resolveConfig` from `src/` and spawns built `dist/index.js` in isolated `os.tmpdir()`.
 * Responsibilities:
 *   1. Assert 100% precision on RSA key, GitHub tokens, OpenAI key, and AWS key patterns.
 *   2. Assert zero false positives on benign code and short prefix lookalikes.
 *   3. Assert `extraPatterns` (prefixed & unprefixed) and `patterns` replacement semantics.
 *   4. Verify 5,000-line benign throughput and CLI `--security-level` subprocess behavior.
 * Exit Semantics & Design Rationale: Uses temporary `os.tmpdir()` sandboxes cleaned via
 *   `afterAll` path-jailed removal so workspace files stay untouched.
 */

import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import type { AnalyzerContext, SecurityLevel } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { SecretsAnalyzer } = requireFromHere(
    '../../../dist/analyzers/secrets',
) as typeof import('../../../src/analyzers/secrets');
const { adapterFor } = requireFromHere(
    '../../../dist/core/ast/adapters',
) as typeof import('../../../src/core/ast/adapters');
const { resolveConfig } = requireFromHere(
    '../../../dist/core/config/config',
) as typeof import('../../../src/core/config/config');

interface CliReportSummary {
    readonly issues?: ReadonlyArray<{
        readonly rule: string;
        readonly location: { readonly file: string };
    }>;
}

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = path.resolve(HERE_DIR, '../../..');
const CLI_ENTRYPOINT = path.join(AUTO_ROOT, 'dist', 'index.js');
const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());
const CREATED_DIRS: string[] = [];
const TS_ADAPTER = adapterFor('src/services/payment.ts');
const DUMMY_AST = TS_ADAPTER.parse('src/services/payment.ts', '');
const PERF_BUDGET_MS = 250;
const THROUGHPUT_LINE_COUNT = 5000;

function createSecurityContext(
    content: string,
    options: Record<string, unknown> = {},
    level: SecurityLevel = 'basic',
): AnalyzerContext {
    return {
        filePath: 'src/services/payment.ts',
        content,
        root: DUMMY_AST.root,
        adapter: TS_ADAPTER,
        options,
        config: resolveConfig({ securityLevel: level }),
    };
}

function createTempWorkspace(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(SANDBOX_ROOT, prefix));
    CREATED_DIRS.push(dir);
    return dir;
}

afterAll(() => {
    for (const dir of CREATED_DIRS) {
        const resolved = path.resolve(dir);
        if (resolved.startsWith(SANDBOX_ROOT) && fs.existsSync(resolved)) {
            fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    }
});

describe('SecretsAnalyzer & Security CLI Integration', () => {
    const analyzer = new SecretsAnalyzer();

    it('detects all default secret signatures with exact rule and detail kinds', () => {
        const sampleCases = [
            {
                name: 'RSA Private Key',
                line: '-----' + 'BEGIN RSA ' + 'PRIVATE KEY-----\nMIIEowIBAAKCAQEA0',
                expectedKind: 'private-key',
            },
            {
                name: 'GitHub Personal Token',
                line:
                    'const token = "' +
                    ['ghp', '123456789012345678901234567890123456'].join('_') +
                    '";',
                expectedKind: 'github-token',
            },
            {
                name: 'GitHub PAT Token',
                line:
                    'const pat = "' +
                    ['github', 'pat', '123456789012345678901234567890_12345678901234567890'].join(
                        '_',
                    ) +
                    '";',
                expectedKind: 'github-pat',
            },
            {
                name: 'OpenAI Style Key',
                line:
                    'const apiKey = "' + ['sk', '123456789012345678901234567890'].join('-') + '";',
                expectedKind: 'openai-style-key',
            },
            {
                name: 'AWS Access Key',
                line: 'const awsKey = "' + ['AKIA', 'IOSFODNN7EXAMPLE'].join('') + '";',
                expectedKind: 'aws-access-key',
            },
        ];

        for (const tc of sampleCases) {
            const issues = analyzer.analyze(undefined, createSecurityContext(tc.line));
            expect(issues, tc.name).toHaveLength(1);
            expect(issues[0].rule).toBe('secret-detected');
            expect(issues[0].detail.kind).toBe(tc.expectedKind);
        }
    });

    it('ignores benign source code and short lookalike prefix fragments', () => {
        const benignCode = [
            "import * as path from 'path';",
            'export class TaskProcessor {',
            '  processDeskTask() {',
            '    const desktopTask = "desktop-task-run";',
            '    const skiSlope = "ski-mountain-pass";',
            '    return desktopTask.length + skiSlope.length + 42;',
            '  }',
            '}',
        ].join('\n');
        expect(analyzer.analyze(undefined, createSecurityContext(benignCode))).toHaveLength(0);

        const lookalikeCode = [
            'const var1 = "sk-short";',
            'const var2 = "ghp_tooshort";',
            'const var3 = "AKIA123";',
            'const var4 = "BEGIN SOMETHING ELSE";',
        ].join('\n');
        expect(analyzer.analyze(undefined, createSecurityContext(lookalikeCode))).toHaveLength(0);
    });

    it('supports prefixed/unprefixed extraPatterns and full custom patterns override', () => {
        const prefixed =
            'const secret = "CORP_SECRET_ABC1234567890XYZ";\nconst normal = "let a = 1;";';
        const issuesPrefixed = analyzer.analyze(
            undefined,
            createSecurityContext(prefixed, { extraPatterns: ['CORP_SECRET_[A-Z0-9]{10,}'] }),
        );
        expect(issuesPrefixed).toHaveLength(1);
        expect(issuesPrefixed[0].detail.kind).toBe('custom-extra');

        const unprefixed = 'const hashToken = "abcdef0123456789abcdef0123456789abcdef01";';
        const issuesUnprefixed = analyzer.analyze(
            undefined,
            createSecurityContext(unprefixed, { extraPatterns: ['[0-9a-f]{40}'] }),
        );
        expect(issuesUnprefixed).toHaveLength(1);
        expect(issuesUnprefixed[0].detail.kind).toBe('custom-extra');

        const customOnly = [
            'const myAuth = "CUSTOM_AUTH_KEY_99999999";',
            'const ignoredGhp = "' +
                ['ghp', '123456789012345678901234567890123456'].join('_') +
                '";',
        ].join('\n');
        const issuesCustomOnly = analyzer.analyze(
            undefined,
            createSecurityContext(customOnly, { patterns: ['CUSTOM_AUTH_KEY_[0-9]{8}'] }),
        );
        expect(issuesCustomOnly).toHaveLength(1);
        expect(issuesCustomOnly[0].detail.kind).toBe('custom-1');
    });

    it('scans 5,000 benign lines with high preflight throughput and zero false positives', () => {
        const lines: string[] = [];
        for (let idx = 0; idx < THROUGHPUT_LINE_COUNT; idx += 1) {
            lines.push(`const variable_${idx} = computeHashValue(${idx}) + "normal_string_value";`);
        }
        const ctx = createSecurityContext(lines.join('\n'));
        const start = Date.now();
        const issues = analyzer.analyze(undefined, ctx);
        const elapsedMs = Date.now() - start;

        expect(issues).toHaveLength(0);
        expect(elapsedMs).toBeLessThan(PERF_BUDGET_MS);
    });

    it('propagates --security-level basic vs full through the CLI subprocess when built', () => {
        if (!fs.existsSync(CLI_ENTRYPOINT)) {
            return;
        }
        const workspace = createTempWorkspace('ar-sec-cli-');
        const cryptoCall = "crypto.createHash('md5').update(input).digest('hex')";
        const token = ['ghp', '123456789012345678901234567890123456'].join('_');
        fs.writeFileSync(
            path.join(workspace, 'service.ts'),
            [
                "import * as crypto from 'node:crypto';",
                '/** Processes an incoming payload and returns its digest and token. */',
                'export function handleRequest(input: string) {',
                `  const digest = ${cryptoCall};`,
                `  const apiKey = "${token}";`,
                '  return { digest, apiKey };',
                '}',
            ].join('\n'),
            'utf8',
        );

        const runCli = (level: SecurityLevel): Set<string> => {
            const run = spawnSync(
                process.execPath,
                [
                    CLI_ENTRYPOINT,
                    'scan',
                    '--root',
                    workspace,
                    '--include',
                    '**/*.ts',
                    '--security-level',
                    level,
                    '--format',
                    'json',
                    '--no-cache',
                    '--no-daemon',
                ],
                { cwd: AUTO_ROOT, encoding: 'utf8' },
            );
            expect(run.status).toBe(0);
            const parsed = JSON.parse(run.stdout) as CliReportSummary;
            return new Set((parsed.issues ?? []).map((issue) => issue.rule));
        };

        const basicRules = runCli('basic');
        expect(basicRules.has('secret-detected')).toBe(true);
        expect(basicRules.has('SEC-VUL-005')).toBe(false);

        const fullRules = runCli('full');
        expect(fullRules.has('secret-detected')).toBe(true);
        expect(fullRules.has('SEC-VUL-005')).toBe(true);
    });
});
