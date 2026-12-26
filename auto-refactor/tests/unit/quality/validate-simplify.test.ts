/**
 * Verifies simplification analyzer rules (`SIM-LONG-001`, `SIM-COMC-001`, `SIM-EMPTY-001`,
 * `SIM-PRNT-001`, `SIM-FLAT-002`, `SIM-TRN-001`, `SIM-IMM-001`, `SIM-ELSE-001`, `SIM-BOOL-001`,
 * `SIM-GUARD-001`) and threshold overrides via `scan()`.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';
import { SIMPLIFY_FIXTURES } from './validate-simplify-fixtures';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

let root = '';
let issues: Issue[] = [];

function byRule(rule: string): Issue[] {
    return issues.filter((issue) => issue.rule === rule);
}

beforeAll(async () => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-simplify-'));
    for (const [name, content] of Object.entries(SIMPLIFY_FIXTURES)) {
        const abs = path.join(root, name);
        fs.mkdirSync(path.dirname(abs), { recursive: true });
        fs.writeFileSync(abs, content, 'utf8');
    }
    const configFile = path.join(root, 'ar.config.json');
    fs.writeFileSync(
        configFile,
        JSON.stringify({
            thresholds: { maxFunctionLines: 60 },
            analyzers: {
                simplify: { options: { checkGuardClauses: true, maxGuardClauseNesting: 3 } },
            },
        }),
        'utf8',
    );
    const report = await scan({
        root,
        configFile,
        include: ['**/*.ts', '**/*.py'],
        analyzers: ['simplify'],
        cache: false,
        daemon: 'off',
        logLevel: 'silent',
        respectGitignore: false,
        workers: 1,
    });
    issues = report.issues;
});

afterAll(() => {
    if (root) {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('simplify analyzer rules', () => {
    it('flags over-long functions (SIM-LONG-001) and skips functions below threshold', () => {
        const long = byRule('SIM-LONG-001');
        expect(long).toHaveLength(1);
        expect(long[0].location.file).toBe('long.ts');
        expect(Number(long[0].detail?.lines ?? 0)).toBeGreaterThanOrEqual(66);
        expect(issues.some((issue) => issue.location.file === 'medium.ts')).toBe(false);
    });

    it('flags commented-out code streaks (SIM-COMC-001) while keeping prose silent', () => {
        const comments = byRule('SIM-COMC-001');
        expect(comments).toHaveLength(1);
        expect(comments[0].location.file).toBe('commented.py');
    });

    it('flags placeholder bodies (SIM-EMPTY-001) while exempting Protocol stubs and docstrings', () => {
        const emptyFiles = byRule('SIM-EMPTY-001')
            .map((issue) => issue.location.file)
            .sort();
        expect(emptyFiles).toEqual(['empty.py', 'empty.ts']);
        const falsePositives = byRule('SIM-EMPTY-001').filter((issue) =>
            ['protocol_stub.py', 'docstring_example.py'].includes(issue.location.file),
        );
        expect(falsePositives).toEqual([]);
    });

    it('flags debug print outside cli/ and scripts/ (SIM-PRNT-001)', () => {
        const debug = byRule('SIM-PRNT-001');
        expect(debug).toHaveLength(1);
        expect(debug[0].location.file).toBe('debug.py');
    });

    it('flags deep conditional nesting (SIM-FLAT-002)', () => {
        const flat = byRule('SIM-FLAT-002');
        expect(flat).toHaveLength(1);
        expect(flat[0].location.file).toBe('deep_nested.ts');
        expect(Number(flat[0].detail?.nestingDepth ?? 0)).toBeGreaterThanOrEqual(4);
    });

    it('identifies ternary folding (SIM-TRN-001) and immutable const candidates (SIM-IMM-001)', () => {
        const trn = byRule('SIM-TRN-001').filter((issue) => issue.location.file === 'ternary.ts');
        expect(trn).toHaveLength(3);
        expect(trn.every((issue) => issue.location.file === 'ternary.ts')).toBe(true);

        const imm = byRule('SIM-IMM-001').filter((issue) => issue.location.file === 'ternary.ts');
        expect(imm).toHaveLength(1);
        expect(imm[0].detail?.canMakeImmutable).toBe(true);
        expect(imm[0].detail?.rewardBonus).toBe(5);
    });

    it('flags redundant else branches after terminating statements (SIM-ELSE-001)', () => {
        const redundantElse = byRule('SIM-ELSE-001');
        const files = redundantElse.map((issue) => issue.location.file);

        expect(files).toContain('redundant_else_return.ts');
        expect(files).toContain('redundant_else_throw.ts');
        expect(files).toContain('redundant_else_break.ts');
        expect(files).toContain('redundant_else_continue.ts');
        expect(files).not.toContain('no_else_if.ts');
        expect(redundantElse.every((issue) => issue.severity === 'info')).toBe(true);
    });

    it('flags simplifiable boolean returns (SIM-BOOL-001) and skips normal/complex forms', () => {
        const boolReturn = byRule('SIM-BOOL-001');
        const files = boolReturn.map((issue) => issue.location.file);

        expect(files).toContain('bool_return_ifelse.ts');
        expect(files).toContain('bool_return_ternary.ts');
        expect(files).toContain('bool_return_noelse.ts');
        expect(files).not.toContain('bool_return_normal.ts');
        expect(files).not.toContain('bool_return_complex.ts');
        expect(boolReturn.every((issue) => issue.severity === 'info')).toBe(true);
    });

    it('flags consecutive guard clause opportunities (SIM-GUARD-001)', () => {
        const guardClause = byRule('SIM-GUARD-001');
        const files = guardClause.map((issue) => issue.location.file);

        expect(files).toContain('guard_clauses_3.ts');
        expect(files).toContain('guard_clauses_throw.ts');
        expect(files).not.toContain('guard_clauses_2.ts');
        expect(files).not.toContain('guard_clauses_middle.ts');
        expect(files).not.toContain('guard_clauses_mixed.ts');
        expect(guardClause.every((issue) => issue.severity === 'info')).toBe(true);
    });

    it('honours tighter maxFunctionLines override from config', async () => {
        const strictConfig = path.join(root, 'strict.config.json');
        fs.writeFileSync(
            strictConfig,
            JSON.stringify({
                thresholds: { maxFunctionLines: 40 },
                analyzers: { simplify: { enabled: true, options: { maxFunctionLines: 40 } } },
            }),
            'utf8',
        );
        const strictReport = await scan({
            root,
            configFile: strictConfig,
            include: ['medium.ts'],
            analyzers: ['simplify'],
            cache: false,
            daemon: 'off',
            logLevel: 'silent',
            respectGitignore: false,
            workers: 1,
        });

        expect(strictReport.issues.filter((issue) => issue.rule === 'SIM-LONG-001')).toHaveLength(
            1,
        );
    });
});
