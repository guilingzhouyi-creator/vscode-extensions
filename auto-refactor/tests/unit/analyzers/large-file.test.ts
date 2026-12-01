/**
 * Module: Unit Test — Large File & Volume Analyzer Suite
 * File Path: tests/unit/analyzers/large-file.test.ts
 * Architecture Role: Exercises LargeFileAnalyzer across physical LOC, ELOC ceilings,
 *   and density envelope constraints.
 * Dependencies & Triggers: vitest (describe, it, expect); imports LargeFileAnalyzer;
 *   triggered by `npm run test:unit`.
 * Responsibilities: Assert large-file detection on oversized files and compliance on standard files.
 * Exit Semantics & Design Rationale: Fast in-memory unit tests executing under 15ms.
 */

import { describe, it, expect, afterEach } from 'vitest';
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { LargeFileAnalyzer } from '../../../src/analyzers/large-file';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { OxcProjector } from '../../../src/core/ast/oxc-projector';
import { analyzeCodeDensity } from '../../../src/core/intelligence/code-density-analyzer';
import { partitionFileZones } from '../../../src/core/intelligence/zone-partitioner';
import type { AnalyzerContext } from '../../../src/core/types';

const requireDist = createRequire(import.meta.url);
const { scan } = requireDist('../../../dist/api') as typeof import('../../../src/api');

describe('LargeFileAnalyzer Suite', () => {
    const analyzer = new LargeFileAnalyzer();

    function createCtx(filePath: string, content: string, options = {}): AnalyzerContext {
        return {
            filePath,
            content,
            options: {
                fileLinesWarn: 20,
                fileLinesFail: 50,
                fileFunctionsWarn: 5,
                ...options,
            },
            config: {},
        };
    }

    it('permits compact module within configured thresholds', () => {
        const code = [
            'export function hello(): string {',
            '    return "world";',
            '}',
        ].join('\n');
        const ctx = createCtx('src/hello.ts', code);
        const issues = analyzer.analyze(undefined, ctx);
        const volumeIssues = issues.filter((i) => i.rule === 'large-file' || i.rule.startsWith('VOL-'));
        expect(volumeIssues).toHaveLength(0);
    });

    it('flags oversized file exceeding line thresholds', () => {
        const lines: string[] = ['// Oversized file test header'];
        for (let i = 0; i < 30; i++) {
            lines.push(`export function fn_${i}(): number { return ${i}; }`);
        }
        const code = lines.join('\n');
        const ctx = createCtx('src/huge-module.ts', code, { fileLinesWarn: 15, fileFunctionsWarn: 3 });
        const issues = analyzer.analyze(undefined, ctx);
        const volumeIssues = issues.filter((i) => i.rule === 'large-file' || i.rule.startsWith('VOL-'));
        expect(volumeIssues.length).toBeGreaterThan(0);
        expect(volumeIssues[0].severity).toBe('warning');
    });

    it('skips markdown documentation files by extension exemption', () => {
        const lines: string[] = ['# Architecture Document'];
        for (let i = 0; i < 100; i++) {
            lines.push(`Line ${i}: detailed description of architecture.`);
        }
        const code = lines.join('\n');
        const ctx = createCtx('docs/arch.md', code);
        const issues = analyzer.analyze(undefined, ctx);
        expect(issues).toHaveLength(0);
    });

    it('keeps OxcProjector root.children lazy and matches materialized zone partitioning', () => {
        const source = [
            'export function computeKernel(x: number): number {',
            '    return x * 2;',
            '}',
            'export class ServiceGateway {',
            '    handle(): number { return 1; }',
            '}',
            'const EMBEDDED_MARKER_TEXT = "#[cfg(test)]\\nmod tests {}";',
        ].join('\n');
        const adapter = new OxcAdapter();
        const materialized = adapter.parse(source, 'src/sample.ts').root;
        const projector = adapter.project(source, 'src/sample.ts', {
            needNames: true,
            needPositions: true,
            needLiterals: false,
            needComplexity: true,
        }) as OxcProjector;

        const projectedRoot = projector.project(projector.root, undefined, undefined);
        const internalProjector = projector as unknown as {
            topLevelChildrenCache: unknown[] | null;
        };
        expect(internalProjector.topLevelChildrenCache).toBeNull();

        const projectedChildren = projectedRoot.children ?? [];
        expect(internalProjector.topLevelChildrenCache).not.toBeNull();
        expect(projectedChildren.length).toBe(materialized.children?.length ?? 0);

        const density = analyzeCodeDensity(source, 'src/sample.ts');
        expect(partitionFileZones(source, 'src/sample.ts', density, projectedRoot)).toEqual(
            partitionFileZones(source, 'src/sample.ts', density, materialized),
        );
    });

    describe('AR_FASTPATH=0 vs AR_FASTPATH=1 large-file parity', () => {
        const prevFastpath = process.env.AR_FASTPATH;

        afterEach(() => {
            if (prevFastpath === undefined) {
                delete process.env.AR_FASTPATH;
            } else {
                process.env.AR_FASTPATH = prevFastpath;
            }
        });

        it('matches materialized diagnostics on string-literal embedded-test markers and 900+ LOC modules', async () => {
            const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-largefile-parity-'));
            try {
                const stringMarkerLines: string[] = [
                    '/** Fixture reproducing string-literal #[cfg(test)] fallback divergence. */',
                    'const EMBEDDED_RUST_PATTERN = "#[cfg(test)]";',
                ];
                for (let i = 0; i < 420; i++) {
                    stringMarkerLines.push(
                        `export function helperRule${i}(v: number): number { return v + ${i}; }`,
                    );
                }
                const largeModuleLines: string[] = [
                    '/** Fixture reproducing 900+ LOC elastic/zone parity under fastpath. */',
                ];
                for (let i = 0; i < 920; i++) {
                    largeModuleLines.push(`const entry${i} = ${i};`);
                }
                largeModuleLines.push(
                    'export function summarizeEntries(limit: number): number { return limit + entry0; }',
                );

                fs.mkdirSync(path.join(tempRoot, 'src'), { recursive: true });
                fs.writeFileSync(
                    path.join(tempRoot, 'src', 'rust-pattern-host.ts'),
                    `${stringMarkerLines.join('\n')}\n`,
                );
                fs.writeFileSync(
                    path.join(tempRoot, 'src', 'oversized-rules.ts'),
                    `${largeModuleLines.join('\n')}\n`,
                );

                const runScan = async (flag: '0' | '1') => {
                    process.env.AR_FASTPATH = flag;
                    return scan({
                        root: tempRoot,
                        include: ['src/**/*.ts'],
                        parser: 'oxc',
                        cacheEnabled: false,
                        warm: false,
                        workers: 1,
                        failOnIssue: false,
                        format: 'json',
                        logLevel: 'error',
                    });
                };

                const matReport = await runScan('0');
                const projReport = await runScan('1');

                const normalize = (report: Awaited<ReturnType<typeof runScan>>) => ({
                    issuesTotal: report.summary.issuesTotal,
                    byAnalyzer: report.summary.byAnalyzer,
                    issues: report.issues.map(({ analyzer, rule, severity, message, location, detail }) => ({
                        analyzer,
                        rule,
                        severity,
                        message,
                        location,
                        detail,
                    })),
                    fileMetrics: report.fileMetrics,
                });

                expect(normalize(projReport)).toEqual(normalize(matReport));
            } finally {
                fs.rmSync(tempRoot, { recursive: true, force: true });
            }
        });
    });
});
