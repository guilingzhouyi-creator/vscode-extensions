/**
 * Module: Unit Tests — Meta-Architecture & Semantic Topology Governance
 * File Path: tests/unit/architecture/meta-architecture.test.ts
 * Architecture Role: Verifies multi-signal topology role inference, `SemanticArchitectureGraph`
 *     meta-rules (`ARCH-HDL-001`, layering inversion, `ARCH-BND-001`, `ARCH-CFG-001`,
 *     `ARCH-LEAK-001`, global mutable state, self-repo breach), and Praxis diff gating.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `role-inference`, `semantic-architecture-graph`, `meta-architecture-evaluator`,
 *     and `defaultPraxisGovernanceService`.
 * Responsibilities:
 *     1. Verify all 8 topology roles and headless flags across multi-signal inputs;
 *     2. Verify headless purity, layering inversion, and private cross-domain bypasses;
 *     3. Verify config/framework/global-state leaks, self-repo gate, and Praxis L3A blocking.
 * Exit Semantics & Design Rationale: Pure deterministic topology graph and evaluator assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    META_ARCH_RULES,
    defaultMetaArchitectureEvaluator,
} from '../../../src/core/architecture/meta-architecture-evaluator';
import { inferSystemTopologyRole } from '../../../src/core/architecture/role-inference';
import { SemanticArchitectureGraph } from '../../../src/core/architecture/semantic-architecture-graph';
import { defaultPraxisGovernanceService } from '../../../src/core/praxis/diffGovernance';

const TOPOLOGY_ROLE_CASES = [
    {
        file: 'src/domain/user.ts',
        imports: [],
        content: '// Pure domain model',
        expectedRole: 'headless_domain_core',
        expectedHeadless: true,
    },
    {
        file: 'src/custom/payment.ts',
        imports: [],
        content: '/**\n * @role headless_domain_core\n */\nexport class Payment {}',
        expectedRole: 'headless_domain_core',
        expectedHeadless: true,
    },
    {
        file: 'src/database/userRepo.ts',
        imports: ['@prisma/client'],
        content: '',
        expectedRole: 'data_layer',
        expectedHeadless: true,
    },
    {
        file: 'src/network/socketDriver.ts',
        imports: ['net'],
        content: '',
        expectedRole: 'infrastructure',
        expectedHeadless: true,
    },
    {
        file: 'src/parsers/oxcAdapter.ts',
        imports: ['@oxc-parser/core'],
        content: '',
        expectedRole: 'adapter',
        expectedHeadless: true,
    },
    {
        file: 'src/cli/runCmd.ts',
        imports: ['commander'],
        content: '',
        expectedRole: 'application_cli',
        expectedHeadless: false,
    },
    {
        file: 'src/utils/mathUtils.ts',
        imports: [],
        content: '',
        expectedRole: 'shared',
        expectedHeadless: true,
    },
    {
        file: 'src/config/thresholds.ts',
        imports: [],
        content: '',
        expectedRole: 'configuration',
        expectedHeadless: true,
    },
] as const;

describe('Meta-architecture multi-signal topology role inference', () => {
    it.each(TOPOLOGY_ROLE_CASES)(
        'infers $expectedRole for $file',
        ({ file, imports, content, expectedRole, expectedHeadless }) => {
            const inferred = inferSystemTopologyRole(file, [...imports], {
                exports: [],
                content,
            });
            expect(inferred.role).toBe(expectedRole);
            expect(inferred.isHeadless).toBe(expectedHeadless);
        },
    );
});

