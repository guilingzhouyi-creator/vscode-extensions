/**
 * Module: Unit Test — Multi-Dimensional File Taxonomy & Role Ontology
 * File Path: tests/unit/architecture/validate-file-taxonomy-ontology.test.ts
 * Architecture Role: Unit suite asserting 8-role ontology classification,
 *   pseudo-shared library detection (ARCH-ROL-001), and domain utility creep (ARCH-ROL-002).
 * Dependencies & Triggers: Consumes vitest and file-taxonomy-ontology module;
 *   executed via `vitest run` or `test-parallel` filter `validate-file-taxonomy-ontology`.
 * Responsibilities: Assert classification across multi-criteria metric vectors,
 *   reject superficial size fallacies, and verify role distributions and issue emissions.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    auditFileTaxonomy,
    classifyFileOntology,
    type FileBehavioralMetrics,
} from '../../../src/core/architecture/file-taxonomy-ontology';

function createTaxonomyFile(overrides: Partial<FileBehavioralMetrics> = {}): FileBehavioralMetrics {
    return {
        filePath: 'src/module.ts',
        loc: 100,
        codeDensity: 0.8,
        exportedSymbolCount: 5,
        fanInCount: 4,
        crossDomainFanIn: 1,
        fanOutCount: 1,
        isStateful: false,
        hasGlobalMutableState: false,
        pureFunctionRatio: 0.8,
        hasIoOrSystemImports: false,
        hasPoolOrBufferSymbols: false,
        hasRuleOrPolicySymbols: false,
        hasConstantOrEnumOnly: false,
        hasMathOrAlgoKeywords: false,
        domainName: 'core',
        ...overrides,
    };
}

describe('File Taxonomy & Role Ontology Suite', () => {
    it('classifies constant registry library and resource pool component roles', () => {
        const constRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/constants/limits.ts',
                loc: 80,
                codeDensity: 0.7,
                exportedSymbolCount: 15,
                fanInCount: 10,
                crossDomainFanIn: 4,
                fanOutCount: 0,
                pureFunctionRatio: 1.0,
                hasConstantOrEnumOnly: true,
                domainName: 'constants',
            }),
        );
        expect(constRes.inferredRole).toBe('constant_registry_library');

        const poolRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/memory/packet_pool.ts',
                loc: 120,
                codeDensity: 0.85,
                exportedSymbolCount: 3,
                fanInCount: 6,
                crossDomainFanIn: 2,
                isStateful: true,
                pureFunctionRatio: 0.3,
                hasPoolOrBufferSymbols: true,
                domainName: 'memory',
            }),
        );
        expect(poolRes.inferredRole).toBe('resource_pool_component');
    });

    it('classifies rule policy module and algorithm operator library roles', () => {
        const ruleRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/policy/discount_rules.ts',
                loc: 150,
                exportedSymbolCount: 8,
                fanOutCount: 2,
                pureFunctionRatio: 0.9,
                hasRuleOrPolicySymbols: true,
                domainName: 'pricing',
            }),
        );
        expect(ruleRes.inferredRole).toBe('rule_policy_module');

        const algoRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/algo/matrix_transform.ts',
                loc: 200,
                codeDensity: 0.9,
                exportedSymbolCount: 6,
                fanInCount: 8,
                crossDomainFanIn: 3,
                fanOutCount: 0,
                pureFunctionRatio: 1.0,
                hasMathOrAlgoKeywords: true,
                domainName: 'math',
            }),
        );
        expect(algoRes.inferredRole).toBe('algorithm_operator_library');
    });

    it('classifies infrastructure library and true stateless shared library roles', () => {
        const infraRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/storage/disk_adapter.ts',
                loc: 180,
                fanInCount: 5,
                crossDomainFanIn: 2,
                fanOutCount: 4,
                isStateful: true,
                pureFunctionRatio: 0.2,
                hasIoOrSystemImports: true,
                domainName: 'storage',
            }),
        );
        expect(infraRes.inferredRole).toBe('infrastructure_library');

        const sharedRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/shared/string_formatters.ts',
                loc: 90,
                fanInCount: 12,
                crossDomainFanIn: 4,
                fanOutCount: 0,
                pureFunctionRatio: 0.95,
                domainName: 'shared',
            }),
        );
        expect(sharedRes.inferredRole).toBe('shared_library');
    });

    it('classifies shared capability module and business domain module roles', () => {
        const capRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/orders/pipeline_builder.ts',
                loc: 110,
                exportedSymbolCount: 4,
                fanInCount: 5,
                crossDomainFanIn: 2,
                fanOutCount: 2,
                domainName: 'orders',
            }),
        );
        expect(capRes.inferredRole).toBe('shared_capability_module');

        const bizRes = classifyFileOntology(
            createTaxonomyFile({
                filePath: 'src/orders/order_entity.ts',
                loc: 140,
                exportedSymbolCount: 4,
                fanInCount: 2,
                crossDomainFanIn: 0,
                fanOutCount: 3,
                isStateful: true,
                pureFunctionRatio: 0.4,
                domainName: 'orders',
            }),
        );
        expect(bizRes.inferredRole).toBe('business_domain_module');
    });

    it('detects pseudo-shared libraries (ARCH-ROL-001) and domain utility creep (ARCH-ROL-002)', () => {
        const pseudoSharedFile = createTaxonomyFile({
            filePath: 'src/common/shared_session.ts',
            loc: 150,
            exportedSymbolCount: 6,
            fanInCount: 8,
            crossDomainFanIn: 3,
            fanOutCount: 2,
            isStateful: true,
            hasGlobalMutableState: true,
            pureFunctionRatio: 0.2,
            domainName: 'session',
        });
        const pseudoRes = classifyFileOntology(pseudoSharedFile);
        expect(pseudoRes.isPseudoSharedLibrary).toBe(true);
        expect(pseudoRes.inferredRole).toBe('business_domain_module');

        const utilityCreepFile = createTaxonomyFile({
            filePath: 'src/billing/order_processor.ts',
            loc: 300,
            codeDensity: 0.85,
            exportedSymbolCount: 15,
            fanInCount: 2,
            crossDomainFanIn: 0,
            fanOutCount: 4,
            isStateful: true,
            pureFunctionRatio: 0.85,
            hasMathOrAlgoKeywords: true,
            domainName: 'billing',
        });
        const creepRes = classifyFileOntology(utilityCreepFile);
        expect(creepRes.hasUnboundedUtilityCreep).toBe(true);
    });

    it('audits repository-wide file taxonomy and emits expected ARCH-ROL-001/002 findings', () => {
        const files = [
            createTaxonomyFile({
                filePath: 'src/common/pseudo_cache.ts',
                fanInCount: 6,
                crossDomainFanIn: 3,
                isStateful: true,
                hasGlobalMutableState: true,
                pureFunctionRatio: 0.1,
                domainName: 'cache',
            }),
            createTaxonomyFile({
                filePath: 'src/orders/order_calc_creep.ts',
                loc: 250,
                exportedSymbolCount: 14,
                fanInCount: 2,
                crossDomainFanIn: 0,
                fanOutCount: 2,
                isStateful: true,
                pureFunctionRatio: 0.85,
                hasMathOrAlgoKeywords: true,
                domainName: 'orders',
            }),
        ];

        const auditRes = auditFileTaxonomy(files);
        expect(auditRes.classifications.size).toBe(2);
        expect(auditRes.issues).toHaveLength(2);
        expect(auditRes.issues.some((issue) => issue.rule === 'ARCH-ROL-001')).toBe(true);
        expect(auditRes.issues.some((issue) => issue.rule === 'ARCH-ROL-002')).toBe(true);
    });
});
