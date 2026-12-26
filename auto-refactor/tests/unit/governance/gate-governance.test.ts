/**
 * Module: Unit Tests — Gate Architecture Governance & Archetype Scaffolding
 * File Path: tests/unit/governance/gate-governance.test.ts
 * Architecture Role: Verifies universal repository archetype inference, missing gate
 *     detection with scaffold generation, 7-dimensional gate quality audits, strict project
 *     neutrality, and live workspace dogfood compliance.
 * Dependencies & Triggers: Vitest unit suite; consumes `src/core/governance`,
 *     `src/core/governance/gate-scaffold`, `src/analyzers/gate-architecture`, and
 *     `./gate-governance-fixtures`.
 * Responsibilities:
 *     1. Verify `GateArchitectureAnalyzer` contract and archetype detection (Node, Rust, Polyglot);
 *     2. Verify `GUARD-SYS-001`, `GUARD-HOOK-001`, `GUARD-ROUTE-001`, `GUARD-HYG-001`,
 *        `GUARD-MSG-001`, `GUARD-ERR-001`, and `GUARD-ISO-001`;
 *     3. Verify scaffold generation completeness, project neutrality, and workspace dogfood audit.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` sandboxes cleaned via
 *     `afterAll` and reads repo/workspace directories strictly read-only.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import { GateArchitectureAnalyzer } from '../../../src/analyzers/gate-architecture';
import {
    auditGateArchitecture,
    generateGateScaffold,
    inspectRepoArchetype,
} from '../../../src/core/governance';
import type { GateScaffoldPayload } from '../../../src/core/governance/gate-scaffold';
import {
    cleanupGateTestDirs,
    createGateTestDir,
    seedStandardGitHooks,
} from './gate-governance-fixtures';

const AUTO_REFACTOR_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const WORKSPACE_ROOT = path.resolve(AUTO_REFACTOR_ROOT, '..');
const sandboxDirs: string[] = [];

afterAll(() => {
    cleanupGateTestDirs(sandboxDirs);
});

describe('Gate architecture governance & archetype scaffolding', () => {
    it('exposes the GateArchitectureAnalyzer contract', () => {
        const analyzer = new GateArchitectureAnalyzer();
        expect(analyzer.name).toBe('gate-architecture');
        expect(typeof analyzer.finalize).toBe('function');
    });

    it('detects Node, Rust, polyglot archetypes, and nested gate scripts', () => {
        const dir = createGateTestDir('archetype', sandboxDirs);
        fs.writeFileSync(
            path.join(dir, 'package.json'),
            JSON.stringify({ name: 'test-node', scripts: { test: 'jest' } }),
        );
        fs.writeFileSync(path.join(dir, 'pnpm-lock.yaml'), '');

        let repoContext = inspectRepoArchetype(dir);
        expect(repoContext.primaryArchetype).toBe('node');
        expect(repoContext.packageManager).toBe('pnpm');
        expect(repoContext.manifests.packageJson).toBe(true);
        expect(repoContext.scriptsAvailable).toContain('test');

        fs.writeFileSync(path.join(dir, 'Cargo.toml'), '[package]\nname = "test-rust"');
        fs.mkdirSync(path.join(dir, 'scripts', 'ps1'), { recursive: true });
        fs.mkdirSync(path.join(dir, 'scripts', 'sh'), { recursive: true });
        fs.writeFileSync(path.join(dir, 'scripts', 'ps1', 'pre-commit-gate.ps1'), '# ps1 gate');
        fs.writeFileSync(path.join(dir, 'scripts', 'sh', 'pre-commit-gate.sh'), '# sh gate');

        repoContext = inspectRepoArchetype(dir);
        expect(repoContext.primaryArchetype).toBe('polyglot');
        expect(repoContext.archetypes).toContain('node');
        expect(repoContext.archetypes).toContain('rust');
        expect(repoContext.gateScripts.files.some((f) => f.includes('pre-commit-gate.ps1'))).toBe(
            true,
        );
        expect(repoContext.gateScripts.files.some((f) => f.includes('pre-commit-gate.sh'))).toBe(
            true,
        );
    });

    it('flags missing gate systems with GUARD-SYS-001 and a full scaffold payload', () => {
        const dir = createGateTestDir('missing-sys', sandboxDirs);
        fs.writeFileSync(
            path.join(dir, 'package.json'),
            JSON.stringify({ name: 'empty-gate-project' }),
        );
        const result = auditGateArchitecture(dir);

        expect(result.passed).toBe(false);
        expect(result.issues).toHaveLength(1);
        const issue = result.issues[0];
        expect(issue.rule).toBe('GUARD-SYS-001');
        expect(issue.severity).toBe('error');
        expect(issue.actionable).toBeDefined();

        const scaffold = issue.actionable as GateScaffoldPayload;
        expect(scaffold.action).toBe('scaffold_gate_system');
        expect(scaffold.code).toBe('GUARD-SYS-001');
        expect(scaffold.safeToAutomate).toBe(true);
        expect(scaffold.suggestedStructure.hookDir).toBe('.githooks');
        expect(scaffold.suggestedStructure.hooks).toHaveLength(3);
        expect(scaffold.suggestedStructure.runnerScripts).toHaveLength(4);
        expect(scaffold.suggestedStructure.ciWorkflow).toBeDefined();
        expect(scaffold.suggestedStructure.ciWorkflow?.content.length).toBeGreaterThan(0);
    });

    it('flags missing local hooks (GUARD-HOOK-001) when only CI exists', () => {
        const dir = createGateTestDir('missing-hook', sandboxDirs);
        fs.writeFileSync(
            path.join(dir, 'package.json'),
            JSON.stringify({ name: 'ci-only-project' }),
        );
        fs.mkdirSync(path.join(dir, '.github', 'workflows'), { recursive: true });
        fs.writeFileSync(
            path.join(dir, '.github', 'workflows', 'ci.yml'),
            'name: CI\non: push\njobs:\n  test:\n    runs-on: ubuntu-latest',
        );

        const result = auditGateArchitecture(dir);
        expect(result.passed).toBe(false);
        const hookIssue = result.issues.find((issue) => issue.rule === 'GUARD-HOOK-001');
        expect(hookIssue).toBeDefined();
        expect(hookIssue?.severity).toBe('warning');
        expect((hookIssue?.actionable as GateScaffoldPayload | undefined)?.code).toBe(
            'GUARD-HOOK-001',
        );
    });

    it('flags fragile hook routing (GUARD-ROUTE-001), missing hygiene (GUARD-HYG-001), missing commit-msg (GUARD-MSG-001), and loose errors (GUARD-ERR-001)', () => {
        const routeDir = createGateTestDir('fragile-route', sandboxDirs);
        fs.mkdirSync(path.join(routeDir, '.githooks'), { recursive: true });
        fs.writeFileSync(
            path.join(routeDir, '.githooks', 'pre-commit'),
            '#!/bin/sh\npowershell.exe -File scripts/gate.ps1\n',
        );
        const routeIssue = auditGateArchitecture(routeDir).issues.find(
            (issue) => issue.rule === 'GUARD-ROUTE-001',
        );
        expect(routeIssue?.severity).toBe('error');

        const hygDir = createGateTestDir('no-hygiene', sandboxDirs);
        fs.mkdirSync(path.join(hygDir, '.githooks'), { recursive: true });
        fs.writeFileSync(
            path.join(hygDir, '.githooks', 'pre-commit'),
            '#!/usr/bin/env bash\nset -euo pipefail\necho "Running tests"\n',
        );
        const hygIssue = auditGateArchitecture(hygDir).issues.find(
            (issue) => issue.rule === 'GUARD-HYG-001',
        );
        expect(hygIssue?.severity).toBe('error');

        const msgDir = createGateTestDir('no-commit-msg', sandboxDirs);
        fs.mkdirSync(path.join(msgDir, '.githooks'), { recursive: true });
        fs.writeFileSync(
            path.join(msgDir, '.githooks', 'pre-commit'),
            '#!/usr/bin/env bash\nset -euo pipefail\nif [ ! -s "$1" ]; then exit 1; fi\n',
        );
        const msgIssue = auditGateArchitecture(msgDir).issues.find(
            (issue) => issue.rule === 'GUARD-MSG-001',
        );
        expect(msgIssue?.severity).toBe('warning');

        const errDir = createGateTestDir('loose-error', sandboxDirs);
        fs.mkdirSync(path.join(errDir, '.githooks'), { recursive: true });
        fs.mkdirSync(path.join(errDir, 'scripts'), { recursive: true });
        fs.writeFileSync(
            path.join(errDir, 'scripts', 'pre-commit-gate.sh'),
            '#!/usr/bin/env bash\necho "no strict mode"\n',
        );
        fs.writeFileSync(
            path.join(errDir, '.githooks', 'pre-commit'),
            '#!/usr/bin/env bash\nset -euo pipefail\n',
        );
        const errIssue = auditGateArchitecture(errDir).issues.find(
            (issue) => issue.rule === 'GUARD-ERR-001',
        );
        expect(errIssue?.severity).toBe('error');
    });

    it('detects CI/hook non-isomorphism and missing CI via GUARD-ISO-001', () => {
        const dir = createGateTestDir('non-isomorphic', sandboxDirs);
        seedStandardGitHooks(dir);
        fs.mkdirSync(path.join(dir, '.github', 'workflows'), { recursive: true });
        fs.writeFileSync(
            path.join(dir, '.github', 'workflows', 'ci.yml'),
            'name: CI\njobs:\n  lint:\n    run: npm run lint\n  test:\n    run: npm test',
        );

        const isoIssue = auditGateArchitecture(dir).issues.find(
            (issue) => issue.rule === 'GUARD-ISO-001',
        );
        expect(isoIssue?.severity).toBe('warning');

        const dirNoCi = createGateTestDir('hooks-no-ci', sandboxDirs);
        seedStandardGitHooks(dirNoCi);
        const isoNoCi = auditGateArchitecture(dirNoCi).issues.find(
            (issue) => issue.rule === 'GUARD-ISO-001',
        );
        expect(isoNoCi?.severity).toBe('warning');
        expect((isoNoCi?.actionable as GateScaffoldPayload | undefined)?.code).toBe(
            'GUARD-ISO-001',
        );
    });

    it('generates valid archetype-specific scaffold templates for Rust', () => {
        const dir = createGateTestDir('scaffold-gen', sandboxDirs);
        fs.writeFileSync(path.join(dir, 'Cargo.toml'), '[package]\nname = "rust-app"');
        const scaffold = generateGateScaffold(inspectRepoArchetype(dir));

        expect(scaffold.archetype).toBe('rust');
        expect(scaffold.suggestedStructure.hooks.some((hook) => hook.name === 'pre-commit')).toBe(
            true,
        );
        expect(scaffold.suggestedStructure.hooks.some((hook) => hook.name === 'commit-msg')).toBe(
            true,
        );
        expect(scaffold.suggestedStructure.hooks.some((hook) => hook.name === 'pre-push')).toBe(
            true,
        );
        const prePush = scaffold.suggestedStructure.runnerScripts.find((script) =>
            script.filePath.includes('pre-push'),
        );
        expect(prePush?.content.includes('cargo test --workspace')).toBe(true);
    });

    it('enforces strict project neutrality and clean workspace dogfood audit', () => {
        const sourceFiles = [
            path.join(AUTO_REFACTOR_ROOT, 'src', 'core', 'governance', 'repo-archetype.ts'),
            path.join(AUTO_REFACTOR_ROOT, 'src', 'core', 'governance', 'gate-scaffold.ts'),
            path.join(AUTO_REFACTOR_ROOT, 'src', 'core', 'governance', 'gate-governance.ts'),
            path.join(AUTO_REFACTOR_ROOT, 'src', 'analyzers', 'gate-architecture.ts'),
        ];
        const forbiddenPattern = /\b(?:workspace-timing|WebGames)\b/;
        for (const file of sourceFiles) {
            expect(forbiddenPattern.exec(fs.readFileSync(file, 'utf8'))).toBeNull();
        }

        const result = auditGateArchitecture(WORKSPACE_ROOT);
        expect(result.metrics.hasLocalGates).toBe(true);
        expect(result.metrics.hasCiPipelines).toBe(true);
        const criticalSysIssue = result.issues.find(
            (issue) => issue.rule === 'GUARD-SYS-001' || issue.rule === 'GUARD-HOOK-001',
        );
        expect(criticalSysIssue).toBeUndefined();
    });
});