describe('Meta-architecture headless purity and layering inversion rules', () => {
    it('detects headless purity breaches (ARCH-HDL-001) and unidirectional layer inversions', () => {
        const headlessGraph = SemanticArchitectureGraph.fromFiles([
            {
                filePath: 'src/billing/domain/taxCalculator.ts',
                imports: ['vscode', 'react'],
                exports: ['calculateTax'],
                content: '/** @role headless_domain_core */\nimport * as vscode from "vscode";',
            },
            {
                filePath: 'src/billing/domain/rates.ts',
                imports: [],
                exports: ['TAX_RATES'],
                content: '/** @role headless_domain_core */',
            },
        ]);
        const headlessReport = defaultMetaArchitectureEvaluator.evaluate(headlessGraph);
        expect(headlessReport.passed).toBe(false);
        const hdlIssues = headlessReport.issues.filter(
            (issue) => issue.rule === META_ARCH_RULES.HEADLESS,
        );
        expect(hdlIssues).toHaveLength(2);
        expect(hdlIssues[0].message).toContain('Headless architecture violation');

        const layerGraph = SemanticArchitectureGraph.fromFiles([
            {
                filePath: 'src/order/domain/orderEntity.ts',
                imports: ['src/order/infrastructure/orderDbDriver.ts'],
                exports: ['OrderEntity'],
            },
            {
                filePath: 'src/order/infrastructure/orderDbDriver.ts',
                imports: [],
                exports: ['OrderDbDriver'],
            },
        ]);
        const layerReport = defaultMetaArchitectureEvaluator.evaluate(layerGraph);
        expect(layerReport.passed).toBe(false);
        const layerIssues = layerReport.issues.filter(
            (issue) =>
                issue.rule === META_ARCH_RULES.LAYER_VIOLATION ||
                issue.rule === META_ARCH_RULES.LAYER_INVERSION,
        );
        expect(layerIssues).toHaveLength(1);
        expect(layerIssues[0].message).toContain('boundary breach');
    });
});

describe('Meta-architecture private boundaries, leaks, and self-repo protection', () => {
    it('catches cross-domain private internal bypasses (ARCH-BND-001)', () => {
        const bypassGraph = SemanticArchitectureGraph.fromFiles([
            {
                filePath: 'src/auth/service/loginService.ts',
                imports: ['src/crypto/internal/privateKeyring.ts'],
                exports: ['LoginService'],
            },
            {
                filePath: 'src/crypto/internal/privateKeyring.ts',
                imports: [],
                exports: ['PrivateKeyring'],
            },
        ]);
        const bypassReport = defaultMetaArchitectureEvaluator.evaluate(bypassGraph);
        const bndIssues = bypassReport.issues.filter(
            (issue) => issue.rule === META_ARCH_RULES.BOUNDARY_BYPASS,
        );
        expect(bndIssues).toHaveLength(1);
        expect(bndIssues[0].message).toContain('Cross-domain internal bypass');
    });

    it('flags config/framework/global-state leaks and RULE-META-SELF-VIOLATION', () => {
        const leakGraph = SemanticArchitectureGraph.fromFiles([
            {
                filePath: 'src/inventory/domain/stockModel.ts',
                imports: ['express', 'godot'],
                exports: ['StockModel'],
                hasDirectConfigAccess: true,
                hasGlobalMutableState: true,
            },
        ]);
        const leakReport = defaultMetaArchitectureEvaluator.evaluate(leakGraph);
        expect(
            leakReport.issues.filter((issue) => issue.rule === META_ARCH_RULES.CONFIG_LEAKAGE),
        ).toHaveLength(1);
        expect(
            leakReport.issues.filter((issue) => issue.rule === META_ARCH_RULES.GENERALIZATION_LEAK),
        ).toHaveLength(2);
        expect(
            leakReport.issues.filter((issue) => issue.rule === META_ARCH_RULES.GLOBAL_STATE),
        ).toHaveLength(1);

        const selfGraph = SemanticArchitectureGraph.fromFiles([
            {
                filePath: 'src/core/analysis/myCoreEngine.ts',
                imports: ['vscode'],
                exports: ['MyCoreEngine'],
            },
        ]);
        const selfReport = defaultMetaArchitectureEvaluator.evaluate(selfGraph, {
            isSelfRepo: true,
        });
        const selfIssues = selfReport.issues.filter(
            (issue) => issue.detail?.isSelfViolation === true,
        );
        expect(selfIssues).toHaveLength(1);
        expect(selfIssues[0].message).toContain('RULE-META-SELF-VIOLATION');
    });
});

describe('Meta-architecture Praxis diff governance gate', () => {
    it('blocks domain headless breaches via Praxis diff governance and escalates to L3A', async () => {
        const diffInput = {
            kind: 'full' as const,
            filePath: 'src/core/domain/tradingEngine.ts',
            oldContent: '',
            newContent: [
                "import * as vscode from 'vscode';",
                'export class TradingEngine {',
                '    public executeTrade(): void {',
                '        vscode.window.showInformationMessage("Trade executed");',
                '    }',
                '}',
            ].join('\n'),
        };
        const review = await defaultPraxisGovernanceService.reviewDiff(diffInput, {
            enableArchitectureAudit: true,
            isSelfRepo: true,
        });
        expect(review.verdict.status).toBe('major_rework_needed');
        expect(review.verdict.shouldEscalateToL3A).toBe(true);
    });
});
