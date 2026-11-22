/**
 * Verifies core `shell-lint` rules across POSIX shell (`.sh`/`.zsh`), PowerShell (`.ps1`/`.psm1`),
 * approved compound PowerShell verbs, and non-shell decoy exclusion.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SHELL_BAD = [
    '#!/bin/bash',
    '',
    'result=`echo hello`',
    '',
    'if [ $foo = "bar" ]; then',
    '  echo yes',
    'fi',
    '',
    'cd /tmp/some_dir',
    'ls',
    '',
    'read name',
    '',
    'for arg in $*; do',
    '  echo $arg',
    'done',
    '',
    'echo -e "hello\\nworld"',
    '',
    'echo $name',
    '',
].join('\n');

const SHELL_GOOD = [
    '#!/usr/bin/env bash',
    'set -euo pipefail',
    '',
    'result=$(echo hello)',
    '',
    'if [[ "$foo" == "bar" ]]; then',
    '  echo yes',
    'fi',
    '',
    'cd /tmp/some_dir || exit 1',
    'ls',
    '',
    'read -r -t 10 name',
    '',
    'for arg in "$@"; do',
    '  echo "$arg"',
    'done',
    '',
    'printf "%s\\n" "hello world"',
    '',
    'echo "$name"',
    '',
].join('\n');

const SHELL_NOSHEBANG = [
    '# A script without shebang',
    'set -euo pipefail',
    '',
    'echo "hello"',
    '',
].join('\n');

const PS_BAD = [
    'ls C:\\temp',
    'dir C:\\windows',
    '',
    'function Do-Stuff {',
    '  param($Name, $Count)',
    '  Get-ChildItem $Name',
    '}',
    '',
    'function Get-Foo {',
    '  param($Bar, $Baz)',
    '  Write-Output $Bar',
    '}',
    '',
].join('\n');

const PS_GOOD = [
    '$ErrorActionPreference = "Stop"',
    '',
    'Get-ChildItem C:\\temp',
    '',
    'function Get-Stuff {',
    '  [CmdletBinding()]',
    '  param(',
    '    [string]$Name,',
    '    [int]$Count',
    '  )',
    '  Get-ChildItem $Name',
    '}',
    '',
    'function Get-Foo {',
    '  [CmdletBinding()]',
    '  param(',
    '    [string]$Bar,',
    '    [string]$Baz',
    '  )',
    '  Write-Output $Bar',
    '}',
    '',
].join('\n');

const PS_COMPOUND_VERBS_GOOD = [
    '$ErrorActionPreference = "Stop"',
    '',
    'function ConvertTo-NormalizedPath {',
    '  [CmdletBinding()]',
    '  param(',
    '    [string]$Path',
    '  )',
    '  Write-Output $Path',
    '}',
    '',
    'function ConvertFrom-RawValue {',
    '  [CmdletBinding()]',
    '  param(',
    '    [string]$Raw',
    '  )',
    '  Write-Output $Raw',
    '}',
    '',
    'function Out-ToDisplay {',
    '  [CmdletBinding()]',
    '  param(',
    '    [string]$Text',
    '  )',
    '  Write-Output $Text',
    '}',
    '',
].join('\n');

const PSM1_BAD = [
    'function Invoke-MyCmd {',
    '  param($InputObject)',
    '  ls $InputObject',
    '}',
    '',
].join('\n');

let workspaceRoot = '';
let issues: Issue[] = [];

function inFile(file: string): Issue[] {
    return issues.filter((issue) => issue.location.file === file);
}

function byRuleInFile(rule: string, file: string): number {
    return issues.filter((issue) => issue.rule === rule && issue.location.file === file).length;
}

beforeAll(async () => {
    workspaceRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-shellint-rules-'));
    fs.writeFileSync(path.join(workspaceRoot, 'bad.sh'), SHELL_BAD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'good.sh'), SHELL_GOOD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'zscript.zsh'), SHELL_BAD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'noshebang.sh'), SHELL_NOSHEBANG, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'bad.ps1'), PS_BAD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'good.ps1'), PS_GOOD, 'utf8');
    fs.writeFileSync(
        path.join(workspaceRoot, 'compound-verbs.ps1'),
        PS_COMPOUND_VERBS_GOOD,
        'utf8',
    );
    fs.writeFileSync(path.join(workspaceRoot, 'mymodule.psm1'), PSM1_BAD, 'utf8');
    fs.writeFileSync(
        path.join(workspaceRoot, 'decoy.js'),
        'const name = "hello"; console.log(name);\n',
        'utf8',
    );
    fs.writeFileSync(path.join(workspaceRoot, 'decoy.py'), 'name = "hello"\nprint(name)\n', 'utf8');

    const configFile = path.join(workspaceRoot, 'ar.config.json');
    fs.writeFileSync(configFile, JSON.stringify({}), 'utf8');

    const report = await scan({
        root: workspaceRoot,
        configFile,
        include: [
            '**/*.sh',
            '**/*.bash',
            '**/*.zsh',
            '**/*.ps1',
            '**/*.psm1',
            '**/*.psd1',
            '**/*.js',
            '**/*.py',
        ],
        analyzers: ['shell-lint'],
        cache: false,
        daemon: 'off',
        logLevel: 'silent',
        respectGitignore: false,
        workers: 1,
    });
    issues = report.issues.filter((issue) => issue.analyzer === 'shell-lint');
});

