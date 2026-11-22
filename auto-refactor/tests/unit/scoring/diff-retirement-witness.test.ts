/**
 * Module: Unit Test Suite — STAGED-DIFF-14 Zero-Reference Whole-File Retirement Witness
 * File Path: tests/unit/scoring/diff-retirement-witness.test.ts
 * Architecture Role: Verifies fail-closed reference detection and micro/macro envelope behavior
 *   for zero-reference whole-file retirements versus live deletions and partial truncations.
 */

import { describe, it, expect } from 'vitest';
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { execFileSync } from 'child_process';

const LIB_DIR = path.resolve(__dirname, '../../../../scripts/common/lib');
// eslint-disable-next-line @typescript-eslint/no-var-requires
const retirementWitness = require(path.join(LIB_DIR, 'diff-retirement-witness.js'));
// eslint-disable-next-line @typescript-eslint/no-var-requires
const envelopeJudge = require(path.join(LIB_DIR, 'diff-envelope-judge.js'));
// eslint-disable-next-line @typescript-eslint/no-var-requires
const batchJudge = require(path.join(LIB_DIR, 'diff-batch-judge.js'));

describe('STAGED-DIFF-14 Zero-Reference Whole-File Retirement Witness', () => {
    it.each([
        ['auto-refactor/package.json', '"test": "node scripts/dist/sample-runner.js"', false],
        ['auto-refactor/package.json', '"self:audit": "node dist/cli/sample-runner.js"', false],
        ['auto-refactor/package.json', '"test": "node scripts/sample-runner.js"', true],
        [
            'auto-refactor/package.json',
            '"test": "node scripts/dist/sample-runner.js && node scripts/sample-runner.js"',
            true,
        ],
        ['scripts/sh/pre-push-gate.sh', 'node scripts/dist/sample-runner.js || exit 1', false],
        [
            'scripts/ps1/pre-push-gate.ps1',
            'node "auto-refactor/scripts/dist/sample-runner.js"',
            false,
        ],
        ['scripts/ps1/pre-push-gate.ps1', 'node "auto-refactor/dist/cli/sample-runner.js"', false],
        [
            'auto-refactor/scripts/common/suite-registry.ts',
            'script: "scripts/dist/sample-runner.js"',
            false,
        ],
        [
            'auto-refactor/scripts/common/suite-registry.ts',
            'script: "scripts/sample-runner.js"',
            true,
        ],
        ['scripts/common/probe.js', 'spawn("node", ["scripts/dist/sample-runner.js"])', false],
        ['scripts/common/probe.js', 'spawn("node", ["sample-runner.js"])', true],
        ['scripts/sh/pre-push-gate.sh', 'node $root/scripts/dist/sample-runner.js', true],
        ['scripts/sh/pre-push-gate.sh', 'node $root/dist/cli/sample-runner.js', true],
        ['scripts/sh/pre-push-gate.sh', 'node "$root""scripts/dist/sample-runner.js"', true],
        ['scripts/sh/pre-push-gate.sh', 'node scripts/dist/../sample-runner.js', true],
        ['scripts/sh/pre-push-gate.sh', 'node dist/cli/../sample-runner.js', true],
        ['scripts/sh/pre-push-gate.sh', 'node scripts/dist/sample-runner.js.bak', true],
    ])('checks whether %s calls the retired script in %s', (caller, line, expected) => {
        expect(
            retirementWitness.lineReferencesJsTsFile(
                caller,
                line,
                'auto-refactor/scripts/sample-runner.js',
            ),
        ).toBe(expected);
    });

    it('counts the compiled path as live when that file is the deletion target', () => {
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/package.json',
                '"test": "node scripts/dist/sample-runner.js"',
                'auto-refactor/scripts/dist/sample-runner.js',
            ),
        ).toBe(true);
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/package.json',
                '"self:audit": "node dist/cli/sample-runner.js"',
                'auto-refactor/dist/cli/sample-runner.js',
            ),
        ).toBe(true);
    });

    it('distinguishes relative TS/JS imports, manifest hooks, comments, and same-basename sibling modules', () => {
        const deleted = 'auto-refactor/src/core/ast/typescript-adapter.ts';
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/src/core/ast/adapters.ts',
                "import { TypeScriptAdapter } from './typescript-adapter';",
                deleted,
            ),
        ).toBe(true);
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/src/core/semantic/adapters/registry.ts',
                "import { TypeScriptSemanticAdapter } from './typescript-adapter';",
                deleted,
            ),
        ).toBe(false);
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/src/utils/ast.ts',
                ' *   core/ast/typescript-adapter.ts legacy note',
                deleted,
            ),
        ).toBe(false);

        const deletedScript = 'auto-refactor/scripts/validate-expert-manifest.js';
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/package.json',
                '    "validate:experts": "node scripts/validate-expert-manifest.js"',
                deletedScript,
            ),
        ).toBe(true);
        expect(
            retirementWitness.lineReferencesJsTsFile(
                'auto-refactor/scripts/validate-role-inference.js',
                "assert.strictEqual(inferCodeRoleFromPath('scripts/validate-expert-manifest.js'), 'TOOL_SCRIPT');",
                deletedScript,
            ),
        ).toBe(false);
    });

    it('detects Rust crate Cargo.toml wiring and intra-crate mod declarations accurately', () => {
        const deletedMod = 'auto-refactor/crates/ops-mask/src/utf16.rs';
        expect(
            retirementWitness.lineReferencesRustFile(
                'auto-refactor/crates/ops-mask/src/lib.rs',
                'mod utf16;',
                deletedMod,
            ),
        ).toBe(true);
        expect(
            retirementWitness.lineReferencesRustFile(
                'auto-refactor/crates/ops-pattern/src/lib.rs',
                'mod utf16;',
                deletedMod,
            ),
        ).toBe(false);

        const deletedLib = 'auto-refactor/crates/ops-mask/src/lib.rs';
        expect(
            retirementWitness.lineReferencesRustFile(
                'auto-refactor/crates/Cargo.toml',
                '  "ops-mask",',
                deletedLib,
            ),
        ).toBe(true);
        expect(
            retirementWitness.lineReferencesRustFile(
                'auto-refactor/crates/ops-mask/src/tests.rs',
                '// retired ops-mask test comment',
                deletedLib,
            ),
        ).toBe(false);
    });

    it('admits verified whole-file retirement while blocking partial truncation and unverified deletion', () => {
        const retiredSet = new Set(['auto-refactor/src/core/ast/typescript-adapter.ts']);

        const verifiedViolations: Array<{ type: string }> = [];
        envelopeJudge.checkFileMicroViolations(
            [
                {
                    path: 'auto-refactor/src/core/ast/typescript-adapter.ts',
                    isNew: false,
                    physAdd: 0,
                    physDel: 750,
                    elocAdd: 0,
                    elocDel: 600,
                    substantiveRatio: 1.0,
                    tspr: 1.0,
                },
            ],
            0,
            verifiedViolations,
            { retiredPaths: retiredSet },
        );
        expect(verifiedViolations).toHaveLength(0);

        const partialViolations: Array<{ type: string }> = [];
        envelopeJudge.checkFileMicroViolations(
            [
                {
                    path: 'auto-refactor/src/core/ast/typescript-adapter.ts',
                    isNew: false,
                    physAdd: 2,
                    physDel: 500,
                    elocAdd: 2,
                    elocDel: 400,
                    substantiveRatio: 1.0,
                    tspr: 1.0,
                },
            ],
            2,
            partialViolations,
            { retiredPaths: retiredSet },
        );
        expect(partialViolations.some((v) => v.type === 'CAPABILITY_EROSION')).toBe(true);

        const unverifiedViolations: Array<{ type: string }> = [];
        envelopeJudge.checkFileMicroViolations(
            [
                {
                    path: 'auto-refactor/src/core/scanner/analyzer-runner.ts',
                    isNew: false,
                    physAdd: 0,
                    physDel: 520,
                    elocAdd: 0,
                    elocDel: 420,
                    substantiveRatio: 1.0,
                    tspr: 1.0,
                },
            ],
            0,
            unverifiedViolations,
            { retiredPaths: retiredSet },
        );
        expect(unverifiedViolations.some((v) => v.type === 'CAPABILITY_EROSION')).toBe(true);
    });

    it('subtracts only verified retired ELOC in macro batch deletion checks and still blocks excessive live deletion', () => {
        const admittedBatchViolations: Array<{ type: string }> = [];
        batchJudge.checkBatchMacroViolations(
            {
                totalElocAdd: 0,
                weightedElocAdd: 0,
                totalElocDel: 1800,
                totalTurnover: 1440,
                admissionThreshold: 3.0,
                hasAuditableCode: true,
                batchRefactorWitness: false,
                retiredElocDel: 1800,
            },
            admittedBatchViolations,
        );
        expect(admittedBatchViolations).toHaveLength(0);

        const mixedOverflowViolations: Array<{ type: string }> = [];
        batchJudge.checkBatchMacroViolations(
            {
                totalElocAdd: 0,
                weightedElocAdd: 0,
                totalElocDel: 1800,
                totalTurnover: 1440,
                admissionThreshold: 3.0,
                hasAuditableCode: true,
                batchRefactorWitness: false,
                retiredElocDel: 1300,
            },
            mixedOverflowViolations,
        );
        expect(mixedOverflowViolations.some((v) => v.type === 'BATCH_DEL_OVERFLOW')).toBe(true);
    });

    it('verifies zero-reference whole-file retirement against a real staged Git index', () => {
        const tmpRepo = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-retire-git-'));
        try {
            const git = (args: string[]) =>
                execFileSync('git', args, { cwd: tmpRepo, encoding: 'utf8', stdio: 'pipe' });
            git(['init', '-q']);
            git(['config', 'user.email', 'test@example.com']);
            git(['config', 'user.name', 'Test']);
            fs.mkdirSync(path.join(tmpRepo, 'src'), { recursive: true });
            fs.writeFileSync(
                path.join(tmpRepo, 'src', 'live-target.ts'),
                'export const alive = 1;\n',
            );
            fs.writeFileSync(
                path.join(tmpRepo, 'src', 'dead-target.ts'),
                'export const dead = 1;\nexport const dead2 = 2;\n',
            );
            fs.writeFileSync(
                path.join(tmpRepo, 'src', 'consumer.ts'),
                "import { alive } from './live-target';\nexport const x = alive;\n",
            );
            git(['add', '.']);
            git(['commit', '-q', '-m', 'init']);

            git(['rm', '-q', 'src/live-target.ts', 'src/dead-target.ts']);
            const measured = retirementWitness.measureStagedRetiredElocDel(tmpRepo);
            expect(measured.retiredPaths.has('src/dead-target.ts')).toBe(true);
            expect(measured.retiredPaths.has('src/live-target.ts')).toBe(false);
            expect(measured.retiredElocDel).toBe(2);
        } finally {
            fs.rmSync(tmpRepo, { recursive: true, force: true });
        }
    });

    it('admits genuine pure doc-comment backfill while still rejecting plain comment chatter and trampoline mixing', () => {
        const policy = require(path.join(LIB_DIR, 'diff-bounds-policy.js'));
        const parser = require(path.join(LIB_DIR, 'differential-diff-parser.js'));

        const gdBefore = Array.from(
            { length: 12 },
            (_, idx) => `func helper_${idx}() -> int:\n\treturn ${idx}\n`,
        ).join('');
        const gdAfter = Array.from(
            { length: 12 },
            (_, idx) =>
                `## Helper ${idx} contract.\nfunc helper_${idx}() -> int:\n\treturn ${idx}\n`,
        ).join('');
        const gdDiff = Array.from(
            { length: 12 },
            (_, idx) => `@@ -${idx * 2 + 1},0 +${idx * 3 + 1},1 @@\n+## Helper ${idx} contract.`,
        ).join('\n');
        const gdMeasured = parser.evaluateStagedFile({
            path: 'WebGames/backend/domains/sample/sample_service.gd',
            status: 'M',
            before: gdBefore,
            after: gdAfter,
            diff: gdDiff,
        });
        expect(gdMeasured.docCommentAdd).toBe(12);
        expect(gdMeasured.nonCommentNonBlankAdd).toBe(0);
        expect(policy.isDocCommentBackfillFile(gdMeasured)).toBe(true);

        const docViolations: Array<{ type: string }> = [];
        envelopeJudge.checkFileMicroViolations([gdMeasured], 0, docViolations, {});
        expect(docViolations).toHaveLength(0);
        const docBatchViolations: Array<{ type: string }> = [];
        batchJudge.checkBatchMacroViolations(
            {
                totalElocAdd: 0,
                weightedElocAdd: 0,
                totalElocDel: 0,
                totalTurnover: 0,
                admissionThreshold: 3.0,
                hasAuditableCode: true,
                isPureDocBackfill: policy.isPureDocCommentBackfillBatch([gdMeasured], gdMeasured),
            },
            docBatchViolations,
        );
        expect(docBatchViolations).toHaveLength(0);

        const plainChatterNotes = Array.from(
            { length: 12 },
            (_, idx) => `# plain inline note ${idx}`,
        ).join('\n');
        const plainChatter = parser.evaluateStagedFile({
            path: 'WebGames/backend/domains/sample/sample_service.gd',
            status: 'M',
            before: gdBefore,
            after: `${plainChatterNotes}\n${gdBefore}`,
            diff: Array.from(
                { length: 12 },
                (_, idx) => `@@ -1,0 +${idx + 1},1 @@\n+# plain inline note ${idx}`,
            ).join('\n'),
        });
        expect(plainChatter.docCommentAdd).toBe(0);
        expect(policy.isDocCommentBackfillFile(plainChatter)).toBe(false);
        const chatterViolations: Array<{ type: string }> = [];
        envelopeJudge.checkFileMicroViolations([plainChatter], 0, chatterViolations, {});
        expect(chatterViolations.some((v) => v.type === 'SUBSTANTIVE_FLOOR_BREACH')).toBe(true);

        const mixedTrampoline = {
            path: 'src/mixed.ts',
            isNew: false,
            physAdd: 14,
            physDel: 0,
            elocAdd: 0,
            elocDel: 0,
            nonCommentNonBlankAdd: 2,
            docCommentAdd: 12,
            blankAdd: 0,
            executableDel: 0,
            substantiveRatio: 2 / 14,
            tspr: 0,
        };
        expect(policy.isDocCommentBackfillFile(mixedTrampoline)).toBe(false);
        const mixedViolations: Array<{ type: string }> = [];
        envelopeJudge.checkFileMicroViolations([mixedTrampoline], 0, mixedViolations, {});
        expect(mixedViolations.some((v) => v.type === 'SUBSTANTIVE_FLOOR_BREACH')).toBe(true);
    });
});
