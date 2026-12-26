/**
 * Module: Unit Test — Oxc Fast-Path & T04 Keypoints Parity Suite
 * File Path: tests/unit/scanner/oxc-keypoints-parity.test.ts
 * Architecture Role: Verifies Oxc parser fast-path determinism (AR_FASTPATH=0 vs 1) and
 *   all 5 T04 AST key point behaviors (type aliases, decorators, `as const`, re-exports,
 *   and static blocks).
 * Dependencies & Triggers: Consumes vitest and dist/api; triggered by `npm run test:unit`
 *   and `npm test`.
 * Responsibilities:
 *   1. Assert AR_FASTPATH=0 and AR_FASTPATH=1 produce byte-identical normalized reports;
 *   2. Assert all 5 T04 keypoint rules on Widget/dep/other fixtures.
 * Exit Semantics & Design Rationale: Uses an isolated os.tmpdir() directory cleaned up in
 *   finally and restores AR_FASTPATH env var after execution.
 */

import { describe, it, expect } from 'vitest';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import type { ScanReport } from '../../../src/core/types';

const require = createRequire(import.meta.url);
const { scan } = require('../../../dist/api') as typeof import('../../../src/api');

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [relPath, content] of Object.entries(files)) {
        const abs = path.join(root, relPath);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, content);
    }
}

function normalizeEquivalenceReport(report: ScanReport): string {
    const issues = report.issues
        .map(({ id, analyzer, rule, severity, message, location, detail }) => ({
            id,
            analyzer,
            rule,
            severity,
            message,
            location,
            detail,
        }))
        .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
    const fileMetrics = report.fileMetrics
        .map((m) => ({ ...m }))
        .sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : 0));
    const { filesScanned, issuesTotal, byAnalyzer, bySeverity } = report.summary;
    return `${JSON.stringify({ filesScanned, issuesTotal, byAnalyzer, bySeverity, issues, fileMetrics }, null, 2)}\n`;
}

describe('Oxc Fast-Path Parity & T04 Key Points', () => {
    it('produces byte-identical reports for AR_FASTPATH=0 vs AR_FASTPATH=1 and enforces all 5 T04 key points', async () => {
        const oxcRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-oxc-keypoints-'));
        const prevFastpath = process.env.AR_FASTPATH;
        const widgetSource = `
export type Role = 'admin' | 'user' | 'guest';

function deco(target: any, key?: string): any { return target; }

export class Widget {
  @deco('meta')
  @deco({ length: 100 })
  label: string = 'widget label';

  static {
    const helper = () => 42;
    const run = function (x: number): number {
      if (x > 100) return x - 100;
      return x + 100;
    };
    console.log(helper, run);
  }

  get copy(): Role {
    const cfg = { mode: 'strict', retries: 3 } as const;
    return cfg.mode as Role;
  }
}

export * from './dep';
export { extra } from './other';
const PLAIN_CFG = { mode: 'plain-mode-value', retries: 7 };
`;
        const oxcConfig = {
            format: 'json',
            failOnIssue: false,
            include: ['**/*.ts'],
            exclude: ['node_modules', '.git', 'dist'],
            thresholds: {
                magicNumberMin: 2,
                duplicateLiteralThreshold: 3,
                hardcodedStringMinLength: 3,
                fileLinesWarn: 400,
                fileLinesFail: 800,
                fileFunctionsWarn: 15,
                complexityWarn: 8,
                complexityFail: 12,
            },
            analyzers: {
                constants: {
                    enabled: true,
                    options: {
                        magicNumberMin: 2,
                        duplicateLiteralThreshold: 3,
                        hardcodedStringMinLength: 3,
                    },
                },
                'large-file': {
                    enabled: true,
                    options: { fileLinesWarn: 50, fileLinesFail: 100, fileFunctionsWarn: 5 },
                },
                complexity: {
                    enabled: true,
                    options: { complexityWarn: 5, complexityFail: 10 },
                },
            },
            customAnalyzers: [],
            logLevel: 'silent',
            workers: 1,
            respectGitignore: false,
            failOnAnalyzerError: false,
        };

        try {
            writeFiles(oxcRoot, {
                'src/widget.ts': widgetSource,
                'src/dep.ts': "export const DEP = 'dep token';\n",
                'src/other.ts': "export const extra = 'other token';\n",
                'auto-refactor.config.json': JSON.stringify(oxcConfig, null, 2) + '\n',
            });

            const configPath = path.join(oxcRoot, 'auto-refactor.config.json');
            process.env.AR_FASTPATH = '0';
            const withoutFastpath = await scan({
                root: oxcRoot,
                configFile: configPath,
                workers: 1,
                format: 'json',
                logLevel: 'silent',
                parser: 'oxc',
            });

            process.env.AR_FASTPATH = '1';
            const withFastpath = await scan({
                root: oxcRoot,
                configFile: configPath,
                workers: 1,
                format: 'json',
                logLevel: 'silent',
                parser: 'oxc',
            });

            expect(normalizeEquivalenceReport(withFastpath)).toBe(
                normalizeEquivalenceReport(withoutFastpath),
            );

            const countByRuleLineVal = new Map<string, number>();
            const countByRuleVal = new Map<string, number>();
            for (const issue of withFastpath.issues) {
                const line = issue.location.start.line;
                const val =
                    issue.detail?.value !== undefined ? String(issue.detail.value) : undefined;
                if (val !== undefined) {
                    const rvKey = `${issue.rule}|${val}`;
                    countByRuleVal.set(rvKey, (countByRuleVal.get(rvKey) ?? 0) + 1);
                    const rlvKey = `${issue.rule}|${line}|${val}`;
                    countByRuleLineVal.set(rlvKey, (countByRuleLineVal.get(rlvKey) ?? 0) + 1);
                }
            }
            const hsAt = (line: number, val: string) =>
                countByRuleLineVal.get(`hardcoded-string|${line}|${val}`) ?? 0;
            const mnAt = (line: number, val: number) =>
                countByRuleLineVal.get(`magic-number|${line}|${val}`) ?? 0;

            // 1. String-literal type alias tolerated
            expect(hsAt(2, "'admin'")).toBe(0);
            expect(hsAt(2, "'user'")).toBe(0);
            expect(hsAt(2, "'guest'")).toBe(0);
            // 2. Decorator numeric argument joins duplicate-literal group
            expect(countByRuleVal.get('duplicate-literal|100')).toBe(1);
            // 3. `as const` suppresses while plain object literal still reports
            expect(hsAt(21, "'strict'")).toBe(0);
            expect(mnAt(21, 3)).toBe(0);
            expect(hsAt(28, "'plain-mode-value'")).toBe(1);
            expect(mnAt(28, 7)).toBe(1);
            // 4. Re-export sources tolerated
            expect(hsAt(26, "'./dep'")).toBe(0);
            expect(hsAt(27, "'./other'")).toBe(0);
            // 5. StaticBlock function count and maxNestingDepth
            const widgetMetric = withFastpath.fileMetrics.find((m) => m.file.endsWith('widget.ts'));
            expect(widgetMetric).toBeDefined();
            expect(widgetMetric?.functions).toBe(4);
            expect(widgetMetric?.maxNestingDepth).toBe(3);
        } finally {
            if (prevFastpath === undefined) delete process.env.AR_FASTPATH;
            else process.env.AR_FASTPATH = prevFastpath;
            fs.rmSync(oxcRoot, { recursive: true, force: true });
        }
    });
});