afterAll(() => {
    if (workspaceRoot) {
        fs.rmSync(workspaceRoot, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('shell-lint core POSIX shell and PowerShell rules', () => {
    it('flags core POSIX shell anti-patterns on bad.sh and suppresses SH-INIT-001 when shebang exists', () => {
        expect(byRuleInFile('SH-DEPR-001', 'bad.sh')).toBeGreaterThanOrEqual(2);
        expect(byRuleInFile('SH-CMD-001', 'bad.sh')).toBe(1);
        expect(byRuleInFile('SH-READ-001', 'bad.sh')).toBe(1);
        expect(byRuleInFile('SH-ARRAY-001', 'bad.sh')).toBe(1);
        expect(byRuleInFile('SH-ECHO-001', 'bad.sh')).toBe(1);
        expect(byRuleInFile('SH-QUOTE-001', 'bad.sh')).toBeGreaterThanOrEqual(1);
        expect(byRuleInFile('SH-INIT-001', 'bad.sh')).toBe(0);
        expect(byRuleInFile('SH-ERR-001', 'bad.sh')).toBe(1);
    });

    it('flags missing shebang on noshebang.sh while keeping SH-ERR-001 silent with strict mode', () => {
        expect(byRuleInFile('SH-INIT-001', 'noshebang.sh')).toBe(1);
        expect(byRuleInFile('SH-ERR-001', 'noshebang.sh')).toBe(0);
    });

    it('keeps clean shell scripts silent and covers .zsh files', () => {
        expect(inFile('good.sh')).toEqual([]);
        expect(byRuleInFile('SH-QUOTE-001', 'zscript.zsh')).toBeGreaterThanOrEqual(1);
    });

    it('flags PowerShell legacy patterns on bad.ps1 and accepts compound approved verbs', () => {
        expect(byRuleInFile('PS-ALIAS-001', 'bad.ps1')).toBeGreaterThanOrEqual(1);
        expect(byRuleInFile('PS-VERB-001', 'bad.ps1')).toBe(1);
        expect(byRuleInFile('PS-VERB-001', 'compound-verbs.ps1')).toBe(0);
        expect(byRuleInFile('PS-CMDLET-001', 'bad.ps1')).toBeGreaterThanOrEqual(1);
        expect(byRuleInFile('PS-PARAM-001', 'bad.ps1')).toBeGreaterThanOrEqual(1);
        expect(byRuleInFile('PS-ERROR-001', 'bad.ps1')).toBe(1);
    });

    it('keeps clean PowerShell silent, inspects .psm1 modules, and skips non-shell decoys', () => {
        expect(inFile('good.ps1')).toEqual([]);
        expect(byRuleInFile('PS-ALIAS-001', 'mymodule.psm1')).toBeGreaterThanOrEqual(1);
        expect(inFile('decoy.js')).toHaveLength(0);
        expect(inFile('decoy.py')).toHaveLength(0);
    });
});
