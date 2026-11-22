/**
 * Module: Unit Test — Scalable Architecture End-to-End Pipeline
 * File Path: tests/unit/architecture/scalable-e2e.test.ts
 * Architecture Role: Verifies AgentQuotaGateway leases, 3D TensorPartitioner stratification,
 *   TopologyCacheManager caching/invalidation, RingBufferBus drainage, and All-Reduce convergence.
 * Dependencies & Triggers: Vitest; imports scheduler and tensor orchestrator APIs from `src/api`.
 * Responsibilities:
 *   1. Assert quota registration and clean zero-leak lease release after orchestration;
 *   2. Assert multi-partition audit execution, deduplicated findings, and cycle detection;
 *   3. Assert warm context cache hits on repeat generation and miss reset on generation bump.
 * Exit Semantics & Design Rationale: Pure in-memory end-to-end orchestration harness.
 */

import { expect, test } from 'vitest';
import {
    AgentQuotaGateway,
    SparseOrchestrator,
    TaskPriority,
    TensorPartitioner,
    TopologyCacheManager,
    type Issue,
} from '../../../src/api';

function buildFixtureCorpus(): {
    files: string[];
    contentsByFile: Map<string, string>;
    edges: Array<[string, string]>;
} {
    const files = [
        'src/core/models/user.ts',
        'src/core/services/user-service.ts',
        'src/core/controllers/user-controller.ts',
        'src/api/auth.ts',
        'src/api/gateway.ts',
    ];
    const contentsByFile = new Map<string, string>([
        [
            'src/core/models/user.ts',
            'export interface User { id: string; name: string; }\nexport const TOKEN_KEY = "SECRET";',
        ],
        [
            'src/core/services/user-service.ts',
            'import { User } from "../models/user";\nexport function getUser(): User { return { id: "1", name: "Alice" }; }',
        ],
        [
            'src/core/controllers/user-controller.ts',
            'import { getUser } from "../services/user-service";\nexport function handleReq() { return getUser(); }',
        ],
        [
            'src/api/auth.ts',
            'import { handleReq } from "../core/controllers/user-controller";\nexport const TOKEN_KEY = "OTHER_SECRET";',
        ],
        [
            'src/api/gateway.ts',
            'import { handleReq } from "../core/controllers/user-controller";\nexport function route() { return handleReq(); }',
        ],
    ]);
    const edges: Array<[string, string]> = [
        ['src/core/controllers/user-controller.ts', 'src/core/services/user-service.ts'],
        ['src/core/services/user-service.ts', 'src/core/models/user.ts'],
        ['src/api/auth.ts', 'src/core/controllers/user-controller.ts'],
        ['src/api/gateway.ts', 'src/core/controllers/user-controller.ts'],
        ['src/core/models/user.ts', 'src/core/controllers/user-controller.ts'],
    ];
    return { files, contentsByFile, edges };
}

function createConfiguredOrchestrator(): {
    orchestrator: SparseOrchestrator;
    quotaGateway: AgentQuotaGateway;
} {
    const quotaGateway = new AgentQuotaGateway();
    quotaGateway.registerAgent('agent-frontend-1', 'interactive', {
        maxConcurrentTasks: 5,
        tokensPerMinute: 600,
    });
    quotaGateway.registerAgent('agent-refactor-1', 'batch', {
        maxConcurrentTasks: 3,
        tokensPerMinute: 120,
    });

    const orchestrator = new SparseOrchestrator({
        tensorPartitioner: new TensorPartitioner(10),
        topologyCache: new TopologyCacheManager(50),
        quotaGateway,
    });
    orchestrator.setAuditExecutor(async (file, content): Promise<Issue[]> => {
        if (!content.includes('TOKEN_KEY')) return [];
        return [
            {
                id: `security:token-key:${file}:2`,
                analyzer: 'security',
                rule: 'hardcoded-secret',
                severity: 'error',
                message: 'Hardcoded secret token found',
                location: { file, start: { line: 2, column: 1 }, end: { line: 2, column: 20 } },
                detail: { token: 'TOKEN_KEY' },
            },
        ];
    });
    return { orchestrator, quotaGateway };
}

test('orchestrates tensor partitioning, All-Reduce convergence, quota release, and warm caching', async () => {
    const { orchestrator, quotaGateway } = createConfiguredOrchestrator();
    const { files, contentsByFile, edges } = buildFixtureCorpus();
    const firstResult = await orchestrator.orchestrate(files, contentsByFile, {
        agentUid: 'agent-frontend-1',
        analysisGeneration: 'scalable-fixture-v1',
        priority: TaskPriority.HIGH,
        enableTensorPartitioning: true,
        enableSecondaryCheck: true,
        dependencyEdges: edges,
    });

    expect(firstResult.totalFiles).toBe(files.length);
    expect(firstResult.partitionCount).toBeGreaterThanOrEqual(2);
    expect(firstResult.findings.length).toBeGreaterThanOrEqual(2);
    expect(firstResult.convergedResult).toBeDefined();
    expect(firstResult.convergedResult?.issuesCount).toBe(firstResult.findings.length);
    const cycles = firstResult.circularDependencies ?? [];
    expect(cycles.length).toBeGreaterThanOrEqual(1);
    expect(cycles[0]).toContain('src/core/models/user.ts');
    expect(cycles[0]).toContain('src/core/controllers/user-controller.ts');

    const agentMetrics = quotaGateway.getMetrics('agent-frontend-1');
    expect(agentMetrics?.activeLeases).toBe(0);
    expect(agentMetrics?.totalGranted).toBe(1);

    const secondResult = await orchestrator.orchestrate(files, contentsByFile, {
        agentUid: 'agent-frontend-1',
        analysisGeneration: 'scalable-fixture-v1',
        priority: TaskPriority.NORMAL,
        enableTensorPartitioning: true,
        enableSecondaryCheck: true,
        dependencyEdges: edges,
    });
    expect(secondResult.cacheHits).toBeGreaterThan(0);

    const changedResult = await orchestrator.orchestrate(files, contentsByFile, {
        agentUid: 'agent-frontend-1',
        analysisGeneration: 'scalable-fixture-v2',
        enableTensorPartitioning: false,
        dependencyEdges: edges,
    });
    expect(changedResult.cacheHits).toBe(0);
});
