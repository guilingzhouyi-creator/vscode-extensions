/**
 * Module: Unit Tests — Data Architecture & Persistence Access Governance
 * File Path: tests/unit/intelligence/data-architecture.test.ts
 * Architecture Role: Verifies data-access rules (`DAT-NPL-001`, `DAT-QRY-001`, `DAT-LAY-001`,
 *     `DAT-RES-001`), inter-procedural `SemanticGraph` N+1 evidence chains, test immunity,
 *     and end-to-end Praxis diff governance integration.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `SemanticGraph`, `analyzeDataArchitectureWithGraph`, `auditDataArchitectureSource`,
 *     and `defaultPraxisGovernanceService`.
 * Responsibilities:
 *     1. Detect direct loop N+1 queries and indirect SemanticGraph 3-step N+1 chains;
 *     2. Detect online-controller unbounded queries while keeping unit tests immune;
 *     3. Detect leaky driver calls in domain services and dangling resource registrations;
 *     4. Verify Praxis `reviewDiff` L3A escalation on N+1 defects vs clean batch queries.
 * Exit Semantics & Design Rationale: Pure in-memory source and graph assertions.
 */

import { describe, expect, it } from 'vitest';
import {
    analyzeDataArchitectureWithGraph,
    auditDataArchitectureSource,
} from '../../../src/core/intelligence/dataArchitecture';
import { defaultPraxisGovernanceService } from '../../../src/core/praxis/diffGovernance';
import { SemanticGraph } from '../../../src/core/semantic/semanticGraph';
import type { SemanticNode, SemanticNodeKind } from '../../../src/core/semantic/types';

interface MethodNodeSpec {
    id: string;
    name: string;
    file: string;
    startLine: number;
    endLine: number;
}

/** Construct a typed method SemanticNode matching SemanticGraph N+1 inputs. */
function makeMethodNode(spec: MethodNodeSpec): SemanticNode {
    return {
        id: spec.id,
        language: 'typescript',
        kind: 'method' as SemanticNodeKind,
        name: spec.name,
        location: {
            file: spec.file,
            start: { line: spec.startLine, column: 5 },
            end: { line: spec.endLine, column: 5 },
        },
    };
}

describe('Data architecture N+1 queries and inter-procedural graph chains', () => {
    it('detects direct loop N+1 query (DAT-NPL-001) at error severity', () => {
        const directCode = [
            'export class OrderService {',
            '    public processOrders(orderIds: string[]): void {',
            '        for (const id of orderIds) {',
            '            const order = this.orderRepo.findById(id);',
            '        }',
            '    }',
            '}',
        ].join('\n');
        const nPlusOne = auditDataArchitectureSource(
            'src/services/orderService.ts',
            directCode,
        ).filter((issue) => issue.rule === 'DAT-NPL-001');
        expect(nPlusOne).toHaveLength(1);
        expect(nPlusOne[0].severity).toBe('error');
    });
});

describe('Data architecture inter-procedural SemanticGraph N+1 chains', () => {
    it('detects indirect inter-procedural N+1 chains via SemanticGraph with 3-step evidence', () => {
        const graph = new SemanticGraph();
        const callerNode = makeMethodNode({
            id: 'typescript:src/services/orderBatch.ts#OrderBatchService.processBatchOrders',
            name: 'processBatchOrders',
            file: 'src/services/orderBatch.ts',
            startLine: 25,
            endLine: 40,
        });
        const middleNode = makeMethodNode({
            id: 'typescript:src/services/userService.ts#UserService.getUserProfile',
            name: 'getUserProfile',
            file: 'src/services/userService.ts',
            startLine: 12,
            endLine: 20,
        });
        const storageNode = makeMethodNode({
            id: 'typescript:src/repositories/userRepository.ts#UserRepository.findById',
            name: 'findById',
            file: 'src/repositories/userRepository.ts',
            startLine: 8,
            endLine: 15,
        });

        graph.addNode(callerNode).addNode(middleNode).addNode(storageNode);
        graph.addEdge({
            id: 'edge:batch-to-service',
            fromNodeId: callerNode.id,
            toNodeId: middleNode.id,
            kind: 'calls',
        });
        graph.addEdge({
            id: 'edge:service-to-repo',
            fromNodeId: middleNode.id,
            toNodeId: storageNode.id,
            kind: 'calls',
        });

        const indirect = analyzeDataArchitectureWithGraph(graph);
        expect(indirect).toHaveLength(1);
        expect(indirect[0].rule).toBe('DAT-NPL-001');
        expect(indirect[0].severity).toBe('error');
        expect(indirect[0].detail.semanticEvidenceChain).toHaveLength(3);
    });
});

