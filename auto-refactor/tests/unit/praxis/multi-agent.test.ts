/**
 * Module: Unit Test — Multi-Agent Governance Mode Suite
 * File Path: tests/unit/praxis/multi-agent.test.ts
 * Architecture Role: Verifies multi-agent change attribution, cross-agent architectural collision
 *   detection (`GOV-AGN-001`), intent conflict detection, duplicate work blast radius matrix,
 *   patch arbitration ranking, and Praxis multi-agent governance service facade contracts.
 * Dependencies & Triggers: Vitest; imports multi-agent trajectory and Praxis governance APIs.
 * Responsibilities:
 *   1. Assert per-agent revision attribution and resolved-issue tracking;
 *   2. Assert circular dependency collision emits `GOV-AGN-001` registered in Layer 1;
 *   3. Assert reintroduced defects and eroded defensive guards across concurrent patches;
 *   4. Assert duplicate work Jaccard overlap, PatchArbiter ranking, and Praxis facade contracts.
 * Exit Semantics & Design Rationale: Pure in-memory unit checks across all 6 governance gates.
 */

import { expect, test } from 'vitest';
import {
    AgentAttributionTracker,
    AgentCollisionDetector,
    DEFAULT_QUALITY_WEIGHTS,
    DuplicateWorkAuditor,
    IntentConflictDetector,
    MultiAgentCoordinator,
    PatchArbiter,
    classifyRuleLayer,
    createMultiAgentGovernanceService,
    defaultMultiAgentCoordinator,
    defaultPraxisMultiAgentGovernanceService,
    getRule,
    type AgentPatchSlice,
    type FileRevision,
    type QualityDimension,
    type QualityScoreBreakdown,
} from '../../../src/api';

function makeRevisionScore(
    compositeScore: number,
    overrides: Partial<Record<QualityDimension, number>> = {},
): QualityScoreBreakdown {
    const base = compositeScore;
    return {
        compositeScore,
        grade: compositeScore >= 90 ? 'A+' : 'A',
        confidence: 0.9,
        indices: {
            architectureConsistency: base,
            semanticPurity: base,
            codeSecurity: base,
            performanceEfficiency: base,
            standardization: base,
            modernity: base,
            maintainability: base,
            commentQuality: base,
            duplication: base,
            techDebtRisk: base,
            ...overrides,
        },
        weights: { ...DEFAULT_QUALITY_WEIGHTS },
        rationales: [],
        evaluatedAt: 1_760_000_000_000,
    };
}

function makePatchSlice(
    overrides: Partial<AgentPatchSlice> &
        Pick<AgentPatchSlice, 'agentUid' | 'patchId' | 'filePath'>,
): AgentPatchSlice {
    return {
        timestamp: 1000,
        addedLines: 10,
        deletedLines: 0,
        ...overrides,
    };
}

test('computes multi-agent change attribution and resolved issue velocity across revisions', () => {
    const tracker = new AgentAttributionTracker();
    const revisions: FileRevision[] = [
        {
            revisionId: 'rev-0',
            timestamp: 1000,
            agentUid: 'agent-alpha',
            fileHash: 'h0',
            astDigest: 'd0',
            qualityScore: makeRevisionScore(92, {
                standardization: 90,
                maintainability: 90,
                commentQuality: 90,
            }),
            ruleHitIds: ['high-complexity:func1', 'magic-number:line10'],
            diffSummary: { addedLines: 50, deletedLines: 10, modifiedDomains: [] },
        },
        {
            revisionId: 'rev-1',
            timestamp: 2000,
            agentUid: 'agent-beta',
            fileHash: 'h1',
            astDigest: 'd1',
            qualityScore: makeRevisionScore(96, { standardization: 95, maintainability: 95 }),
            ruleHitIds: ['magic-number:line10'],
            diffSummary: { addedLines: 20, deletedLines: 30, modifiedDomains: [] },
        },
        {
            revisionId: 'rev-2',
            timestamp: 3000,
            agentUid: 'agent-alpha',
            fileHash: 'h2',
            astDigest: 'd2',
            qualityScore: makeRevisionScore(98),
            ruleHitIds: [],
            diffSummary: { addedLines: 15, deletedLines: 5, modifiedDomains: [] },
        },
    ];

    const attributions = tracker.computeFromRevisions('src/core/model.ts', revisions);
    const alpha = attributions['agent-alpha'];
    const beta = attributions['agent-beta'];

    expect(alpha).toBeDefined();
    expect(alpha.totalPatches).toBe(2);
    expect(alpha.linesAdded).toBe(65);
    expect(alpha.linesDeleted).toBe(15);
    expect(alpha.filesModified).toHaveLength(1);

    expect(beta).toBeDefined();
    expect(beta.totalPatches).toBe(1);
    expect(beta.linesAdded).toBe(20);
    expect(beta.linesDeleted).toBe(30);
    expect(beta.resolvedIssues).toContain('high-complexity:func1');
});

