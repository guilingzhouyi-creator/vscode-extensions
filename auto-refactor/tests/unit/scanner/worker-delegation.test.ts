/**
 * Module: Unit Test — Worker Isolate Buffer Decoding & Shared Runner Parity
 * File Path: tests/unit/scanner/worker-delegation.test.ts
 * Architecture Role: Verifies worker isolate task buffer decoding and end-to-end
 *   worker-thread parity against in-process execution via shared `runFileAnalyzers`.
 * Dependencies & Triggers: Consumes vitest, src/core/worker, and src/core/analyzer.
 * Responsibilities: Assert UTF-8 buffer decoding and identical issue output between
 *   `workers: 1` and `workers: 2` scans on temporary TypeScript fixtures.
 * Exit Semantics & Design Rationale: Deterministic temporary fixture test; cleans up
 *   temp directories unconditionally in `finally`.
 */
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { describe, expect, it } from 'vitest';
import { decodeTaskContents } from '../../../src/core/worker';
import { Scanner } from '../../../dist/core/analyzer';
import { resolveConfig } from '../../../dist/core/config/config';

describe('worker isolate delegation and task buffer decoding', () => {
    it('decodes UTF-8 Uint8Array buffers and leaves missing buffers undefined', () => {
        const bytes = new TextEncoder().encode('const value = 42;\n');
        const decoded = decodeTaskContents([
            { file: 'a.ts', buf: bytes },
            { file: 'b.ts', absPath: '/tmp/b.ts' },
        ]);
        expect(decoded).toEqual(['const value = 42;\n', undefined]);
    });

    it('produces identical issues across in-process and worker-thread execution', async () => {
        const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-worker-delegation-'));
        try {
            fs.writeFileSync(
                path.join(tmpDir, 'sample.ts'),
                'export function compute(x: number): number {\n    return x * 42 + 99;\n}\n',
                'utf8',
            );
            const runScan = async (workers: number) => {
                const cfg = resolveConfig(tmpDir);
                cfg.root = tmpDir;
                cfg.baseDir = tmpDir;
                cfg.include = ['**/*.ts'];
                cfg.workers = workers;
                cfg.cache = { enabled: false };
                cfg.logLevel = 'silent';
                const report = await new Scanner(cfg).scan();
                return report.issues.map((i) => `${i.analyzer}:${i.rule}:${i.location.start.line}`);
            };
            const inProc = await runScan(1);
            const threaded = await runScan(2);
            expect(threaded).toEqual(inProc);
        } finally {
            fs.rmSync(tmpDir, { recursive: true, force: true });
        }
    });
});