describe('Data architecture query bounds, driver leaks, and resource integrity', () => {
    it('flags online unbounded queries (DAT-QRY-001) while keeping tests immune', () => {
        const onlineCode = [
            'export class UserApiController {',
            '    public async listUsers(): Promise<User[]> {',
            '        return this.userRepo.findAll();',
            '    }',
            '}',
        ].join('\n');
        const onlineIssues = auditDataArchitectureSource(
            'src/controllers/userController.ts',
            onlineCode,
        ).filter((issue) => issue.rule === 'DAT-QRY-001');
        expect(onlineIssues).toHaveLength(1);
        expect(onlineIssues[0].severity).toBe('warning');

        const testCode =
            "describe('UserTest', () => { it('loads all', () => { repo.findAll(); }); });";
        const testIssues = auditDataArchitectureSource('tests/unit/user.test.ts', testCode).filter(
            (issue) => issue.rule === 'DAT-QRY-001',
        );
        expect(testIssues).toHaveLength(0);
    });
});

describe('Data architecture driver leaks and resource integrity', () => {
    it('flags leaky driver calls (DAT-LAY-001) and dangling resources (DAT-RES-001)', () => {
        const leakyCode = [
            'export class BillingDomainService {',
            '    public chargeAccount(accountId: string, amount: number): void {',
            "        pool.execute('UPDATE accounts SET balance = balance - $1', [amount]);",
            '    }',
            '}',
        ].join('\n');
        const leaky = auditDataArchitectureSource('src/core/domain/billing.ts', leakyCode).filter(
            (issue) => issue.rule === 'DAT-LAY-001',
        );
        expect(leaky).toHaveLength(1);

        const assetCode = [
            'export class AssetRegistry {',
            '    public registerAll(): void {',
            '        register_resource("hero_sprite", "");',
            '        register_resource("valid_sprite", "res://assets/sprites/valid.png");',
            '        registerResource("dangling_ui", "res://");',
            '    }',
            '}',
        ].join('\n');
        const dangling = auditDataArchitectureSource(
            'src/domains/assets/registry.ts',
            assetCode,
        ).filter((issue) => issue.rule === 'DAT-RES-001');
        expect(dangling).toHaveLength(2);
        expect(dangling[0].severity).toBe('warning');
        expect(dangling[0].message).toContain('hero_sprite');
        expect(dangling[1].message).toContain('dangling_ui');
    });
});

describe('Data architecture Praxis diff governance integration', () => {
    it('escalates N+1 hazards to major_rework_needed and passes clean batch queries', async () => {
        const hazardDiff = {
            kind: 'full' as const,
            filePath: 'src/api/services/invoiceService.ts',
            oldContent: '',
            newContent: [
                'export class InvoiceService {',
                '    public generateInvoices(orders: any[]): void {',
                '        for (const order of orders) {',
                '            const customer = this.customerRepo.findById(order.customerId);',
                '        }',
                '    }',
                '}',
            ].join('\n'),
        };
        const hazardVerdict = await defaultPraxisGovernanceService.reviewDiff(hazardDiff);
        expect(hazardVerdict.issues.some((issue) => issue.rule === 'DAT-NPL-001')).toBe(true);
        expect(hazardVerdict.verdict.status).toBe('major_rework_needed');
        expect(hazardVerdict.verdict.shouldEscalateToL3A).toBe(true);

        const cleanDiff = {
            kind: 'full' as const,
            filePath: 'src/api/services/cleanInvoiceService.ts',
            oldContent: '',
            newContent: [
                'export class CleanInvoiceService {',
                '    public generateInvoices(orders: any[]): void {',
                '        const customerIds = orders.map((order) => order.customerId);',
                '        const customers = this.customerRepo.findByIds(customerIds);',
                '    }',
                '}',
            ].join('\n'),
        };
        const cleanVerdict = await defaultPraxisGovernanceService.reviewDiff(cleanDiff);
        expect(cleanVerdict.issues).toHaveLength(0);
        expect(cleanVerdict.verdict.status).toBe('passed');
    });
});
