/**
 * Module: Unit Test — Backend-Agnostic Aggregator & Post-Scan Pipeline Parity Suite
 * File Path: tests/unit/scanner/postscan-aggregator-parity.test.ts
 * Architecture Role: Verifies backend-agnostic confidence adjudication across 4 backends
 *   (engine, eslint, clippy, semgrep) and scan() vs scanAndRender() post-scan parity.
 * Dependencies & Triggers: Consumes vitest, dist/api, FindingConfidenceArbiter, and
 *   review-queue modules; triggered by `npm run test:unit` and `npm test`.
 * Responsibilities:
 *   1. Assert identical tiers, confidence, calibration, and review queues across 4 backends;
 *   2. Assert scan() vs scanAndRender() parity across suppressions, cycles, baseline ratchets,
 *      and matchFile globs.
 * Exit Semantics & Design Rationale: Isolated temp directories in os.tmpdir() cleaned up in
 *   finally blocks so the repository worktree remains spotless.
 */

import { describe, it, expect } from 'vitest';
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import type { Issue, ScanReport } from '../../../src/core/types';
import { FindingConfidenceArbiter } from '../../../src/core/scoring/finding-confidence-arbiter';
import { buildReviewQueue, categorizeForReview } from '../../../src/core/reporting/review-queue';

const require = createRequire(import.meta.url);
const { scan, scanAndRender } = require('../../../dist/api') as typeof import('../../../src/api');

function writeFiles(root: string, files: Record<string, string>): void {
    for (const [relPath, content] of Object.entries(files)) {
        const abs = path.join(root, relPath);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, content);
    }
}

