/**
 * Module: Unit Test — Role-Aware Literal Deduplication
 * File Path: tests/unit/analyzers/role-aware-deduplication.test.ts
 * Architecture Role: Contract lock ensuring that duplicate literal detection adaptively
 *   relaxes for test suites and configuration/data tables while remaining strictly enforced.
 * Dependencies & Triggers: Consumes vitest and dist/api (`scan`); executed via `vitest run`
 *   or `test-parallel` filter `validate-role-aware-deduplication`.
 * Responsibilities: Exercise positive and negative fixtures for role-aware deduplication
 *   across business modules, test suites, and configuration tables.
 * Exit Semantics & Design Rationale: Uses an isolated `os.tmpdir()` workspace cleaned up
 *   unconditionally in `afterAll` with path-jail validation.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

const BIZ_FIXTURE = [
    'export function handle(action: string): string {',
    "  if (action === 'foo') return 'foo';",
    "  if (action === 'bar') return 'foo';",
    "  return 'foo';",
    '}',
].join('\n');

const TEST_FIXTURE = [
    'export function testBiz(): void {',
    "  const a = 'foo';",
    "  const b = 'foo';",
    "  const c = 'foo';",
    "  const d = 'foo';",
    "  const e = 'foo';",
    "  const f = 'foo';",
    '}',
].join('\n');

const CONFIG_FIXTURE = [
    'export const ITEMS = [',
    "  { id: 'item_1', type: 'weapon' },",
    "  { id: 'item_2', type: 'weapon' },",
    "  { id: 'item_3', type: 'armor' },",
    "  { id: 'item_4', type: 'armor' },",
    '];',
].join('\n');

/**
 * Create an isolated temporary sandbox seeded with role-distinct fixtures.
 *
 * @returns Absolute sandbox root path inside `os.tmpdir()`.
 */
function createRoleFixtureSandbox(): string {
    const root = fs.mkdtempSync(path.join(SANDBOX_BASE, 'ar-role-dedup-'));
    createdSandboxes.push(root);

    fs.mkdirSync(path.join(root, 'src'), { recursive: true });
    fs.mkdirSync(path.join(root, 'test'), { recursive: true });
    fs.mkdirSync(path.join(root, 'config'), { recursive: true });

    fs.writeFileSync(path.join(root, 'src', 'biz.ts'), BIZ_FIXTURE, 'utf8');
    fs.writeFileSync(path.join(root, 'test', 'biz.test.ts'), TEST_FIXTURE, 'utf8');
    fs.writeFileSync(path.join(root, 'config', 'items.ts'), CONFIG_FIXTURE, 'utf8');

    return root;
}

afterAll(() => {
    for (const dir of createdSandboxes) {
        if (!fs.existsSync(dir)) {
            continue;
        }
        const resolved = fs.realpathSync(dir);
        if (!resolved.startsWith(`${SANDBOX_BASE}${path.sep}`)) {
            continue;
        }
        try {
            fs.rmSync(resolved, { recursive: true, force: true });
        } catch {
            // Best-effort cleanup for transient Windows file handles.
        }
    }
});

describe('Role-Aware Literal Deduplication', () => {
    it('enforces duplicate-literal in business code while exempting tests and config tables', async () => {
        const root = createRoleFixtureSandbox();
        const report = await scan({
            root,
            logLevel: 'silent',
            cache: false,
        });

        const dupIssues = report.issues.filter((issue) => issue.rule === 'duplicate-literal');
        const bizDups = dupIssues.filter((issue) => issue.location.file.includes('biz.ts'));
        const testDups = dupIssues.filter((issue) => issue.location.file.includes('biz.test.ts'));
        const configDups = dupIssues.filter((issue) => issue.location.file.includes('items.ts'));

        expect(bizDups.length).toBeGreaterThanOrEqual(1);
        expect(testDups).toHaveLength(0);
        expect(configDups).toHaveLength(0);
    });
});
