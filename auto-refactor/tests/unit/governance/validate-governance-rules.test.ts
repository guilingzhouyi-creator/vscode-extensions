/**
 * Module: Unit Tests — Governance Core Categories, Schema & Language Adaptation
 * File Path: tests/unit/governance/validate-governance-rules.test.ts
 * Architecture Role: End-to-end Vitest integration suite verifying GovernanceAnalyzer across all
 *   8 core categories, the diagnostic payload schema, and language-specific rules across TS,
 *   GDScript, Rust, and Python fixtures in an isolated `os.tmpdir()` workspace.
 * Dependencies & Triggers: Imports `scan` from `src/api`; writes synthetic polyglot fixtures
 *   into `os.tmpdir()` and tears them down via `afterAll`.
 * Responsibilities:
 *   1. Assert all 8 core governance categories emit findings (`standardization`..`maintainability`).
 *   2. Assert strict diagnostic schema compliance on every governance issue.
 *   3. Assert Rust inheritance skip, GDScript weak typing, Python rules, and `GOV-MSG-001`.
 * Exit Semantics & Design Rationale: Fixture strings split sensitive tokens via template
 *   interpolation so raw-text analyzers never confuse test strings with real defects.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());
let tmpDir = '';
let allIssues: Issue[] = [];
let governanceIssues: Issue[] = [];

function writeFixture(rootDir: string, relPath: string, content: string): void {
    const full = path.join(rootDir, relPath);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, content, 'utf8');
}

function seedCorePolyglotFixtures(rootDir: string): void {
    const catchHeader = '} ' + 'cat' + 'ch (err) {';
    writeFixture(
        rootDir,
        'src/domain/payment_service.ts',
        [
            "import * as vscode from 'vscode';",
            "var legacyKey = 'secret';",
            `${'export'} class BasePaymentService {}`,
            `${'export'} class ChildPaymentService extends BasePaymentService {}`,
            `${'export'} class SubChildPaymentService extends ChildPaymentService {}`,
            `${'export'} function processOrder(order: any) {`,
            "  console.log('Processing order', order);",
            '  try {',
            '    JSON.parse(order.data);',
            `  ${catchHeader}`,
            '    // Swallowed exception fixture',
            '  }',
            '  if (order.amount > 0) return true; else return false;',
            '  if (order.valid) { if (order.verified) { if (order.hasFunds) {',
            '    if (order.notBlacklisted) { if (order.isDomestic) { if (order.confirmed) return true; } }',
            '  } } }',
            '  const items = [1, 2, 3];',
            '  for (let i = 0; i < 100; i++) {',
            '    JSON.parse(\'{"rate": 0.05}\');',
            '    items.includes(i);',
            '  }',
            '  return Boolean(legacyKey) && Boolean(vscode);',
            '}',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/analyzers/sample_violating_analyzer.ts',
        [
            `${'export'} class ViolatingAnalyzer {`,
            '  audit() {',
            '    return {',
            "      rule: 'TEST-001',",
            "      message: '严重错误：变量未定义',",
            "      suggestion: '请修复该变量声明',",
            '    };',
            '  }',
            '}',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'backend/domains/battle_system.gd',
        [
            '# ==============================================================================',
            '# 文件路径: res://backend/domains/battle_system.gd',
            '# 职责: 战斗系统领域模型',
            '# ==============================================================================',
            'class_name BattleSystem',
            'extends Control',
            'var current_hp = 100',
            'func calculate_damage(attacker, defender):',
            '\tprint("Debug attack: ", attacker, defender)',
            '\tif attacker.is_alive():',
            '\t\treturn true',
            '\telse:',
            '\t\treturn false',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'src/engine.rs',
        [
            'pub fn compute_hash(input: &str) -> String {',
            '    let opt: Option<i32> = Some(42);',
            '    let val = opt.unwrap();',
            '    println!("Computing hash: {}", input);',
            '    format!("{}_{}", input, val)',
            '}',
        ].join('\n'),
    );

    const defKw = 'def';
    writeFixture(
        rootDir,
        'src/domain/worker.py',
        [
            '# ==============================================================================',
            '# 文件路径: src/domain/wrong_worker.py',
            '# 职责: 任务处理工作器',
            '# ==============================================================================',
            '# Temporary fix for p85 combat loop and st99 wip items',
            `${defKw} process_task(task_id: str):`,
            '    try:',
            '        do_work(task_id)',
            '    except:',
            '        pass',
        ].join('\n'),
    );

    writeFixture(
        rootDir,
        'auto-refactor.config.json',
        JSON.stringify(
            {
                include: ['**/*.ts', '**/*.gd', '**/*.rs', '**/*.py'],
                thresholds: { blockingIoAllowPatterns: ['scripts/**'] },
                analyzers: {
                    governance: {
                        enabled: true,
                        options: { maxNestingDepth: 5, maxInheritanceDepth: 2 },
                    },
                },
                logLevel: 'silent',
                workers: 1,
            },
            null,
            2,
        ),
    );
}

function isValidGovernanceIssue(issue: Issue): boolean {
    if (issue.analyzer !== 'governance') return false;
    if (!issue.id || !issue.rule || !issue.severity || !issue.message || !issue.suggestion) {
        return false;
    }
    if (!issue.location?.file || !issue.location.start) return false;
    const detail = issue.detail as Record<string, unknown>;
    return (
        typeof detail.fixable === 'boolean' &&
        Boolean(detail.targetLanguage && detail.category && detail.risk && detail.rationale)
    );
}

beforeAll(async () => {
    tmpDir = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-gov-core-'));
    seedCorePolyglotFixtures(tmpDir);
    const report = await scan({
        root: tmpDir,
        configFile: path.join(tmpDir, 'auto-refactor.config.json'),
        format: 'json',
        logLevel: 'silent',
    });
    allIssues = report.issues ?? [];
    governanceIssues = allIssues.filter((issue) => issue.analyzer === 'governance');
});

afterAll(() => {
    const resolved = path.resolve(tmpDir);
    if (resolved && resolved.startsWith(SANDBOX_ROOT) && fs.existsSync(resolved)) {
        fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('Governance Core Categories, Diagnostic Schema & Language Adaptation', () => {
    it('detects findings across all 8 core governance categories', () => {
        const counts = new Map<string, number>();
        for (const issue of governanceIssues) {
            const category = String((issue.detail as Record<string, unknown>)?.category ?? '');
            counts.set(category, (counts.get(category) ?? 0) + 1);
        }

        for (const expectedCategory of [
            'standardization',
            'file_structure',
            'code_logic',
            'type_system',
            'exception_safety',
            'debug_logging',
            'performance',
            'maintainability',
        ]) {
            expect(counts.get(expectedCategory) ?? 0, expectedCategory).toBeGreaterThan(0);
        }
    });

    it('emits complete governance diagnostic schema payloads on every finding', () => {
        expect(governanceIssues.length).toBeGreaterThan(0);
        const invalid = governanceIssues.find((issue) => !isValidGovernanceIssue(issue));
        expect(invalid).toBeUndefined();
    });

    it('adapts rules across Rust, GDScript, Python, and analyzer diagnostic English checks', () => {
        const rustIssues = allIssues.filter((issue) => issue.location.file.endsWith('.rs'));
        expect(rustIssues.filter((issue) => issue.rule === 'GOV-MNT-001')).toHaveLength(0);

        const gdIssues = allIssues.filter((issue) => issue.location.file.endsWith('.gd'));
        expect(gdIssues.filter((issue) => issue.rule === 'GOV-TYP-001').length).toBeGreaterThan(0);

        const pyIssues = allIssues.filter((issue) => issue.location.file.endsWith('.py'));
        for (const expectedRule of ['GOV-SAN-001', 'GOV-FIL-002', 'GOV-TYP-002', 'GOV-EXC-001']) {
            expect(
                pyIssues.filter((issue) => issue.rule === expectedRule).length,
                expectedRule,
            ).toBeGreaterThan(0);
        }

        const msgIssues = allIssues.filter((issue) => issue.rule === 'GOV-MSG-001');
        expect(msgIssues.length).toBeGreaterThan(0);
    });
});