describe('Backend-Agnostic Aggregator & Post-Scan Pipeline Parity', () => {
    describe('Backend-Agnostic Aggregator Parity', () => {
        interface NormalizedInput {
            rule: string;
            severity: 'info' | 'warning' | 'error';
            message: string;
            patch?: string;
        }

        const makeIssue = (
            analyzer: string,
            normalized: NormalizedInput,
            code: string,
            detail: Record<string, unknown>,
            file = 'src/a.ts',
        ): Issue => ({
            id: `${analyzer}:${normalized.rule}:${file}:1`,
            analyzer,
            rule: normalized.rule,
            severity: normalized.severity,
            message: normalized.message,
            location: { file, start: { line: 1, column: 1 }, end: { line: 1, column: 9 } },
            detail,
            ...(normalized.patch && {
                actionable: {
                    action: 'replace_inline',
                    code,
                    safeToAutomate: true,
                    templateSnippet: normalized.patch,
                },
            }),
        });

        const BACKENDS: Array<{ name: string; toIssue: (n: NormalizedInput) => Issue }> = [
            { name: 'engine', toIssue: (n) => makeIssue('constants', n, 'AR:CONST:001', {}) },
            {
                name: 'eslint',
                toIssue: (n) =>
                    makeIssue('eslint', n, 'ESLINT:FIX', {
                        messageId: n.rule,
                        backendSeverity: n.severity === 'error' ? 2 : 1,
                    }),
            },
            {
                name: 'clippy',
                toIssue: (n) =>
                    makeIssue(
                        'clippy',
                        { ...n, severity: n.severity === 'error' ? 'error' : 'warning' },
                        'CLIPPY:SUGGESTION',
                        { code: { code: n.rule, explanation: null } },
                        'src/a.rs',
                    ),
            },
            {
                name: 'semgrep',
                toIssue: (n) =>
                    makeIssue('semgrep', n, 'SEMGREP:AUTOFIX', {
                        check_id: n.rule,
                        metadata: { confidence: 'MEDIUM' },
                    }),
            },
        ];

        const CASES: ReadonlyArray<
            readonly [string, string, 'info' | 'warning' | 'error', string?]
        > = [
            ['plain warning, no patch', 'AR-DEMO-001', 'warning'],
            ['plain warning, patch', 'AR-DEMO-002', 'warning', 'const V = 1;'],
            ['error, no patch', 'AR-DEMO-003', 'error'],
            ['error, patch', 'AR-DEMO-004', 'error', 'const V = 2;'],
            ['info, no patch', 'AR-DEMO-005', 'info'],
            ['complexity rule, no patch', 'high-complexity', 'warning'],
            ['syntax rule, no patch', 'SYN-UNEXPECTED-TOKEN', 'warning'],
        ];

        function adjudicateAll(options: Record<string, unknown>) {
            const results = new Map<
                string,
                Map<string, ReturnType<FindingConfidenceArbiter['arbitrateFinding']>>
            >();
            for (const backend of BACKENDS) {
                const arbiter = new FindingConfidenceArbiter(options);
                const perCase = new Map<
                    string,
                    ReturnType<FindingConfidenceArbiter['arbitrateFinding']>
                >();
                for (const [label, rule, severity, patch] of CASES) {
                    perCase.set(
                        label,
                        arbiter.arbitrateFinding(
                            backend.toIssue({ rule, severity, message: label, patch }),
                        ),
                    );
                }
                results.set(backend.name, perCase);
            }
            return results;
        }

        it('adjudicates identical evidence to identical tiers, confidence, calibration, and queues across backends', () => {
            const plain = adjudicateAll({});
            const baseline = plain.get('engine')!;

            for (const backend of BACKENDS) {
                const perCase = plain.get(backend.name)!;
                for (const [label] of CASES) {
                    const expected = baseline.get(label)!;
                    const actual = perCase.get(label)!;
                    expect(actual.tier).toBe(expected.tier);
                    expect(actual.mustBlock).toBe(expected.mustBlock);
                    expect(actual.confidence).toBe(expected.confidence);
                    expect(actual.rationale).toBe(expected.rationale);
                }

                expect(perCase.get('error, no patch')!.mustBlock).toBe(true);
                expect(perCase.get('plain warning, no patch')!.mustBlock).toBe(false);
                expect(perCase.get('plain warning, patch')!.tier).toBe('actionable');
                expect(perCase.get('plain warning, patch')!.confidence).toBeGreaterThanOrEqual(
                    perCase.get('plain warning, no patch')!.confidence,
                );
            }

            const calibrated = adjudicateAll({
                ruleCalibrationStats: [
                    { rule: 'AR-DEMO-002', truePositives: 2, falsePositives: 60 },
                ],
            });
            const nativeBefore = plain.get('engine')!.get('plain warning, patch')!;
            const nativeAfter = calibrated.get('engine')!.get('plain warning, patch')!;
            expect(nativeBefore.confidenceSource).toBe('uncalibrated');
            expect(nativeAfter.confidenceSource).toBe('calibrated');
            expect(nativeAfter.confidence).toBeLessThan(nativeBefore.confidence);

            for (const backend of BACKENDS) {
                const after = calibrated.get(backend.name)!.get('plain warning, patch')!;
                expect(after.confidence).toBe(nativeAfter.confidence);
                expect(after.calibrationSampleSize).toBe(nativeAfter.calibrationSampleSize);
            }

            const baselineCats = buildReviewQueue([...baseline.values()]).map((r) => r.category);
            expect(baselineCats.length).toBeGreaterThan(0);
            for (const backend of BACKENDS) {
                const queueCats = buildReviewQueue([...plain.get(backend.name)!.values()]).map(
                    (r) => r.category,
                );
                expect(queueCats).toEqual(baselineCats);
                for (const finding of plain.get(backend.name)!.values()) {
                    if (finding.mustBlock || finding.executablePatch) {
                        expect(categorizeForReview(finding)).toBeUndefined();
                    }
                }
            }
        });
    });

    describe('Library vs CLI Post-Scan Pipeline Parity', () => {
        function normalizePostScan(report: ScanReport) {
            return {
                issues: report.issues.map((issue) => ({
                    rule: issue.rule,
                    file: issue.location.file.replace(/\\/g, '/'),
                    line: issue.location.start.line,
                    severity: issue.severity,
                    suppression: issue.suppression ? issue.suppression.reason : null,
                    isNew: Boolean(issue.isNew),
                })),
                suppressedCount: report.summary.suppressedCount ?? 0,
                disabledAnalyzers: report.summary.disabledAnalyzers ?? [],
                ratchetBaselineUsed: Boolean(report.summary.ratchetBaselineUsed),
                filesScanned: report.summary.filesScanned,
            };
        }

        it('keeps scan() and scanAndRender() identical across suppressions, cycles, baseline ratchets, and matchFile globs', async () => {
            const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-postscan-'));
            const globRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-glob-suppress-'));
            const configPath = path.join(root, 'auto-refactor.config.json');
            const baselinePath = path.join(root, 'baseline.json');
            const cliOut = path.join(root, 'cli-report.json');
            const off = { enabled: false };
            const config = {
                include: ['**/*.py'],
                analyzers: {
                    'dependency-graph': { enabled: true, options: { detectCycles: true } },
                    comments: off,
                    governance: off,
                },
                suppressions: [
                    {
                        matchAnalyzer: 'dependency-graph',
                        matchRule: 'import-cycle',
                        downgradeTo: 'info',
                        reason: 'cycle accepted by review board for the parity fixture',
                    },
                ],
            };
            const options = { root, configFile: configPath, logLevel: 'silent' as const };
            const runCli = async (opts: Record<string, unknown>) => {
                expect(
                    await scanAndRender({ ...opts, format: 'json', out: cliOut, cache: false }),
                ).toBe(0);
                return JSON.parse(fs.readFileSync(cliOut, 'utf8')) as ScanReport;
            };

            try {
                writeFiles(root, {
                    'auto-refactor.config.json': JSON.stringify(config, null, 2),
                    'app/a.py': 'from app.b import helper\n\n\ndef entry():\n    return helper()\n',
                    'app/b.py': 'from app.a import entry\n\n\ndef helper():\n    return entry()\n',
                });

                const libInitial = await scan(options);
                expect(normalizePostScan(libInitial)).toEqual(
                    normalizePostScan(await runCli(options)),
                );

                const cycles = libInitial.issues.filter((i) => i.rule === 'import-cycle');
                expect(cycles).toHaveLength(1);
                expect(cycles[0].severity).toBe('info');
                expect(cycles[0].suppression).toBeDefined();
                expect(libInitial.summary.suppressedCount).toBe(1);
                expect(normalizePostScan(libInitial).disabledAnalyzers).toContain('comments');

                await runCli({
                    ...options,
                    updateBaseline: baselinePath,
                    baselineGranularity: 'grouped',
                });
                const frozen = JSON.parse(fs.readFileSync(baselinePath, 'utf8')) as {
                    granularity?: string;
                };
                expect(frozen.granularity).toBe('grouped');

                const withBaseline = {
                    ...options,
                    baseline: baselinePath,
                    baselineGranularity: 'grouped' as const,
                };
                const libRatchet = await scan(withBaseline);
                const cliRatchet = await runCli(withBaseline);
                expect(libRatchet.summary.ratchetBaselineUsed).toBe(true);
                expect(libRatchet.issues.filter((i) => i.isNew)).toHaveLength(0);
                expect(normalizePostScan(libRatchet)).toEqual(normalizePostScan(cliRatchet));

                writeFiles(root, {
                    'app/c.py': 'from app.d import gamma\n\n\ndef alpha():\n    return gamma()\n',
                    'app/d.py': 'from app.c import alpha\n\n\ndef gamma():\n    return alpha()\n',
                });
                const libNew = await scan(withBaseline);
                const cliNew = await runCli(withBaseline);
                const newCount = libNew.issues.filter((i) => i.isNew).length;
                expect(newCount).toBeGreaterThan(0);
                expect(newCount).toBe(
                    libNew.issues.filter((i) => i.isNew && i.rule === 'import-cycle').length,
                );
                expect(normalizePostScan(libNew)).toEqual(normalizePostScan(cliNew));

                writeFiles(globRoot, {
                    'auto-refactor.config.json': JSON.stringify({
                        include: ['**/*.ts'],
                        analyzers: {
                            constants: { enabled: true, options: { magicNumberMin: 3 } },
                            comments: off,
                            governance: off,
                        },
                        suppressions: [
                            {
                                matchFile: 'legacy/**',
                                matchRule: 'magic-number',
                                reason: 'legacy adapters carry domain tables',
                            },
                        ],
                    }),
                    'legacy/pricing.ts':
                        'export function scale(x: number): number {\n  return x * 12345;\n}\n',
                    'src/app.ts':
                        'export function scale(x: number): number {\n  return x * 54321;\n}\n',
                });
                const globbed = await scan({
                    root: globRoot,
                    configFile: path.join(globRoot, 'auto-refactor.config.json'),
                    logLevel: 'silent',
                    cache: false,
                });
                const unSuppressedMagic = (prefix: string) =>
                    globbed.issues.filter(
                        (i) =>
                            i.rule === 'magic-number' &&
                            i.location.file.startsWith(prefix) &&
                            !i.suppression,
                    );
                expect(unSuppressedMagic('src/')).toHaveLength(1);
                expect(unSuppressedMagic('legacy/')).toHaveLength(0);
                expect(globbed.summary.suppressedCount).toBe(1);
            } finally {
                fs.rmSync(root, { recursive: true, force: true });
                fs.rmSync(globRoot, { recursive: true, force: true });
            }
        });
    });
});
