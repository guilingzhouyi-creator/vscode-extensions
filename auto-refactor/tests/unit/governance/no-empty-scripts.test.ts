/**
 * Module: Unit Tests — Zero Empty Files & Vacuous Trampoline Governance
 * File Path: tests/unit/governance/no-empty-scripts.test.ts
 * Architecture Role: Verifies detection of zero-byte files, whitespace-only files, ignored
 *     directories, binary/oversized exclusions, `ARCH-ABS-001` vacuous forwarding trampolines,
 *     and audits the real workspace tree cleanly in an isolated test block.
 * Dependencies & Triggers: Vitest unit suite; consumes `./no-empty-scripts-helper` and Node `fs`/`path`.
 * Responsibilities:
 *     1. Exercise physical 0-byte, whitespace-only, binary, and >64 KiB edge cases synthetically;
 *     2. Exercise `ARCH-ABS-001` single-target trampoline detection and exemptions synthetically;
 *     3. Verify `IGNORED_DIRECTORY_NAMES` skipping in sandboxed filesystem trees;
 *     4. Audit the active workspace root for zero empty or vacuous files without weak assertions.
 * Exit Semantics & Design Rationale: Separates deterministic sandbox tests from real-workspace
 *     scanning so pre-existing untracked workspace artifacts are observed accurately.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';
import {
    MAX_CHECK_FILE_SIZE_BYTES,
    cleanupEmptyGuardSandboxes,
    createEmptyGuardSandbox,
    detectVacuousTrampoline,
    isExemptTestPath,
    scanDirectoryForEmptyFiles,
} from './no-empty-scripts-helper';

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_REFACTOR_ROOT = path.resolve(HERE_DIR, '../../..');
const WORKSPACE_ROOT = path.resolve(AUTO_REFACTOR_ROOT, '..');
const createdSandboxes: string[] = [];

afterAll(() => {
    cleanupEmptyGuardSandboxes(createdSandboxes);
});

describe('Zero empty files & ARCH-ABS-001 governance guard', () => {
    it('flags physical 0-byte and whitespace-only files while sparing substantive code', () => {
        const sandbox = createEmptyGuardSandbox(createdSandboxes);
        const srcDir = path.join(sandbox, 'pkg', 'src');
        fs.mkdirSync(srcDir, { recursive: true });

        const zeroByteScript = path.join(srcDir, 'zero.ts');
        const zeroByteImage = path.join(srcDir, 'blank.png');
        const whitespaceOnlyFile = path.join(srcDir, 'spaces.ts');
        const substantiveFile = path.join(srcDir, 'worker.ts');

        fs.writeFileSync(zeroByteScript, '');
        fs.writeFileSync(zeroByteImage, '');
        fs.writeFileSync(whitespaceOnlyFile, '   \n\t \n');
        fs.writeFileSync(
            substantiveFile,
            'export function runWorker(): number {\n  return 1;\n}\n',
        );

        const findings = scanDirectoryForEmptyFiles(sandbox);
        const byPath = new Map(findings.map((finding) => [finding.path, finding]));

        expect(byPath.get(zeroByteScript)).toMatchObject({
            reason: 'Physical 0-byte file',
            size: 0,
        });
        expect(byPath.get(zeroByteImage)).toMatchObject({
            reason: 'Physical 0-byte file',
            size: 0,
        });
        expect(byPath.get(whitespaceOnlyFile)?.reason).toBe('Whitespace-only empty file');
        expect(byPath.has(substantiveFile)).toBe(false);
    });

    it('exempts non-empty binary extensions and oversized files above 64 KiB from text parsing', () => {
        const sandbox = createEmptyGuardSandbox(createdSandboxes);
        const assetDir = path.join(sandbox, 'assets');
        fs.mkdirSync(assetDir, { recursive: true });

        // Non-empty .png holding spaces passes because BINARY_FILE_EXTENSIONS skips UTF-8 check.
        fs.writeFileSync(path.join(assetDir, 'sprite.png'), '    ');
        // >64 KiB whitespace payload passes text parsing because stat.size exceeds ceiling.
        fs.writeFileSync(
            path.join(assetDir, 'large-blob.ts'),
            ' '.repeat(MAX_CHECK_FILE_SIZE_BYTES + 128),
        );

        expect(scanDirectoryForEmptyFiles(sandbox)).toHaveLength(0);
    });

    it('detects ARCH-ABS-001 vacuous forwarding trampolines while exempting substantive modules and tests', () => {
        const sandbox = createEmptyGuardSandbox(createdSandboxes);
        const coreDir = path.join(sandbox, 'pkg', 'core');
        const testsDir = path.join(sandbox, 'pkg', 'tests');
        fs.mkdirSync(coreDir, { recursive: true });
        fs.mkdirSync(testsDir, { recursive: true });

        const starBarrel = path.join(coreDir, 'star-forward.ts');
        const namedBarrel = path.join(coreDir, 'named-forward.ts');
        const cjsForward = path.join(coreDir, 'cjs-forward.js');
        const multiBarrel = path.join(coreDir, 'multi-index.ts');
        const substantiveFacade = path.join(coreDir, 'facade.ts');
        const packageForward = path.join(coreDir, 'pkg-reexport.ts');
        const testBarrel = path.join(testsDir, 'reexport.ts');

        fs.writeFileSync(starBarrel, '// header comment\nexport * from "./target";\n');
        fs.writeFileSync(namedBarrel, 'export { buildWidget } from "./widget";\n');
        fs.writeFileSync(cjsForward, 'module.exports = "./legacy-entry";\n');
        fs.writeFileSync(multiBarrel, 'export * from "./alpha";\nexport * from "./beta";\n');
        fs.writeFileSync(
            substantiveFacade,
            'const localMarker = 1;\nexport * from "./widget";\nexport { localMarker };\n',
        );
        fs.writeFileSync(packageForward, 'export * from "vitest";\n');
        fs.writeFileSync(testBarrel, 'export * from "./target";\n');

        expect(isExemptTestPath('/repo/pkg/src/feature.test.ts')).toBe(true);
        expect(isExemptTestPath('/repo/pkg/fixtures/stub.ts')).toBe(true);
        expect(detectVacuousTrampoline(starBarrel, fs.readFileSync(starBarrel, 'utf8'))).toBe(
            './target',
        );

        const findings = scanDirectoryForEmptyFiles(sandbox);
        const flaggedPaths = findings.map((finding) => finding.path).sort();
        expect(flaggedPaths).toEqual([cjsForward, namedBarrel, starBarrel].sort());
        for (const finding of findings) {
            expect(finding.reason).toContain('ARCH-ABS-001');
        }
    });

    it('skips IGNORED_DIRECTORY_NAMES trees such as node_modules, dist, tmp, and .taxis', () => {
        const sandbox = createEmptyGuardSandbox(createdSandboxes);
        for (const ignoredName of ['node_modules', '.git', 'dist', 'tmp', '.taxis']) {
            const ignoredPath = path.join(sandbox, ignoredName);
            fs.mkdirSync(ignoredPath, { recursive: true });
            fs.writeFileSync(path.join(ignoredPath, 'empty.ts'), '');
        }
        fs.writeFileSync(path.join(sandbox, 'keep.ts'), 'export const anchor = 1;\n');

        expect(scanDirectoryForEmptyFiles(sandbox)).toHaveLength(0);
    });

    it('audits the full active workspace tree for zero empty or vacuous files', () => {
        const findings = scanDirectoryForEmptyFiles(WORKSPACE_ROOT);
        const formattedDetails = findings
            .map((finding) => `  - ${finding.path} (${finding.reason}, size=${finding.size})`)
            .join('\n');

        expect(
            findings,
            `Zero empty files invariant violated: Found ${findings.length} empty or 0-byte files:\n${formattedDetails}`,
        ).toHaveLength(0);
    });
});
