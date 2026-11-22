/**
 * Module: Unit Test — Identifier Length & Architectural Decoupling Validation
 * File Path: tests/unit/quality/validate-naming-decoupling-architecture.test.ts
 * Architecture Role: Verifies NamingDecouplingAuditor, NAM-DEC-001 emission,
 *   token segmentation, domain prefix clustering, and quality scoring deduction routing.
 * Dependencies & Triggers: Consumes vitest, NamingDecouplingAuditor, NamingAnalyzer,
 *   and DIMENSION_RULES; executed via `vitest run` or `test-parallel` filter
 *   `validate-naming-decoupling-architecture`.
 * Responsibilities:
 *   1. Validate semantic tokenization and threshold gating across naming styles.
 *   2. Validate domain prefix clustering for flat symbol architectures.
 *   3. Validate end-to-end NamingAnalyzer NAM-DEC-001 emission for TypeScript and Python.
 *   4. Validate scoring deduction routing into architectureConsistency and standardization.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import { NamingAnalyzer } from '../../../src/analyzers/naming';
import {
    NamingDecouplingAuditor,
    splitIdentifierTokens,
    type SymbolEntry,
} from '../../../src/core/architecture/naming-decoupling-auditor';
import { NodeKind } from '../../../src/core/ast/multilang';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { getDefaultConfig } from '../../../src/core/config/config';
import {
    ANALYZER_NAMING,
    DEDUCTION_NAMING_DECOUPLING,
    DIMENSION_ARCHITECTURE_CONSISTENCY,
    DIMENSION_STANDARDIZATION,
    RULE_NAM_DEC_001,
} from '../../../src/core/scoring/dimension-literals';
import { DIMENSION_RULES } from '../../../src/core/scoring/dimension-rule-table';
import type { AnalyzerContext, Issue } from '../../../src/core/types';

function createAnalyzerContext(
    filePath: string,
    content: string,
    options: Record<string, unknown> = {},
): AnalyzerContext {
    return {
        filePath,
        content,
        root: { kind: NodeKind.SourceFile, children: [] },
        adapter: new OxcAdapter(),
        config: getDefaultConfig(process.cwd()),
        options,
    };
}

describe('Naming Decoupling Architecture (NAM-DEC-001) Suite', () => {
    it('tokenizes identifiers and gates single-symbol length thresholds', () => {
        const tokensPascal = splitIdentifierTokens(
            'UserAuthenticationSessionTokenValidationServiceManager',
        );
        expect(tokensPascal).toEqual([
            'User',
            'Authentication',
            'Session',
            'Token',
            'Validation',
            'Service',
            'Manager',
        ]);

        const tokensUpper = splitIdentifierTokens(
            'CONFIG_NETWORK_HTTP_REST_API_TIMEOUT_RETRY_INTERVAL_MS',
        );
        expect(tokensUpper).toEqual([
            'CONFIG',
            'NETWORK',
            'HTTP',
            'REST',
            'API',
            'TIMEOUT',
            'RETRY',
            'INTERVAL',
            'MS',
        ]);

        const auditor = new NamingDecouplingAuditor();

        const typeFinding = auditor.auditIdentifier(
            'UserAuthenticationSessionTokenValidationServiceManager',
            'class',
            10,
            1,
        );
        expect(typeFinding).not.toBeNull();
        expect(typeFinding?.severity).toBe('error');
        expect(typeFinding?.suggestedDomainDirectory).toContain('domain/');
        expect(typeFinding?.actionableProposal.action).toBe('decompose_module');
        expect(typeFinding?.actionableProposal.rule).toBe(RULE_NAM_DEC_001);

        const constFinding = auditor.auditIdentifier(
            'CONFIG_NETWORK_HTTP_REST_API_TIMEOUT_RETRY_INTERVAL_MS',
            'constant',
            20,
            1,
        );
        expect(constFinding).not.toBeNull();
        expect(constFinding?.actionableProposal.suggestedSymbol.length).toBeLessThan(
            constFinding?.symbol.length ?? 0,
        );

        expect(auditor.auditIdentifier('TokenValidator', 'class', 1, 1)).toBeNull();
        expect(auditor.auditIdentifier('retryCount', 'variable', 2, 1)).toBeNull();
    });

    it('detects domain prefix clustering for flat architectures >= 4 symbols', () => {
        const auditor = new NamingDecouplingAuditor();

        const flatSymbols: SymbolEntry[] = [
            { name: 'PlayerInventoryEquipmentSlot', kind: 'class', line: 10, column: 1 },
            { name: 'PlayerInventoryEquipmentBag', kind: 'class', line: 20, column: 1 },
            { name: 'PlayerInventoryEquipmentManager', kind: 'class', line: 30, column: 1 },
            { name: 'PlayerInventoryEquipmentItem', kind: 'class', line: 40, column: 1 },
            { name: 'RegularGameEngine', kind: 'class', line: 50, column: 1 },
        ];

        const clusterFindings = auditor.auditClusters(flatSymbols);
        expect(clusterFindings).toHaveLength(4);

        for (const finding of clusterFindings) {
            expect(finding.reason).toBe('domain_prefix_clustering');
            const rawTokens = finding.suggestedDomainDirectory.toLowerCase().split(/[/\\]+/);
            const pathTokens = new Set(rawTokens.filter(Boolean));
            expect(pathTokens.has('player')).toBe(true);
        }

        const sparseSymbols: SymbolEntry[] = [
            { name: 'PlayerInventoryEquipmentSlot', kind: 'class', line: 10, column: 1 },
            { name: 'PlayerInventoryEquipmentBag', kind: 'class', line: 20, column: 1 },
        ];
        expect(auditor.auditClusters(sparseSymbols)).toHaveLength(0);
    });

    it('emits NAM-DEC-001 in TypeScript AST audit and honors checkDecoupling opt-out', () => {
        const analyzer = new NamingAnalyzer();
        const tsContent = `
export class UserAuthenticationSessionTokenValidationServiceManager {
    public validateToken(): boolean {
        const CONFIG_NETWORK_HTTP_REST_API_TIMEOUT_RETRY_INTERVAL_MS = 30000;
        return true;
    }
}

export class PlayerInventoryEquipmentSlot {}
export class PlayerInventoryEquipmentBag {}
export class PlayerInventoryEquipmentManager {}
export class PlayerInventoryEquipmentItem {}
`;

        const ctx = createAnalyzerContext('src/services/monolith.ts', tsContent);
        const issues = analyzer.analyze(undefined, ctx);
        const decouplingIssues = issues.filter((issue) => issue.rule === 'NAM-DEC-001');

        expect(decouplingIssues.length).toBeGreaterThanOrEqual(2);

        const classIssue = decouplingIssues.find(
            (issue) =>
                issue.detail?.symbol === 'UserAuthenticationSessionTokenValidationServiceManager',
        );
        expect(classIssue).toBeDefined();
        expect(classIssue?.detail?.actionableProposal).toBeDefined();
        expect(classIssue?.detail?.actionableProposal?.action).toBe('decompose_module');

        const disabledIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/services/monolith.ts', tsContent, {
                checkDecoupling: false,
            }),
        );
        const disabledDecoupling = disabledIssues.filter((issue) => issue.rule === 'NAM-DEC-001');
        expect(disabledDecoupling).toHaveLength(0);
    });

    it('emits NAM-DEC-001 for excessively long identifiers in Python source', () => {
        const analyzer = new NamingAnalyzer();
        const pyContent = `
class UserAuthenticationSessionTokenValidationServiceManager:
    pass

CONFIG_NETWORK_HTTP_REST_API_TIMEOUT_RETRY_INTERVAL_MS = 5000
`;

        const ctx = createAnalyzerContext('src/services/auth_service.py', pyContent);
        const issues = analyzer.analyze(undefined, ctx);
        const decouplingIssues = issues.filter((issue) => issue.rule === 'NAM-DEC-001');

        expect(decouplingIssues.length).toBeGreaterThanOrEqual(2);
        expect(decouplingIssues[0].rule).toBe('NAM-DEC-001');
    });

    it('routes NAM-DEC-001 deductions to architectureConsistency and standardization', () => {
        const archRule = DIMENSION_RULES.find(
            (rule) =>
                rule.analyzer === ANALYZER_NAMING &&
                rule.dimension === DIMENSION_ARCHITECTURE_CONSISTENCY,
        );
        expect(archRule).toBeDefined();
        expect(archRule?.points).toBe(DEDUCTION_NAMING_DECOUPLING);

        const sampleDecoupleIssue: Issue = {
            id: `${ANALYZER_NAMING}:${RULE_NAM_DEC_001}:src/a.ts:1`,
            rule: RULE_NAM_DEC_001,
            analyzer: ANALYZER_NAMING,
            severity: 'error',
            message: 'Excessive identifier length suggests architectural decomposition',
            location: {
                file: 'src/a.ts',
                start: { line: 1, column: 1 },
                end: { line: 1, column: 1 },
            },
            detail: {},
        };
        expect(archRule?.covers(sampleDecoupleIssue)).toBe(true);

        const stdRule = DIMENSION_RULES.find(
            (rule) =>
                rule.analyzer === ANALYZER_NAMING && rule.dimension === DIMENSION_STANDARDIZATION,
        );
        expect(stdRule).toBeDefined();
    });
});
