/**
 * Verifies shell and PowerShell engineering safety rules (`SH-{EOL,DOC,TRAP,SEC,SAFE,EXIT}-001`
 * and `PS-{DOC,TRAP,SEC,SAFE}-001`) against positive and negative fixtures.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SHELL_ENG_BAD = [
    '#!/usr/bin/env bash\r',
    'set -euo pipefail\r',
    '# Over 30 lines without module metadata header\r',
    'TEMP_DIR=$(mktemp -d)\r',
    'eval "$EXTERNAL_SCRIPT"\r',
    'read interactive_name\r',
    'git diff --quiet\r',
    ...Array.from({ length: 24 }, (_, idx) => `line${idx + 8}=1\r`),
    'echo "done"\r',
].join('\n');

const SHELL_ENG_GOOD = [
    '#!/usr/bin/env bash',
    '# Module: clean-runner',
    '# Description: Clean shell engineering fixture',
    '# Usage: ./clean-runner.sh',
    'set -euo pipefail',
    '',
    'TEMP_DIR=$(mktemp -d)',
    'trap \'rm -rf "$TEMP_DIR"\' EXIT',
    '',
    'STATUS=0; git diff --quiet || STATUS=$?',
    'read -r -t 5 safe_input',
    'CMD=("echo" "safe")',
    '"${CMD[@]}"',
    '',
].join('\n');

const PS_ENG_BAD = [
    '$ErrorActionPreference = "Stop"',
    '# Over 30 lines without help or module block',
    '$stream = [System.IO.FileStream]::new("data.bin", [System.IO.FileMode]::Open)',
    'iex "$dynamicCommand"',
    'Read-Host "Enter confirmation"',
    ...Array.from({ length: 26 }, (_, idx) => `$l${idx + 6}=1`),
    'Write-Output "done"',
].join('\r\n');

const PS_ENG_GOOD = [
    '<#',
    '.SYNOPSIS',
    'Clean PowerShell fixture.',
    '.DESCRIPTION',
    'Validates that engineering rules pass cleanly.',
    '#>',
    '$ErrorActionPreference = "Stop"',
    '',
    'try {',
    '  $stream = [System.IO.FileStream]::new("data.bin", [System.IO.FileMode]::Open)',
    '} finally {',
    '  if ($stream) { $stream.Dispose() }',
    '}',
    '',
    'if ([Environment]::UserInteractive -and -not [Console]::IsOutputRedirected) {',
    '  $key = Read-Host "Safe prompt"',
    '}',
    '',
    '& $cmd @params',
].join('\r\n');

let workspaceRoot = '';
let issues: Issue[] = [];

function inFile(file: string): Issue[] {
    return issues.filter((issue) => issue.location.file === file);
}

function byRuleInFile(rule: string, file: string): number {
    return issues.filter((issue) => issue.rule === rule && issue.location.file === file).length;
}

beforeAll(async () => {
    workspaceRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-shellint-safety-'));
    fs.writeFileSync(path.join(workspaceRoot, 'eng_bad.sh'), SHELL_ENG_BAD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'eng_good.sh'), SHELL_ENG_GOOD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'eng_bad.ps1'), PS_ENG_BAD, 'utf8');
    fs.writeFileSync(path.join(workspaceRoot, 'eng_good.ps1'), PS_ENG_GOOD, 'utf8');

    const configFile = path.join(workspaceRoot, 'ar.config.json');
    fs.writeFileSync(configFile, JSON.stringify({}), 'utf8');

    const report = await scan({
        root: workspaceRoot,
        configFile,
        include: ['**/*.sh', '**/*.bash', '**/*.zsh', '**/*.ps1', '**/*.psm1', '**/*.psd1'],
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

describe('shell-lint engineering safety rules', () => {
    it('flags all six shell engineering anti-patterns on eng_bad.sh', () => {
        expect(byRuleInFile('SH-EOL-001', 'eng_bad.sh')).toBe(1);
        expect(byRuleInFile('SH-DOC-001', 'eng_bad.sh')).toBe(1);
        expect(byRuleInFile('SH-TRAP-001', 'eng_bad.sh')).toBe(1);
        expect(byRuleInFile('SH-SEC-001', 'eng_bad.sh')).toBe(1);
        expect(byRuleInFile('SH-SAFE-001', 'eng_bad.sh')).toBe(1);
        expect(byRuleInFile('SH-EXIT-001', 'eng_bad.sh')).toBe(1);
    });

    it('produces zero findings on clean shell engineering fixture eng_good.sh', () => {
        expect(inFile('eng_good.sh')).toEqual([]);
    });

    it('flags all four PowerShell engineering anti-patterns on eng_bad.ps1', () => {
        expect(byRuleInFile('PS-DOC-001', 'eng_bad.ps1')).toBe(1);
        expect(byRuleInFile('PS-TRAP-001', 'eng_bad.ps1')).toBe(1);
        expect(byRuleInFile('PS-SEC-001', 'eng_bad.ps1')).toBe(1);
        expect(byRuleInFile('PS-SAFE-001', 'eng_bad.ps1')).toBe(1);
    });

    it('produces zero findings on clean PowerShell engineering fixture eng_good.ps1', () => {
        expect(inFile('eng_good.ps1')).toEqual([]);
    });
});