test('detects cross-agent circular dependency collisions with Layer 1 GOV-AGN-001', () => {
    const detector = new AgentCollisionDetector();
    const patches = [
        makePatchSlice({
            agentUid: 'agent-alpha',
            patchId: 'patch-alpha-1',
            filePath: 'src/domain/user.ts',
            addedLines: 25,
            dependenciesAdded: ['src/domain/order.ts'],
        }),
        makePatchSlice({
            agentUid: 'agent-beta',
            patchId: 'patch-beta-1',
            filePath: 'src/domain/order.ts',
            timestamp: 1001,
            addedLines: 30,
            dependenciesAdded: ['src/domain/user.ts'],
        }),
    ];

    const collisions = detector.detectCollisions(patches);
    expect(collisions).toHaveLength(1);
    expect(collisions[0].kind).toBe('circular_dependency');
    expect(collisions[0].agents).toContain('agent-alpha');
    expect(collisions[0].agents).toContain('agent-beta');
    expect(collisions[0].issue).toMatchObject({
        rule: 'GOV-AGN-001',
        severity: 'error',
        analyzer: 'governance',
    });

    const ruleDef = getRule('GOV-AGN-001');
    expect(ruleDef?.defaultSeverity).toBe('error');
    expect(classifyRuleLayer('GOV-AGN-001')).toBe('layer1_universal');
});

test('detects reintroduced defects across revisions and eroded defensive guards', () => {
    const detector = new IntentConflictDetector();
    const revisions: FileRevision[] = [
        {
            revisionId: 'rev-0',
            timestamp: 100,
            agentUid: 'agent-base',
            fileHash: 'h0',
            astDigest: 'd0',
            qualityScore: makeRevisionScore(85),
            ruleHitIds: ['SEC-001'],
        },
        {
            revisionId: 'rev-1',
            timestamp: 200,
            agentUid: 'agent-alpha',
            fileHash: 'h1',
            astDigest: 'd1',
            qualityScore: makeRevisionScore(95),
            ruleHitIds: [],
        },
        {
            revisionId: 'rev-2',
            timestamp: 300,
            agentUid: 'agent-beta',
            fileHash: 'h2',
            astDigest: 'd2',
            qualityScore: makeRevisionScore(88),
            ruleHitIds: ['SEC-001'],
        },
    ];

    const conflicts = detector.detectReintroducedDefects('src/service/auth.ts', revisions);
    expect(conflicts).toHaveLength(1);
    expect(conflicts[0].kind).toBe('reintroduced_defect');
    expect(conflicts[0].agents).toEqual(['agent-alpha', 'agent-beta']);

    const patchConflicts = detector.detectPatchConflicts([
        makePatchSlice({
            agentUid: 'agent-alpha',
            patchId: 'p-alpha',
            filePath: 'src/core/security.ts',
            timestamp: 500,
            oldContent: 'if (!token) return null;\nreturn token.valid;',
            newContent: 'if (!token) return null;\nreturn token.valid && token.fresh;',
            addedLines: 5,
            deletedLines: 1,
        }),
        makePatchSlice({
            agentUid: 'agent-beta',
            patchId: 'p-beta',
            filePath: 'src/core/security.ts',
            timestamp: 501,
            oldContent: 'if (!token) return null;\nreturn token.valid;',
            newContent: 'return token.valid;',
            addedLines: 1,
            deletedLines: 2,
        }),
    ]);
    expect(patchConflicts.some((conflict) => conflict.kind === 'eroded_guard')).toBe(true);
});

