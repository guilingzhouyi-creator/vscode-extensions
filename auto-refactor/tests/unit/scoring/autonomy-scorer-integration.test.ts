/**
 * Module: Unit Tests — Autonomy Scorer Supply Chain & End-to-End Scan Integration
 * File Path: tests/unit/scoring/autonomy-scorer-integration.test.ts
 * Architecture Role: Verifies supply-chain lockfile transitive density, credible interval
 *     uncertainty under low-sample critical paths, and live scan() autonomy reporting.
 * Dependencies & Triggers: Consumes vitest, node fs/os/path/module, dist/api scan(),
 *     resolveConfig, and evaluateProjectAutonomy; runs via Vitest unit runs.
 * Responsibilities: Assert npm lockfile parsing penalties, critical-path external crypto
 *     exposure, and full pipeline scan() integration returning L5_INDEPENDENT telemetry.
 * Exit Semantics & Design Rationale: Uses isolated os.tmpdir() workspaces cleaned in finally
 *     blocks and invokes dist/api scan() via createRequire to bypass SSR native issues.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import { resolveConfig } from '../../../src/core/config/config';
import { evaluateProjectAutonomy } from '../../../src/core/scoring/autonomy-scorer';
import type { FileMetric } from '../../../src/core/types';

const cjsRequire = createRequire(import.meta.url);
const distApi = cjsRequire('../../../dist/api') as typeof import('../../../src/api');
const SANDBOX_PARENT_DIR = fs.realpathSync(os.tmpdir());

function createSandboxDir(prefix: string): string {
    return fs.mkdtempSync(path.join(SANDBOX_PARENT_DIR, prefix));
}

function removeSandboxDir(dirPath: string): void {
    const resolved = path.resolve(dirPath);
    if (!resolved.startsWith(SANDBOX_PARENT_DIR + path.sep)) return;
    fs.rmSync(resolved, { recursive: true, force: true });
}

describe('Autonomy Scorer — Supply Chain & Credible Intervals', () => {
    it('flags dense transitive npm lockfiles and external SDK exposure on critical auth paths', () => {
        const sandbox = createSandboxDir('ar-autonomy-supply-');
        try {
            fs.writeFileSync(
                path.join(sandbox, 'package.json'),
                JSON.stringify({ name: 'tiny-crypto', dependencies: { crypto: '^1.0.0' } }),
            );
            const packages: Record<string, { version: string }> = { '': { version: '1.0.0' } };
            for (let idx = 0; idx < 80; idx++) {
                packages[`node_modules/pkg-${idx}`] = { version: '1.0.0' };
            }
            fs.writeFileSync(
                path.join(sandbox, 'package-lock.json'),
                JSON.stringify({ name: 'tiny-crypto', lockfileVersion: 2, packages }),
            );

            const authContent = [
                "import cryptoLib from 'crypto-js';",
                'export function sign(msg: string) { return cryptoLib.SHA256(msg); }',
            ].join('\n');
            const metrics: FileMetric[] = [
                {
                    file: 'src/crypto/auth_token.ts',
                    lines: 4,
                    nonBlankLines: 4,
                    functions: 1,
                    maxNestingDepth: 1,
                    topLevelDeclarations: 1,
                    exportedSymbols: 1,
                },
            ];
            const contents = new Map<string, string>([['src/crypto/auth_token.ts', authContent]]);
            const config = resolveConfig({ root: sandbox });
            const evaluation = evaluateProjectAutonomy(metrics, [], config, contents);

            expect(evaluation.supplyChain.hasLockfile).toBe(true);
            expect(evaluation.supplyChain.lockfileType).toBe('npm');
            expect(evaluation.supplyChain.transitiveDependencies).toBeGreaterThanOrEqual(70);
            expect(evaluation.dimensions.supplyChainResilience).toBeLessThan(95);
            expect(evaluation.confidence.isLowConfidence).toBe(true);
            expect(evaluation.stats.criticalPathFiles).toBe(1);
            expect(evaluation.dimensions.criticalPathAutonomy).toBe(0);
        } finally {
            removeSandboxDir(sandbox);
        }
    });
});

describe('Autonomy Scorer — End-to-End Scan Integration', () => {
    it('computes L5_INDEPENDENT autonomy metrics inside live scan() report', async () => {
        const sandbox = createSandboxDir('ar-autonomy-e2e-');
        try {
            fs.mkdirSync(path.join(sandbox, 'src'), { recursive: true });
            fs.writeFileSync(
                path.join(sandbox, 'package.json'),
                JSON.stringify({
                    name: 'integration-project',
                    dependencies: { chalk: '^5.0.0' },
                }),
            );
            fs.writeFileSync(
                path.join(sandbox, 'src', 'calc.js'),
                'export function add(a, b) {\n    return a + b;\n}\n',
            );
            fs.writeFileSync(
                path.join(sandbox, 'src', 'index.js'),
                [
                    "import { add } from './calc.js';",
                    'export function run() {',
                    '    return add(10, 20);',
                    '}',
                ].join('\n'),
            );

            const report = await distApi.scan({
                root: sandbox,
                include: ['src/**/*.js'],
                cache: false,
                daemon: 'off',
                workers: 1,
                logLevel: 'silent',
            });

            expect(report.autonomy).toBeDefined();
            const autonomy = report.autonomy!;
            expect(autonomy.compositeAutonomyIndex).toBeGreaterThanOrEqual(85);
            expect(autonomy.grade).toBe('L5_INDEPENDENT');
            expect(autonomy.dimensions.effectiveLocAutonomy).toBeGreaterThanOrEqual(95);
            expect(autonomy.dimensions.supplyChainResilience).toBeGreaterThanOrEqual(70);
            expect(autonomy.confidence).toBeDefined();
        } finally {
            removeSandboxDir(sandbox);
        }
    });
});
