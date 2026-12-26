/**
 * Module: Unit Test — Redundancy & Trampoline Governance Pure Policy
 * File Path: tests/unit/governance/redundancy-governance.test.ts
 * Architecture Role: Verifies pure policy equivalence for all four redundancy governance checks:
 *   vacuous trampolines (ARCH-ABS-001), analyzer/bitmask SSOT closure, cross-file 10-line code
 *   clone control, and analyzer Issue construction convergence to createLineIssue.
 * Dependencies & Triggers: Vitest; imports pure evaluators from
 *   src/core/governance/redundancy/redundancy-auditor, live SSOT constants, and
 *   auditFacadeGovernance for explicit non-equivalence boundary verification.
 * Responsibilities:
 *   1. Verify positive pass and negative catch for each of the four redundancy checks;
 *   2. Assert live SSOT closure across BUILTIN_ANALYZERS, analyzer-bitmask, and EXPERT_CATALOG;
 *   3. Lock intentional boundary differences between ARCH-ABS-001 and auditFacadeGovernance.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk or subprocess I/O.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { describe, expect, it } from 'vitest';
import {
    auditAnalyzerBitmaskClosure,
    auditAnalyzerIssueClosure,
    auditCrossFileCodeClones,
    auditVacuousTrampolines,
    CLONE_CHUNK_SIZE,
    DEFAULT_MAX_DUPLICATE_PAIRS,
    EXPECTED_BUILTIN_ANALYZER_COUNT,
    MIN_CLONE_CHUNK_CHARS,
} from '../../../src/core/governance/redundancy/redundancy-auditor';
import { auditFacadeGovernance } from '../../../src/core/architecture/facade-governance-evaluator';
import { BUILTIN_ANALYZERS } from '../../../src/core/constants/rule-codes';
import {
    ALL_ANALYZERS_MASK,
    ANALYZER_NAME_TO_BIT,
    analyzerMaskToNames,
} from '../../../src/core/constants/analyzer-bitmask';
import { EXPERT_CATALOG } from '../../../src/core/experts';

describe('redundancy governance pure policy', () => {
    describe('auditVacuousTrampolines (ARCH-ABS-001)', () => {
        it('flags <= 3 code-line relative re-export modules including parent-relative targets', () => {
            const violations = auditVacuousTrampolines([
                {
                    relativePath: 'src/core/star-barrel.ts',
                    content: "/** comment */\nexport * from './impl';\n",
                },
                {
                    relativePath: 'src/core/named-parent.ts',
                    content: "export { alpha, beta } from '../shared/helpers';\n",
                },
                {
                    relativePath: 'src/core/cjs-forward.ts',
                    content: "module.exports = './legacy';\n",
                },
            ]);

            expect(violations).toEqual([
                { file: 'src/core/star-barrel.ts', lines: 1 },
                { file: 'src/core/named-parent.ts', lines: 1 },
                { file: 'src/core/cjs-forward.ts', lines: 1 },
            ]);
        });

        it('allows > 3 code lines, local declarations, comment-only files, and exempt test dirs', () => {
            const violations = auditVacuousTrampolines([
                {
                    relativePath: 'src/tests/fixture-barrel.ts',
                    content: "export * from './a';\n",
                },
                {
                    relativePath: 'src/fixtures/mock.ts',
                    content: "export { x } from './b';\n",
                },
                {
                    relativePath: 'src/core/empty-comments.ts',
                    content: '/* only comments */\n// still empty\n',
                },
                {
                    relativePath: 'src/core/with-const.ts',
                    content: "export const VERSION = '1.0.0';\nexport * from './sub';\n",
                },
                {
                    relativePath: 'src/core/four-lines.ts',
                    content: [
                        "export * from './a';",
                        "export * from './b';",
                        "export * from './c';",
                        "export * from './d';",
                    ].join('\n'),
                },
            ]);

            expect(violations).toEqual([]);
        });

        it('preserves strict divergence boundary vs auditFacadeGovernance', () => {
            const parentReexport = "export * from '../upstream/module';\n";
            const mixedSideEffect = "console.log('side effect');\nexport * from './sub';\n";

            expect(
                auditVacuousTrampolines([
                    { relativePath: 'src/core/parent.ts', content: parentReexport },
                    { relativePath: 'src/core/mixed.ts', content: mixedSideEffect },
                ]),
            ).toEqual([{ file: 'src/core/parent.ts', lines: 1 }]);

            const facadeParent = auditFacadeGovernance('src/core/parent.ts', parentReexport, {
                flagHollowFacades: false,
                flagPlumbingOverhead: false,
            });
            const facadeMixed = auditFacadeGovernance('src/core/mixed.ts', mixedSideEffect, {
                flagHollowFacades: false,
                flagPlumbingOverhead: false,
            });
            expect(facadeParent.trampolineCount).toBe(0);
            expect(facadeMixed.trampolineCount).toBe(1);
        });
    });

    describe('auditAnalyzerBitmaskClosure', () => {
        it('passes against live repository BUILTIN_ANALYZERS, bitmask, triage index, and EXPERT_CATALOG', () => {
            const triagePath = path.resolve(
                __dirname,
                '../../../src/core/router/prefix-triage-index.ts',
            );
            const prefixTriageSource = fs.readFileSync(triagePath, 'utf8');
            const decodedMaskNames = analyzerMaskToNames(ALL_ANALYZERS_MASK);

            const closureAudit = auditAnalyzerBitmaskClosure({
                builtinAnalyzers: BUILTIN_ANALYZERS,
                allAnalyzersMask: ALL_ANALYZERS_MASK,
                analyzerNameToBit: ANALYZER_NAME_TO_BIT,
                decodedMaskNames,
                prefixTriageSource,
            });

            expect(closureAudit.passed).toBe(true);
            expect(closureAudit.analyzerCount).toBe(EXPECTED_BUILTIN_ANALYZER_COUNT);
            expect(EXPERT_CATALOG).toHaveLength(EXPECTED_BUILTIN_ANALYZER_COUNT);
            expect(new Set(decodedMaskNames)).toEqual(
                new Set(EXPERT_CATALOG.map((expert) => expert.id)),
            );
        });

        it('detects analyzer count, mask, bit mapping, decoded count, and private BIT_* drift', () => {
            const validDecoded = analyzerMaskToNames(ALL_ANALYZERS_MASK);
            const missingMap: Record<string, number | undefined> = { ...ANALYZER_NAME_TO_BIT };
            delete missingMap[BUILTIN_ANALYZERS[0]];

            const driftCases = [
                {
                    override: { builtinAnalyzers: BUILTIN_ANALYZERS.slice(0, 31) },
                    expected: 'BUILTIN_ANALYZERS must contain exactly 32 analyzers',
                },
                {
                    override: { allAnalyzersMask: 0x7fffffff },
                    expected: 'ALL_ANALYZERS_MASK must be 0xFFFFFFFF',
                },
                {
                    override: { analyzerNameToBit: missingMap },
                    expected: `Analyzer '${BUILTIN_ANALYZERS[0]}' must be defined in ANALYZER_NAME_TO_BIT`,
                },
                {
                    override: { decodedMaskNames: validDecoded.slice(0, 31) },
                    expected: 'Decoded ALL_ANALYZERS_MASK must yield exactly 32 analyzer names',
                },
                {
                    override: { prefixTriageSource: 'const BIT_LOCAL = 1 << 4;\n' },
                    expected:
                        'prefix-triage-index.ts must NOT declare private BIT_* constants; must import AnalyzerBit from analyzer-bitmask',
                },
            ];

            for (const driftCase of driftCases) {
                const auditOutput = auditAnalyzerBitmaskClosure({
                    builtinAnalyzers: BUILTIN_ANALYZERS,
                    allAnalyzersMask: ALL_ANALYZERS_MASK,
                    analyzerNameToBit: ANALYZER_NAME_TO_BIT,
                    decodedMaskNames: validDecoded,
                    prefixTriageSource: '',
                    ...driftCase.override,
                });
                expect(auditOutput.passed).toBe(false);
                expect(auditOutput.failureMessage).toBe(driftCase.expected);
            }
        });
    });

    describe('auditCrossFileCodeClones', () => {
        const makeSubstantiveBlock = (seed: string): string =>
            Array.from(
                { length: CLONE_CHUNK_SIZE },
                (_, idx) =>
                    `const value_${seed}_${idx} = computeNormalizedStep(${idx}, '${seed}');`,
            ).join('\n');

        it('detects 10-line cross-file normalized blocks >= 120 chars and enforces ratchet', () => {
            const sharedBlock = makeSubstantiveBlock('shared');
            expect(sharedBlock.length).toBeGreaterThanOrEqual(MIN_CLONE_CHUNK_CHARS);

            const allowedAudit = auditCrossFileCodeClones(
                [
                    { relativePath: 'src/a.ts', content: `  // comment\n${sharedBlock}\n` },
                    {
                        relativePath: 'src/b.ts',
                        content: `* doc line\n/* block */\n${sharedBlock}`,
                    },
                ],
                1,
            );
            expect(allowedAudit.duplicatePairs).toEqual([
                { fileA: 'src/a.ts', lineA: 1, fileB: 'src/b.ts', lineB: 1 },
            ]);
            expect(allowedAudit.exceeded).toBe(false);

            const blockedAudit = auditCrossFileCodeClones(
                [
                    { relativePath: 'src/a.ts', content: sharedBlock },
                    { relativePath: 'src/b.ts', content: sharedBlock },
                ],
                0,
            );
            expect(blockedAudit.exceeded).toBe(true);
            expect(blockedAudit.maxDuplicatePairs).toBe(0);
        });

        it('ignores intra-file clones, short < 120 char blocks, and exempt paths', () => {
            const sharedBlock = makeSubstantiveBlock('intra');
            const shortLines = Array.from({ length: CLONE_CHUNK_SIZE }, () => 'return x;').join(
                '\n',
            );
            expect(shortLines.length).toBeLessThan(MIN_CLONE_CHUNK_CHARS);

            const cloneAudit = auditCrossFileCodeClones(
                [
                    { relativePath: 'src/only.ts', content: `${sharedBlock}\n${sharedBlock}` },
                    { relativePath: 'src/short-a.ts', content: shortLines },
                    { relativePath: 'src/short-b.ts', content: shortLines },
                    { relativePath: 'src/tests/t1.ts', content: sharedBlock },
                    { relativePath: 'src/core/constants/rules-demo.ts', content: sharedBlock },
                ],
                DEFAULT_MAX_DUPLICATE_PAIRS,
            );

            expect(cloneAudit.duplicatePairs).toEqual([]);
            expect(cloneAudit.exceeded).toBe(false);
        });
    });

    describe('auditAnalyzerIssueClosure', () => {
        it('converges clean analyzers using createLineIssue and ignores comments', () => {
            const closureAudit = auditAnalyzerIssueClosure([
                {
                    relativePath: 'src/analyzers/clean.ts',
                    content: [
                        '// location: { file: "ignored" }',
                        '/* id: `ignored:` */',
                        "export function emit(): void { createLineIssue('clean', 'RULE', 1); }",
                    ].join('\n'),
                },
            ]);

            expect(closureAudit.analyzerCount).toBe(1);
            expect(closureAudit.violations).toEqual([]);
        });

        it('intercepts raw id template and raw location boilerplate in analyzer modules', () => {
            const closureAudit = auditAnalyzerIssueClosure([
                {
                    relativePath: 'src/analyzers/raw-id.ts',
                    content: 'const issue = { id: `hygiene:${rule}` };',
                },
                {
                    relativePath: 'src/analyzers/raw-loc.ts',
                    content: 'const issue = { location: { start: { line: 1 } } };',
                },
            ]);

            expect(closureAudit.analyzerCount).toBe(2);
            expect(closureAudit.violations).toEqual([
                { file: 'raw-id.ts', match: 'id: `hygiene:' },
                { file: 'raw-loc.ts', match: 'location: { start: {' },
            ]);
        });
    });
});