test('identifies duplicate work pairs exceeding Jaccard blast radius overlap threshold', () => {
    const auditor = new DuplicateWorkAuditor();
    const metrics = auditor.auditDuplicateWork(
        [
            makePatchSlice({
                agentUid: 'agent-alpha',
                patchId: 'patch-alpha-dup',
                filePath: 'src/utils/parser.ts',
                addedLines: 20,
                deletedLines: 5,
                importedSymbols: ['TokenStream', 'Lexer'],
                exportedSymbols: ['parseAst'],
            }),
            makePatchSlice({
                agentUid: 'agent-beta',
                patchId: 'patch-beta-dup',
                filePath: 'src/utils/parser.ts',
                timestamp: 1002,
                addedLines: 25,
                deletedLines: 10,
                importedSymbols: ['TokenStream', 'Lexer'],
                exportedSymbols: ['parseAst'],
            }),
            makePatchSlice({
                agentUid: 'agent-gamma',
                patchId: 'patch-gamma-ui',
                filePath: 'src/ui/dashboard.ts',
                timestamp: 1005,
                addedLines: 40,
                importedSymbols: ['Widget'],
                exportedSymbols: ['renderView'],
            }),
        ],
        0.5,
    );

    expect(metrics).toHaveLength(1);
    expect(metrics[0].agentA).toBe('agent-alpha');
    expect(metrics[0].agentB).toBe('agent-beta');
    expect(metrics[0].overlapRatio).toBeGreaterThanOrEqual(0.8);
    expect(metrics[0].commonFiles).toContain('src/utils/parser.ts');
    expect(metrics[0].commonSymbols).toContain('parseAst');
});

test('ranks competing candidate patches by quality and recommends top patch', () => {
    const arbiter = new PatchArbiter();
    const baseFn = 'export function calc(a: number, b: number): number {\n    return a + b;\n}';
    const candidates = arbiter.arbitratePatches([
        makePatchSlice({
            agentUid: 'agent-winner',
            patchId: 'patch-good',
            filePath: 'src/domain/calc.ts',
            oldContent: baseFn,
            newContent:
                'export function calc(a: number, b: number): number {\n' +
                '    if (Number.isNaN(a) || Number.isNaN(b)) return 0;\n' +
                '    return a + b;\n' +
                '}',
            addedLines: 3,
            deletedLines: 1,
            compositeScore: 98,
            ruleHitIds: [],
        }),
        makePatchSlice({
            agentUid: 'agent-mediocre',
            patchId: 'patch-so-so',
            filePath: 'src/domain/calc.ts',
            timestamp: 1001,
            oldContent: baseFn,
            newContent: 'export function calc(a: number, b: number) {\n    return a + b;\n}',
            addedLines: 2,
            deletedLines: 2,
            compositeScore: 75,
            ruleHitIds: ['GOV-TYP-003:a', 'GOV-TYP-003:b'],
        }),
    ]);

    expect(candidates).toHaveLength(2);
    expect(candidates[0]).toMatchObject({
        agentUid: 'agent-winner',
        rank: 1,
        isRecommended: true,
    });
    expect(candidates[1]).toMatchObject({
        agentUid: 'agent-mediocre',
        rank: 2,
        isRecommended: false,
    });
});

test('integrates Praxis MultiAgentGovernanceService and MultiAgentCoordinator contracts', async () => {
    const service = createMultiAgentGovernanceService();
    expect(service).toBeDefined();
    expect(defaultPraxisMultiAgentGovernanceService).toBeDefined();
    expect(new MultiAgentCoordinator()).toBeDefined();

    const collisionRes = await service.reviewMultiAgentPatches([
        makePatchSlice({
            agentUid: 'agent-1',
            patchId: 'p-1',
            filePath: 'src/moduleA.ts',
            timestamp: 100,
            dependenciesAdded: ['src/moduleB.ts'],
        }),
        makePatchSlice({
            agentUid: 'agent-2',
            patchId: 'p-2',
            filePath: 'src/moduleB.ts',
            timestamp: 101,
            dependenciesAdded: ['src/moduleA.ts'],
        }),
    ]);
    expect(collisionRes.verdict).toBe('rejected');
    expect(collisionRes.blockingIssues).toHaveLength(1);
    expect(collisionRes.blockingIssues[0].rule).toBe('GOV-AGN-001');

    const cleanPatches = [
        makePatchSlice({
            agentUid: 'agent-1',
            patchId: 'p-clean-1',
            filePath: 'src/utils/string.ts',
            timestamp: 100,
            addedLines: 5,
            deletedLines: 1,
            dependenciesAdded: [],
        }),
        makePatchSlice({
            agentUid: 'agent-2',
            patchId: 'p-clean-2',
            filePath: 'src/utils/number.ts',
            timestamp: 101,
            addedLines: 5,
            deletedLines: 1,
            dependenciesAdded: [],
        }),
    ];
    const cleanRes = await service.reviewMultiAgentPatches(cleanPatches);
    expect(cleanRes.verdict).toBe('approved');
    expect(cleanRes.blockingIssues).toHaveLength(0);
    expect(defaultMultiAgentCoordinator.coordinate(cleanPatches).verdict).toBe('clean');
});
