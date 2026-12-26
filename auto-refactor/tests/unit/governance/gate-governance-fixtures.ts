/**
 * Module: Unit Test Fixtures — Gate Architecture Governance Sandboxes
 * File Path: tests/unit/governance/gate-governance-fixtures.ts
 * Architecture Role: Provides isolated temporary repository fixtures and path-jailed cleanup
 *     for `tests/unit/governance/gate-governance.test.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `os`, and `path`; imported by
 *     `tests/unit/governance/gate-governance.test.ts`.
 * Responsibilities: Create and track `os.tmpdir()` sandboxes, seed standard hook/CI skeletons,
 *     and clean up tracked directories safely after tests complete.
 * Exit Semantics & Design Rationale: Path-jailed `rmSync` restricted to `os.tmpdir()`
 *     guarantees zero side effects outside temporary test directories.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

/**
 * Create a tracked temporary directory under `os.tmpdir()` for gate governance tests.
 *
 * @param prefix - Descriptive sandbox name prefix.
 * @param registry - Mutable list collecting created directories for `afterAll` cleanup.
 * @returns Absolute path to the newly created directory.
 */
export function createGateTestDir(prefix: string, registry: string[]): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), `gate-test-${prefix}-`));
    registry.push(dir);
    return dir;
}

/**
 * Clean up all temporary directories registered during a test suite run.
 *
 * @param registry - List of temporary directories created under `os.tmpdir()`.
 * @returns Nothing.
 */
export function cleanupGateTestDirs(registry: readonly string[]): void {
    const scratchRoot = path.resolve(os.tmpdir());
    for (const dir of registry) {
        const resolved = path.resolve(dir);
        if (resolved.startsWith(scratchRoot)) {
            fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    }
}

/**
 * Write standard `.githooks/{pre-commit,commit-msg,pre-push}` files into `rootDir`.
 *
 * @param rootDir - Temporary test repository root.
 * @returns Nothing.
 */
export function seedStandardGitHooks(rootDir: string): void {
    const hooksDir = path.join(rootDir, '.githooks');
    fs.mkdirSync(hooksDir, { recursive: true });
    fs.writeFileSync(
        path.join(hooksDir, 'pre-commit'),
        '#!/usr/bin/env bash\nset -euo pipefail\nif [ ! -s "$1" ]; then exit 1; fi\n',
    );
    fs.writeFileSync(
        path.join(hooksDir, 'commit-msg'),
        '#!/usr/bin/env bash\nset -euo pipefail\n# feat: test\n',
    );
    fs.writeFileSync(
        path.join(hooksDir, 'pre-push'),
        '#!/usr/bin/env bash\nset -euo pipefail\nnpm test\n',
    );
}
