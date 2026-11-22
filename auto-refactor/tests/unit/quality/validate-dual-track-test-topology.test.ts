/**
 * Module: Unit Test — Multi-Language Dual-Track Test Topology Validation
 * File Path: tests/unit/quality/validate-dual-track-test-topology.test.ts
 * Architecture Role: Verifies dual-track test topology governance, Rust embedded test zone
 *   contracts, large-file test LOC subtraction, and cross-language protection (TST-TOP-001).
 * Dependencies & Triggers: Consumes vitest, zone-partitioner, code-density-analyzer,
 *   DualTrackTestEvaluator, LargeFileAnalyzer, TestModernityAnalyzer, and DIMENSION_RULES;
 *   executed via `vitest run` or `test-parallel` filter `validate-dual-track-test-topology`.
 * Responsibilities:
 *   1. Verify Rust embedded test zone classification and production LOC decoupling.
 *   2. Verify LargeFileAnalyzer exemption when test LOC is decoupled.
 *   3. Verify Rust contracts: tail isolation and #[cfg(test)] attribute.
 *   4. Verify cross-language discipline (TST-TOP-001) in TypeScript production files.
 *   5. Verify quality scoring deduction table routing into maintainability.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import { LargeFileAnalyzer } from '../../../src/analyzers/large-file';
import { TestModernityAnalyzer } from '../../../src/analyzers/test-modernity';
import { NodeKind } from '../../../src/core/ast/multilang';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { getDefaultConfig } from '../../../src/core/config/config';
import { analyzeCodeDensity } from '../../../src/core/intelligence/code-density-analyzer';
import { partitionFileZones } from '../../../src/core/intelligence/zone-partitioner';
import { DualTrackTestEvaluator } from '../../../src/core/scoring/dual-track-test-evaluator';
import {
    DEDUCTION_TEST_TOPOLOGY_DISCIPLINE,
    DIMENSION_MAINTAINABILITY,
    RULE_TST_TOP_001,
} from '../../../src/core/scoring/dimension-literals';
import { DIMENSION_RULES } from '../../../src/core/scoring/dimension-rule-table';
import type { AnalyzerContext, Issue, ProjectArchetype } from '../../../src/core/types';

function createAnalyzerContext(params: {
    filePath: string;
    content: string;
    options?: Record<string, unknown>;
    archetype?: ProjectArchetype;
}): AnalyzerContext {
    const config = getDefaultConfig(process.cwd());
    if (params.archetype !== undefined) {
        config.archetype = params.archetype;
    }
    return {
        filePath: params.filePath,
        content: params.content,
        root: { kind: NodeKind.SourceFile, children: [] },
        adapter: new OxcAdapter(),
        config,
        options: params.options ?? {},
    };
}

function buildCompliantRustSource(): string {
    let rustContent = `
pub fn compute_minhash_signature(tokens: &[u32]) -> Vec<u64> {
    let mut sig = Vec::with_capacity(64);
    for seed in 0..64 {
        let mut min_val = u64::MAX;
        for &t in tokens {
            let h = (t as u64).wrapping_mul(seed).wrapping_add(0x517cc1b727220a95);
            if h < min_val {
                min_val = h;
            }
        }
        sig.push(min_val);
    }
    sig
}
`;
    for (let i = 0; i < 90; i++) {
        rustContent += `// Algorithmic compute step ${i}\npub fn step_${i}() -> usize { ${i} }\n`;
    }

    rustContent += `
#[cfg(test)]
mod tests {
    use super::*;

    /// Case: Verify MinHash signature determinism.
    /// Precondition: Uniform test vector generated.
    /// Assertion: Output length must equal 64 and match fixed seed.
    #[test]
    fn test_signature_deterministic() {
        let input = vec![1, 2, 3, 4, 5];
        let s1 = compute_minhash_signature(&input);
        let s2 = compute_minhash_signature(&input);
        assert_eq!(s1, s2);
    }
`;
    for (let i = 0; i < 60; i++) {
        rustContent += `
    /// Case: Test permutation boundary #${i}.
    /// Precondition: Seed #${i} initialized.
    /// Assertion: Return code must equal ${i}.
    #[test]
    fn test_permutation_boundary_${i}() {
        assert_eq!(step_${i}(), ${i});
    }
`;
    }
    return `${rustContent}}\n`;
}

describe('Multi-Language Dual-Track Test Topology (TST-TOP-001) Suite', () => {
    it('partitions Rust embedded test zone and exempts large-file production LOC check', () => {
        const rustContent = buildCompliantRustSource();
        const filePath = 'src/native/minhash.rs';
        const density = analyzeCodeDensity(rustContent, filePath);
        const zoneProfile = partitionFileZones(rustContent, filePath, density);

        expect(zoneProfile.embeddedTestLines).toBeGreaterThan(200);
        expect(zoneProfile.productionEffectiveLoc).toBeLessThan(200);

        const evaluator = new DualTrackTestEvaluator();
        const result = evaluator.evaluateFile(filePath, rustContent, zoneProfile);

        expect(result.track).toBe('EMBEDDED_TEST_ZONE');
        expect(result.isCompliant).toBe(true);
        expect(result.findings).toHaveLength(0);

        const largeAnalyzer = new LargeFileAnalyzer();
        const largeCtx = createAnalyzerContext({
            filePath,
            content: rustContent,
            archetype: 'systems_runtime',
            options: { fileLinesWarn: 400, fileLinesFail: 800, effectiveLocWarn: 400 },
        });
        expect(largeAnalyzer.analyze(undefined, largeCtx)).toHaveLength(0);
    });

    it('detects missing #[cfg(test)] and non-tail-isolated embedded Rust test blocks', () => {
        const evaluator = new DualTrackTestEvaluator();

        const missingCfgTest = `
pub fn kernel() -> i32 { 1 }

mod tests {
    #[test]
    fn test_uncond() { assert_eq!(super::kernel(), 1); }
}
`;
        const res1 = evaluator.evaluateFile('src/native/hash.rs', missingCfgTest);
        expect(res1.isCompliant).toBe(false);
        const cfgFinding = res1.findings.find(
            (finding) => finding.reason === 'embedded_test_unconditionally_compiled',
        );
        expect(cfgFinding).toBeDefined();
        expect(cfgFinding?.severity).toBe('error');

        const interleavedTest = `
pub fn part1() -> i32 { 1 }

#[cfg(test)]
mod tests {
    #[test]
    fn t1() { assert_eq!(super::part1(), 1); }
}

pub fn part2_after_test() { 2 }
`;
        const density = analyzeCodeDensity(interleavedTest, 'src/native/interleaved.rs');
        const zoneProfile = partitionFileZones(
            interleavedTest,
            'src/native/interleaved.rs',
            density,
        );
        const res2 = evaluator.evaluateFile(
            'src/native/interleaved.rs',
            interleavedTest,
            zoneProfile,
        );
        const tailFinding = res2.findings.find(
            (finding) => finding.reason === 'embedded_zone_not_tail_isolated',
        );
        expect(tailFinding).toBeDefined();
    });

    it('flags embedded test domains in TypeScript production files via TST-TOP-001', () => {
        const testModernityAnalyzer = new TestModernityAnalyzer();
        const caseCall = 'it';
        const tsProductionWithTest = `
export class OrderProcessor {
    public process(): boolean {
        return true;
    }
}

describe('OrderProcessor', () => {
    ${caseCall}('should process order', () => {
        expect(new OrderProcessor().process()).toBe(true);
    });
});
`;

        const filePath = 'src/services/order.ts';
        const tsCtx = createAnalyzerContext({
            filePath,
            content: tsProductionWithTest,
        });
        const sourceFile = ts.createSourceFile(
            filePath,
            tsProductionWithTest,
            ts.ScriptTarget.Latest,
            true,
        );
        const issues = testModernityAnalyzer.analyze(sourceFile, tsCtx);
        const topIssue = issues.find((issue) => issue.rule === 'TST-TOP-001');

        expect(topIssue).toBeDefined();
        expect(topIssue?.detail?.actionableProposal?.action).toBe('extract_test_suite');
    });

    it('routes TST-TOP-001 quality deductions into maintainability', () => {
        const sampleIssue: Issue = {
            id: `test-modernity:${RULE_TST_TOP_001}:src/a.ts:1`,
            rule: RULE_TST_TOP_001,
            analyzer: 'test-modernity',
            severity: 'warning',
            message: 'topology',
            location: {
                file: 'src/a.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
            detail: {},
        };

        const topRule = DIMENSION_RULES.find(
            (rule) =>
                rule.analyzer === 'test-modernity' &&
                rule.dimension === DIMENSION_MAINTAINABILITY &&
                rule.covers(sampleIssue),
        );

        expect(topRule).toBeDefined();
        expect(topRule?.points).toBe(DEDUCTION_TEST_TOPOLOGY_DISCIPLINE);
    });
});
