/**
 * Verifies the shell-safety analyzer rules `GUARD-DESTR-001` and `GUARD-VAR-001`,
 * including alias propagation, dialect isolation, negative look-alikes, and option switches.
 */
import { describe, expect, it } from 'vitest';
import { ShellSafetyAnalyzer } from '../../../src/analyzers/shell-safety';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

const RULE_DESTR = 'GUARD-DESTR-001';
const RULE_VAR = 'GUARD-VAR-001';

function buildContext(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
): AnalyzerContext {
    return {
        filePath,
        content,
        config: { analyzers: {}, archetype: 'business' } as unknown as AnalyzerContext['config'],
        options,
        root: undefined as unknown as AnalyzerContext['root'],
        adapter: undefined as unknown as AnalyzerContext['adapter'],
    };
}

function runRule(
    filePath: string,
    content: string,
    rule: string,
    options?: Record<string, unknown>,
): Issue[] {
    return new ShellSafetyAnalyzer()
        .analyze(undefined, buildContext(filePath, content, options))
        .filter((issue) => issue.rule === rule);
}

describe('shell-safety analyzer (GUARD-DESTR-001 and GUARD-VAR-001)', () => {
    it('flags literal roots, home expressions, and joined paths with GUARD-DESTR-001', () => {
        const cases: readonly [string, string, string][] = [
            [
                'scripts/sample.ps1',
                'Remove-Item -LiteralPath $env:USERPROFILE -Recurse -Force',
                'PowerShell home expression',
            ],
            [
                'scripts/sample.ps1',
                'Remove-Item -Path "C:\\" -Recurse -Force',
                'PowerShell drive root',
            ],
            ['scripts/sample.sh', 'rm -rf /', 'POSIX filesystem root'],
            ['scripts/sample.sh', 'rm -rf "$HOME"', 'POSIX home expression'],
            ['scripts/sample.sh', 'rm -rf "$HOME/staging"', 'POSIX joined home path'],
            [
                'src/sample.ts',
                'fs.rmSync(process.env.USERPROFILE, { recursive: true, force: true });',
                'JavaScript home expression',
            ],
        ];

        const hitLabels = cases
            .filter(([filePath, source]) => runRule(filePath, source, RULE_DESTR).length > 0)
            .map(([, , label]) => label);
        expect(hitLabels).toEqual(cases.map(([, , label]) => label));
    });

    it('flags a recursive delete that names no operand', () => {
        const findings = runRule('scripts/sample.ps1', 'Remove-Item -Recurse -Force', RULE_DESTR);
        expect(findings).toHaveLength(1);
    });

    it('traces variable assignments and loop aliases to the taint source', () => {
        const content = [
            '$profile = Join-Path $HOME "Low"',
            '$staging = Join-Path $profile "case"',
            'foreach ($d in @($staging)) {',
            '    Remove-Item -LiteralPath $d -Recurse -Force',
            '}',
        ].join('\n');
        const findings = runRule('scripts/incident.ps1', content, RULE_DESTR);

        expect(findings).toHaveLength(1);
        expect(String(findings[0].detail?.reason ?? '')).toContain('->');
    });

    it('stays silent on script-owned and literal relative paths', () => {
        const sources: readonly [string, string][] = [
            ['scripts/cleanup.sh', 'rm -rf "$WORKDIR/out"'],
            ['scripts/cleanup.sh', 'rm -rf "${CACHE_DIR}"'],
            [
                'src/cli/self-test-cmd.ts',
                'fs.rmSync(fixtureRoot, { recursive: true, force: true });',
            ],
            ['scripts/cleanup.ps1', 'Remove-Item -LiteralPath $stagingDir -Recurse -Force'],
            ['scripts/cleanup.ps1', 'Remove-Item -Path ./dist -Recurse -Force'],
        ];

        const unexpected = sources.flatMap(([filePath, source]) =>
            runRule(filePath, source, RULE_DESTR),
        );
        expect(unexpected).toEqual([]);
    });

    it('discriminates on recursion flag and supported script dialect', () => {
        expect(runRule('scripts/sample.sh', 'rm -f "$LOG"', RULE_DESTR)).toHaveLength(0);
        expect(
            runRule('src/sample.ts', 'fs.rmSync(file, { force: true });', RULE_DESTR),
        ).toHaveLength(0);
        expect(runRule('src/sample.md', 'rm -rf /', RULE_DESTR)).toHaveLength(0);
    });

    it('reports every write shape shadowing a read-only PowerShell automatic variable', () => {
        const cases: readonly [string, number][] = [
            ['$home = "x"', 1],
            ['foreach ($PID in @(1)) { }', 1],
            ['[string]$Host = "x"', 1],
            ['$Error, $ShellId = $null, $null', 2],
            ['$ExecutionContext = $null', 1],
        ];

        const actualCounts = cases.map(
            ([source]) => runRule('scripts/sample.ps1', source, RULE_VAR).length,
        );
        expect(actualCounts).toEqual(cases.map(([, expected]) => expected));
    });

    it('stays silent on writable and type-constrained PowerShell look-alikes', () => {
        const sources = [
            '$Profile = "x"',
            '$PWD = "x"',
            '$Args = @()',
            '$LastExitCode = 0',
            '$PSItem = 1',
            '$Matches = @()',
            '$OutputEncoding = [Text.UTF8Encoding]::new($false)',
        ];

        const unexpected = sources.flatMap((source) =>
            runRule('scripts/sample.ps1', source, RULE_VAR),
        );
        expect(unexpected).toEqual([]);
    });

    it('confines GUARD-VAR-001 strictly to the PowerShell dialect', () => {
        expect(runRule('scripts/sample.sh', '$home = "x"', RULE_VAR)).toHaveLength(0);
    });

    it('allows each rule switch to disable its check independently', () => {
        const psContent = [
            '$home = "x"',
            'Remove-Item -LiteralPath $env:USERPROFILE -Recurse -Force',
        ].join('\n');

        expect(
            runRule('scripts/sample.ps1', psContent, RULE_DESTR, {
                checkDestructiveOperands: false,
            }),
        ).toHaveLength(0);
        expect(
            runRule('scripts/sample.ps1', psContent, RULE_VAR, {
                checkAutomaticVariables: false,
            }),
        ).toHaveLength(0);
        expect(runRule('scripts/sample.ps1', psContent, RULE_VAR)).toHaveLength(1);
    });

    it('declares analyzer name and error severity consistently', () => {
        const analyzer = new ShellSafetyAnalyzer();
        const findings = runRule(
            'scripts/sample.ps1',
            'Remove-Item -LiteralPath $env:USERPROFILE -Recurse -Force',
            RULE_DESTR,
        );

        expect(analyzer.name).toBe('shell-safety');
        expect(findings[0].analyzer).toBe('shell-safety');
        expect(findings[0].severity).toBe('error');
    });
});
