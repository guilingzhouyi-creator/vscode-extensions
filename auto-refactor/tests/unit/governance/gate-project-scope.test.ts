/**
 * Module: Unit Tests — Gate Project Scope & Topology Adaptive Rules
 * File Path: tests/unit/governance/gate-project-scope.test.ts
 * Architecture Role: Verifies workspace topology detection, single-project auto-muting for
 *     GUARD-MSG-003, monorepo enforcement, dual-platform gate pairing (GUARD-PAIR-001),
 *     and Bash condition syntax validation (SH-COND-001).
 * Dependencies & Triggers: Vitest unit suite; consumes `src/core/governance/repo-archetype`,
 *     `src/core/governance/gate-governance`, and `src/analyzers/shell-lint`.
 * Responsibilities:
 *     1. Verify `detectRepoTopology` across Single-Project, Directory Cluster, and Workspaces;
 *     2. Verify `GUARD-MSG-003` auto-mutes in Single-Project and strictly triggers in Monorepos;
 *     3. Verify `GUARD-MSG-003` passes when `[Project]` header check is wired;
 *     4. Verify `GUARD-PAIR-001` flags missing `.sh` or `.ps1` counterparts;
 *     5. Verify `SH-COND-001` detects regex, logical AND, and `==` inside single brackets.
 * Exit Semantics & Design Rationale: Isolated `os.tmpdir()` sandboxes cleaned via path-jailed
 *     `afterAll` removal.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { ShellLintAnalyzer } from '../../../src/analyzers/shell-lint';
import { auditGateArchitecture } from '../../../src/core/governance/gate-governance';
import { detectRepoTopology } from '../../../src/core/governance/repo-archetype';
import type { AnalyzerContext } from '../../../src/core/types';

const sandboxDirs: string[] = [];

function createSandboxDir(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), `gate-scope-${prefix}-`));
    sandboxDirs.push(dir);
    return dir;
}

function writeGateScaffold(rootDir: string, commitMsgContent: string): void {
    const hooksDir = path.join(rootDir, '.githooks');
    fs.mkdirSync(hooksDir, { recursive: true });
    fs.writeFileSync(path.join(hooksDir, 'commit-msg'), commitMsgContent);
    fs.writeFileSync(
        path.join(hooksDir, 'pre-commit'),
        '#!/bin/bash\nset -euo pipefail\n# zero-byte check\n0-byte\nvalidate-staged-slice\n',
    );
    fs.writeFileSync(path.join(hooksDir, 'pre-push'), '#!/bin/bash\nset -euo pipefail\nnpm test\n');
    const ciDir = path.join(rootDir, '.github', 'workflows');
    fs.mkdirSync(ciDir, { recursive: true });
    fs.writeFileSync(
        path.join(ciDir, 'ci.yml'),
        'name: CI\non: push\njobs:\n  test:\n    steps:\n',
    );
}

afterAll(() => {
    const scratchRoot = path.resolve(os.tmpdir());
    for (const dir of sandboxDirs) {
        const resolved = path.resolve(dir);
        if (resolved.startsWith(scratchRoot)) {
            fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    }
});

describe('Workspace topology sniffer & adaptive gate governance', () => {
    it('classifies single-root project as non-monorepo', () => {
        const sandboxDir = createSandboxDir('single-proj');
        fs.writeFileSync(
            path.join(sandboxDir, 'package.json'),
            JSON.stringify({ name: 'my-standalone-app', version: '1.0.0' }, null, 2),
        );

        const topology = detectRepoTopology(sandboxDir);
        expect(topology.isMonorepo).toBe(false);
        expect(topology.monorepoType).toBe('none');
        expect(topology.projectCount).toBe(1);
        expect(topology.primaryProjectName).toBe(path.basename(sandboxDir));
    });

    it('classifies directory cluster monorepo accurately', () => {
        const sandboxDir = createSandboxDir('cluster-monorepo');
        const sub1 = path.join(sandboxDir, 'backend-service');
        const sub2 = path.join(sandboxDir, 'frontend-app');
        fs.mkdirSync(sub1, { recursive: true });
        fs.mkdirSync(sub2, { recursive: true });
        fs.writeFileSync(
            path.join(sub1, 'package.json'),
            JSON.stringify({ name: 'backend', version: '1.0.0' }),
        );
        fs.writeFileSync(
            path.join(sub2, 'Cargo.toml'),
            '[package]\nname = "frontend"\nversion = "0.1.0"\n',
        );

        const topology = detectRepoTopology(sandboxDir);
        expect(topology.isMonorepo).toBe(true);
        expect(topology.monorepoType).toBe('directory-cluster');
        expect(topology.projectCount).toBe(2);
        expect(topology.subprojects).toHaveLength(2);
    });

    it('classifies explicit npm workspace manifest accurately', () => {
        const sandboxDir = createSandboxDir('explicit-workspace');
        fs.writeFileSync(
            path.join(sandboxDir, 'package.json'),
            JSON.stringify({ name: 'mono-root', workspaces: ['packages/*'] }, null, 2),
        );
        const pkgDir = path.join(sandboxDir, 'packages', 'core');
        fs.mkdirSync(pkgDir, { recursive: true });
        fs.writeFileSync(
            path.join(pkgDir, 'package.json'),
            JSON.stringify({ name: '@mono/core', version: '1.0.0' }),
        );

        const topology = detectRepoTopology(sandboxDir);
        expect(topology.isMonorepo).toBe(true);
        expect(topology.monorepoType).toBe('npm-workspaces');
        expect(topology.detectionSource).toBe('explicit-manifest');
    });

    it('auto-mutes GUARD-MSG-003 on a single-project repository', () => {
        const sandboxDir = createSandboxDir('single-mute');
        fs.writeFileSync(
            path.join(sandboxDir, 'package.json'),
            JSON.stringify({ name: 'solo-app', version: '1.0.0' }),
        );
        writeGateScaffold(sandboxDir, '#!/bin/bash\n# Standard commit-msg\nfeat|fix|refactor\n');

        const auditOutcome = auditGateArchitecture(sandboxDir);
        const msg003Issue = auditOutcome.issues.find((issue) => issue.rule === 'GUARD-MSG-003');
        expect(msg003Issue).toBeUndefined();
    });

    it('triggers GUARD-MSG-003 on a monorepo lacking [Project] commit gate', () => {
        const sandboxDir = createSandboxDir('monorepo-violation');
        const sub1 = path.join(sandboxDir, 'app1');
        const sub2 = path.join(sandboxDir, 'app2');
        fs.mkdirSync(sub1, { recursive: true });
        fs.mkdirSync(sub2, { recursive: true });
        fs.writeFileSync(path.join(sub1, 'package.json'), JSON.stringify({ name: 'app1' }));
        fs.writeFileSync(path.join(sub2, 'package.json'), JSON.stringify({ name: 'app2' }));
        writeGateScaffold(
            sandboxDir,
            '#!/bin/bash\n# Conventional commit only, no project header check\nfeat|fix|refactor\n',
        );

        const auditOutcome = auditGateArchitecture(sandboxDir);
        const msg003Issue = auditOutcome.issues.find((issue) => issue.rule === 'GUARD-MSG-003');
        expect(msg003Issue).toBeDefined();
        expect(msg003Issue?.severity).toBe('error');
        expect(msg003Issue?.detail.action).toBe('add_project_scope_gate');
        expect(msg003Issue?.detail.detectedSubprojects).toEqual(['app1', 'app2']);
    });

    it('passes GUARD-MSG-003 on a compliant monorepo with [Project] check', () => {
        const sandboxDir = createSandboxDir('monorepo-pass');
        const sub1 = path.join(sandboxDir, 'service-a');
        const sub2 = path.join(sandboxDir, 'service-b');
        fs.mkdirSync(sub1, { recursive: true });
        fs.mkdirSync(sub2, { recursive: true });
        fs.writeFileSync(path.join(sub1, 'package.json'), JSON.stringify({ name: 'service-a' }));
        fs.writeFileSync(path.join(sub2, 'package.json'), JSON.stringify({ name: 'service-b' }));
        writeGateScaffold(
            sandboxDir,
            '#!/bin/bash\nfeat|fix|refactor\n# Verify [Project / 项目归属]\nFOUND_PROJECT_HEADER=true\n',
        );

        const auditOutcome = auditGateArchitecture(sandboxDir);
        const msg003Issue = auditOutcome.issues.find((issue) => issue.rule === 'GUARD-MSG-003');
        expect(msg003Issue).toBeUndefined();
    });

    it('flags missing dual-platform gate pairing via GUARD-PAIR-001', () => {
        const sandboxDir = createSandboxDir('dual-pair');
        const shDir = path.join(sandboxDir, 'scripts', 'sh');
        const ps1Dir = path.join(sandboxDir, 'scripts', 'ps1');
        fs.mkdirSync(shDir, { recursive: true });
        fs.mkdirSync(ps1Dir, { recursive: true });

        fs.writeFileSync(
            path.join(shDir, 'pre-commit-gate.sh'),
            '#!/bin/bash\nset -euo pipefail\n',
        );
        fs.writeFileSync(path.join(ps1Dir, 'commit-msg-gate.ps1'), '# PowerShell\n');
        fs.writeFileSync(path.join(shDir, 'commit-msg-gate.sh'), '#!/bin/bash\n');

        const hooksDir = path.join(sandboxDir, '.githooks');
        fs.mkdirSync(hooksDir, { recursive: true });
        fs.writeFileSync(path.join(hooksDir, 'pre-commit'), '#!/bin/bash\n0-byte\n');
        const ciDir = path.join(sandboxDir, '.github', 'workflows');
        fs.mkdirSync(ciDir, { recursive: true });
        fs.writeFileSync(path.join(ciDir, 'ci.yml'), 'name: CI\n');

        const auditOutcome = auditGateArchitecture(sandboxDir);
        const pairIssues = auditOutcome.issues.filter((issue) => issue.rule === 'GUARD-PAIR-001');
        expect(pairIssues.length).toBeGreaterThanOrEqual(1);
        expect(pairIssues.some((issue) => issue.location.file.includes('pre-commit-gate'))).toBe(
            true,
        );
    });

    it('catches invalid Bash single-bracket condition syntax via SH-COND-001', () => {
        const analyzer = new ShellLintAnalyzer();
        const invalidScript = [
            '#!/bin/bash',
            'set -euo pipefail',
            'if [ "$name" =~ ^[a-z]+$ ]; then',
            '    echo "regex"',
            'fi',
            'if [ "$a" = "1" && "$b" = "2" ]; then',
            '    echo "and"',
            'fi',
            'if [ "$mode" == "production" ]; then',
            '    echo "prod"',
            'fi',
            '',
        ].join('\n');

        const ctx = {
            filePath: 'scripts/sh/test-conditions.sh',
            content: invalidScript,
        } as unknown as AnalyzerContext;
        const issues = analyzer.analyze(undefined, ctx);

        const condIssues = issues.filter((issue) => issue.rule === 'SH-COND-001');
        expect(condIssues).toHaveLength(3);

        const regexIssue = condIssues.find((issue) => issue.message.includes('Regex'));
        expect(regexIssue).toBeDefined();
        expect(regexIssue?.severity).toBe('error');

        const logicIssue = condIssues.find((issue) => issue.message.includes('Logical'));
        expect(logicIssue).toBeDefined();
        expect(logicIssue?.severity).toBe('error');

        const eqIssue = condIssues.find((issue) => issue.message.includes('Equality'));
        expect(eqIssue).toBeDefined();
        expect(eqIssue?.severity).toBe('warning');
    });
});
