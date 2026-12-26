/**
 * Module: Unit Test — Structured Resource Topology & Scale Invariants
 * File Path: tests/unit/architecture/validate-structured-resource-topology.test.ts
 * Architecture Role: Verifies scale-adaptive resource governance and graph invariants.
 * Dependencies & Triggers: Consumes vitest and structured-resource-topology module;
 *   executed via `vitest run` or `test-parallel` filter `validate-structured-resource-topology`.
 * Responsibilities: Verify snapshot invariance, semantic volume, sparse caller graph,
 *   multi-modal cohesion, SCC cycle diagnosis, Bayesian density prior, 3-tier naming,
 *   tripartite risk separation, and full adversarial audit findings.
 * Exit Semantics & Design Rationale: Pure in-memory invariant checks; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    auditStructuredResourceTopology,
    buildSparseCallerGraph,
    calculateMultiModalCohesion,
    calculateSemanticVolume,
    calculateSnapshotCoreELOC,
    calculateTripartiteRisk,
    diagnoseSccDependencyCycles,
    parseStructuredResourceNaming,
    updateLanguageDensityPrior,
    type CandidateResourceFile,
} from '../../../src/core/architecture/structured-resource-topology';

describe('Structured Resource Topology & Scale Invariant Suite', () => {
    it('preserves snapshot core ELOC invariance under frozen resource stuffing', () => {
        const fileBaseline = [
            { path: 'src/biz/service.ts', eloc: 500, isResource: false },
            { path: 'src/biz/controller.ts', eloc: 300, isResource: false },
            { path: 'src/const/constants.ts', eloc: 200, isResource: true },
        ];
        const frozenResources = new Set(['src/const/constants.ts']);
        const baselineCore = calculateSnapshotCoreELOC(fileBaseline, frozenResources);
        expect(baselineCore).toBe(800);

        const stuffedFiles = [
            { path: 'src/biz/service.ts', eloc: 500, isResource: false },
            { path: 'src/biz/controller.ts', eloc: 300, isResource: false },
            { path: 'src/const/constants.ts', eloc: 10200, isResource: true },
        ];
        const stuffedCore = calculateSnapshotCoreELOC(stuffedFiles, frozenResources);
        expect(stuffedCore).toBe(800);
    });

    it('defends semantic volume against line-packing compression', () => {
        const svNormal = calculateSemanticVolume(100, 300, 50, 150, 4);
        const svPacked = calculateSemanticVolume(10, 300, 50, 150, 4);

        expect(svPacked).toBeGreaterThan(100);
        expect(Math.round(svNormal - svPacked)).toBe(23);
    });

    it('builds inverted caller index and sparse co-occurrence edges', () => {
        const callers = [
            { callerPath: 'src/a.ts', importedSymbols: ['HTTP_OK', 'HTTP_NOT_FOUND', 'TIMEOUT'] },
            { callerPath: 'src/b.ts', importedSymbols: ['HTTP_OK', 'HTTP_FORBIDDEN'] },
            { callerPath: 'src/c.ts', importedSymbols: ['DB_TIMEOUT', 'DB_CONN'] },
        ];
        const { invertedIndex, sparseEdges } = buildSparseCallerGraph(callers);

        expect(invertedIndex.get('HTTP_OK')).toEqual(['src/a.ts', 'src/b.ts']);
        expect(invertedIndex.get('DB_CONN')).toEqual(['src/c.ts']);
        expect(sparseEdges.length).toBeGreaterThan(0);
    });

    it('computes multi-modal cohesion separating high and low cohesion modules', () => {
        const highCohesion = calculateMultiModalCohesion(0.8, 0.9, 0.85, 0.95, 0.7);
        const lowCohesion = calculateMultiModalCohesion(0.1, 0.1, 0.05, 0.2, 0.1);

        expect(highCohesion).toBeGreaterThanOrEqual(0.85);
        expect(lowCohesion).toBeLessThanOrEqual(0.2);
    });

    it('decomposes Tarjan SCC cycles and recommends TYPE_SINKING for pure-type cycles', () => {
        const adjList = new Map<string, string[]>([
            ['constants_net', ['constants_auth']],
            ['constants_auth', ['constants_net']],
            ['constants_db', []],
        ]);
        const nodeTypes = new Map<string, 'pure-type'>([
            ['constants_net', 'pure-type'],
            ['constants_auth', 'pure-type'],
            ['constants_db', 'pure-type'],
        ]);

        const diagnosis = diagnoseSccDependencyCycles(adjList, nodeTypes);
        expect(diagnosis.stronglyConnectedComponents).toHaveLength(2);
        expect(diagnosis.cyclicComponents).toHaveLength(1);
        expect(diagnosis.cyclicComponents[0].strategy).toBe('TYPE_SINKING');
    });

    it('updates Bayesian language density prior via smoothed EMA', () => {
        const updated = updateLanguageDensityPrior(1.0, 2.4, 0.1);
        expect(updated).toBe(1.14);
    });

    it('parses 3-tier structured resource naming and detects over-descriptive tokens', () => {
        const parsedRootResource = parseStructuredResourceNaming('constants.ts');
        expect(parsedRootResource.baseType).toBe('constants');
        expect(parsedRootResource.depth).toBe(1);
        expect(parsedRootResource.domain).toBeNull();

        const parsedDomainResource = parseStructuredResourceNaming('constants_network.ts');
        expect(parsedDomainResource.baseType).toBe('constants');
        expect(parsedDomainResource.domain).toBe('network');
        expect(parsedDomainResource.depth).toBe(2);

        const parsedSubdomainResource = parseStructuredResourceNaming('constants_network_http.ts');
        expect(parsedSubdomainResource.baseType).toBe('constants');
        expect(parsedSubdomainResource.domain).toBe('network');
        expect(parsedSubdomainResource.subdomain).toBe('http');
        expect(parsedSubdomainResource.depth).toBe(3);

        const parsedOverDescriptive = parseStructuredResourceNaming(
            'constants_network_http_request_response_status_code.ts',
        );
        expect(parsedOverDescriptive.isOverDescriptive).toBe(true);
        expect(parsedOverDescriptive.extraParts.length).toBeGreaterThan(0);
    });

    it('separates high vs low risk under tripartite orthogonal calculation', () => {
        const riskHigh = calculateTripartiteRisk(0.9, 0.8, 0.7);
        const riskLow = calculateTripartiteRisk(0.3, 0.2, 0.1);
        expect(riskHigh.risk).toBeGreaterThan(riskLow.risk);
    });

    it('emits NAM-RES-001 through NAM-RES-005 on adversarial candidate resource files', () => {
        const testFiles: CandidateResourceFile[] = [
            {
                filePath: 'src/constants.ts',
                eloc: 800,
                astNodeCount: 2000,
                symbolCount: 120,
                literalCount: 500,
                astDepth: 4,
                language: 'typescript',
                isExecutableLogic: false,
            },
            {
                filePath: 'src/constants_net_http.ts',
                eloc: 4,
                astNodeCount: 10,
                symbolCount: 2,
                literalCount: 4,
                astDepth: 2,
                language: 'typescript',
                isExecutableLogic: false,
            },
            {
                filePath: 'src/constants_net_http_request_response_headers_status_list.ts',
                eloc: 50,
                astNodeCount: 150,
                symbolCount: 10,
                literalCount: 30,
                astDepth: 3,
                language: 'typescript',
                isExecutableLogic: false,
            },
            {
                filePath: 'src/rules_auth.ts',
                eloc: 60,
                astNodeCount: 200,
                symbolCount: 15,
                literalCount: 40,
                astDepth: 3,
                language: 'typescript',
                isExecutableLogic: true,
            },
        ];

        const findings = auditStructuredResourceTopology(testFiles, 1000);
        const ruleIds = new Set(findings.map((finding) => finding.ruleId));

        expect(ruleIds.has('NAM-RES-001')).toBe(true);
        expect(ruleIds.has('NAM-RES-002')).toBe(true);
        expect(ruleIds.has('NAM-RES-003') || ruleIds.has('NAM-RES-004')).toBe(true);
        expect(ruleIds.has('NAM-RES-005')).toBe(true);
    });
});
