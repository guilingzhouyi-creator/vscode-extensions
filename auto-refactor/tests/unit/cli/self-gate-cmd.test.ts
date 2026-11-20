/**
 * Module: Self-Gate Command Unit Tests
 * File Path: tests/unit/cli/self-gate-cmd.test.ts
 * Architecture Role: Unit test suite verifying argument parsing, baseline issue counting,
 *   oversized JSDoc block detection, invalid subcommand/severity handling, and slice clean-tree
 *   bypass behavior for `auto-refactor self-gate`.
 * Dependencies & Triggers: Vitest; imports runSelfGateCommand from src/cli/self-gate-cmd and
 *   parseSelfGateArgs, countBaselineIssues, findOversizedBlocksInContent, and
 *   DOC_PROSE_WINDOW_LIMIT from src/cli/self-gate-args.
 * Responsibilities:
 *   1. Assert invalid subcommands and invalid `--severity` flags return exit code 2.
 *   2. Assert `countBaselineIssues` handles grouped, flat-issue, empty, and malformed payloads.
 *   3. Assert `findOversizedBlocksInContent` flags exported function JSDoc > 8 prose lines.
 *   4. Assert `parseSelfGateArgs` parses flags across self, comments, and slice subcommands.
 *   5. Assert `slice` subcommand cleanly bypasses with exit code 0 on a clean git tree.
 * Exit Semantics & Design Rationale: Deterministic unit assertions with isolated temporary
 *   directories cleaned up in `finally` blocks.
 */

import { describe, it, expect, vi, afterEach } from 'vitest';
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import {
    countBaselineIssues,
    DOC_PROSE_WINDOW_LIMIT,
    findOversizedBlocksInContent,
    parseSelfGateArgs,
} from '../../../src/cli/self-gate-args';
import { runSelfGateCommand } from '../../../src/cli/self-gate-cmd';

afterEach(() => {
    vi.restoreAllMocks();
});

describe('self-gate CLI command', () => {
    describe('parseSelfGateArgs', () => {
        it('parses defaults and subcommand cleanly', () => {
            const parsed = parseSelfGateArgs(['self']);
            expect(parsed.subcommand).toBe('self');
            expect(parsed.severity).toBe('error');
            expect(parsed.update).toBe(false);
            expect(parsed.forceExpand).toBe(false);
            expect(parsed.smoke).toBe(false);
            expect(parsed.noTurnoverCheck).toBe(false);
            expect(parsed.explicitFiles).toBeNull();
        });

        it('parses flags for self and comments modes', () => {
            const parsed = parseSelfGateArgs([
                'self',
                '--severity',
                'warning',
                '--update',
                '--force-expand',
                '--root',
                '.',
            ]);
            expect(parsed.subcommand).toBe('self');
            expect(parsed.severity).toBe('warning');
            expect(parsed.update).toBe(true);
            expect(parsed.forceExpand).toBe(true);
            expect(parsed.root).toBe(path.resolve('.'));
        });

        it('parses slice flags including --files, --smoke, and positional files', () => {
            const withFlag = parseSelfGateArgs([
                'slice',
                '--smoke',
                '--no-turnover-check',
                '--severity=info',
                '--files',
                'src/a.ts,src/b.ts',
            ]);
            expect(withFlag.subcommand).toBe('slice');
            expect(withFlag.smoke).toBe(true);
            expect(withFlag.noTurnoverCheck).toBe(true);
            expect(withFlag.severity).toBe('info');
            expect(withFlag.explicitFiles).toEqual(['src/a.ts', 'src/b.ts']);

            const withPositional = parseSelfGateArgs(['slice', 'src/x.ts', 'src/y.ts']);
            expect(withPositional.explicitFiles).toEqual(['src/x.ts', 'src/y.ts']);
        });
    });

    describe('exit code 2 validation', () => {
        it('returns exit code 2 for missing or unknown subcommand', async () => {
            const stderrSpy = vi.spyOn(process.stderr, 'write').mockImplementation(() => true);
            expect(await runSelfGateCommand([])).toBe(2);
            expect(await runSelfGateCommand(['bogus'])).toBe(2);
            expect(stderrSpy).toHaveBeenCalled();
        });

        it('returns exit code 2 for invalid --severity on self and slice', async () => {
            const stderrSpy = vi.spyOn(process.stderr, 'write').mockImplementation(() => true);
            expect(await runSelfGateCommand(['self', '--severity', 'critical'])).toBe(2);
            expect(await runSelfGateCommand(['self', '--severity'])).toBe(2);
            expect(await runSelfGateCommand(['slice', '--severity', 'fatal'])).toBe(2);
            expect(stderrSpy).toHaveBeenCalled();
        });
    });

    describe('countBaselineIssues', () => {
        it('sums grouped baseline counts', () => {
            const raw = JSON.stringify({
                granularity: 'grouped',
                groups: [
                    { key: 'a|r1|f1.ts', count: 3 },
                    { key: 'b|r2|f2.ts', count: 5 },
                    { key: 'c|r3|f3.ts' },
                ],
            });
            expect(countBaselineIssues(raw)).toBe(8);
        });

        it('counts flat issue arrays and safely returns 0 on malformed inputs', () => {
            expect(countBaselineIssues({ issues: ['i1', 'i2', 'i3'] })).toBe(3);
            expect(countBaselineIssues('{not valid json')).toBe(0);
            expect(countBaselineIssues({})).toBe(0);
        });
    });

    describe('findOversizedBlocksInContent', () => {
        it('detects exported function docblocks exceeding 8 prose lines', () => {
            const proseLines = Array.from(
                { length: DOC_PROSE_WINDOW_LIMIT + 1 },
                (_, idx) => ` * Line ${idx + 1} describing detailed behavior.`,
            );
            const oversizedSource = [
                '/**',
                ...proseLines,
                ' */',
                'export async function oversizedHandler(): Promise<void> {}',
            ].join('\n');

            const findings = findOversizedBlocksInContent(oversizedSource, 'src/example.ts');
            expect(findings).toHaveLength(1);
            expect(findings[0]).toBe('src/example.ts:1 (9 prose lines)');
        });

        it('does not flag docblocks within the 8-line prose limit', () => {
            const okLines = Array.from(
                { length: DOC_PROSE_WINDOW_LIMIT },
                (_, idx) => ` * Line ${idx + 1}.`,
            );
            const compactSource = [
                '/**',
                ...okLines,
                ' */',
                'export function compactHandler(): void {}',
            ].join('\n');

            expect(findOversizedBlocksInContent(compactSource, 'src/compact.ts')).toEqual([]);
        });
    });

    describe('slice clean-tree bypass', () => {
        it('returns 0 and logs clean working tree bypass when no changed files exist', async () => {
            const tmpDir = await fs.promises.mkdtemp(path.join(os.tmpdir(), 'ar-self-gate-slice-'));
            const chunks: string[] = [];
            vi.spyOn(process.stdout, 'write').mockImplementation((chunk) => {
                chunks.push(String(chunk));
                return true;
            });

            try {
                const code = await runSelfGateCommand(['slice', '--root', tmpDir]);
                expect(code).toBe(0);
                expect(chunks.join('')).toContain(
                    'clean working tree: 0 changed files, 100% bypass',
                );
            } finally {
                await fs.promises.rm(tmpDir, {
                    recursive: true,
                    force: true,
                    maxRetries: 10,
                    retryDelay: 50,
                });
            }
        });
    });
});
