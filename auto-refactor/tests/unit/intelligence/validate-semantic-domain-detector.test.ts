/**
 * Module: Unit Test — Cross-File Semantic Domain & Distributed Redundancy Detector
 * File Path: tests/unit/intelligence/validate-semantic-domain-detector.test.ts
 * Architecture Role: Unit suite asserting multi-dimensional semantic fingerprints,
 *   domain divergence vs incidental redundancy discrimination, and CPX-RED-001 emissions.
 * Dependencies & Triggers: Consumes vitest and semantic domain detector modules;
 *   executed via `vitest run` or `test-parallel` filter `validate-semantic-domain-detector`.
 * Responsibilities: Assert semantic similarity across dimensions, cluster detection,
 *   domain divergence rationale, and project-scale elastic redundancy budgeting.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    clusterSemanticDomains,
    computeSemanticSimilarity,
    evaluateDistributedRedundancy,
    evaluateDomainDivergence,
} from '../../../src/core/intelligence/semantic-domain-detector';
import type {
    RoutineSemanticDescriptor,
    SemanticFingerprint,
} from '../../../src/core/intelligence/semantic-similarity';

interface RoutineDescriptorOverrides {
    startLine?: number;
    endLine?: number;
    cc?: number;
    loc?: number;
    fingerprint?: Partial<SemanticFingerprint>;
}

function createRoutineDescriptor(
    id: string,
    name: string,
    filePath: string,
    domainName: string,
    overrides: RoutineDescriptorOverrides = {},
): RoutineSemanticDescriptor {
    const defaultFingerprint: SemanticFingerprint = {
        symbolTokens: new Set(['token', 'data']),
        domainName,
        callInDegree: 2,
        callOutDegree: 1,
        cfgSkeletonHash: 'default-cfg',
        dataFlowStages: ['parse', 'process', 'return'],
        ioShape: { arity: 1, paramTypes: ['unknown'], returnKind: 'scalar' },
        algorithmicSteps: ['step1', 'step2'],
        sideEffectBoundary: 'pure',
        stateOwnership: 'transient',
        callFrequencyHotness: 'request_path',
    };
    const fingerprint: SemanticFingerprint = overrides.fingerprint
        ? { ...defaultFingerprint, ...overrides.fingerprint }
        : defaultFingerprint;
    return {
        id,
        name,
        filePath,
        startLine: overrides.startLine ?? 1,
        endLine: overrides.endLine ?? 30,
        cc: overrides.cc ?? 6,
        loc: overrides.loc ?? 30,
        fingerprint,
    };
}

function createTaxCalculationRoutine(
    id: string,
    name: string,
    filePath: string,
    domainName: string,
    tokens: string[],
    contextType: string,
    overrides: RoutineDescriptorOverrides = {},
): RoutineSemanticDescriptor {
    return createRoutineDescriptor(id, name, filePath, domainName, {
        startLine: overrides.startLine ?? 10,
        endLine: overrides.endLine ?? 40,
        cc: overrides.cc,
        loc: overrides.loc,
        fingerprint: {
            symbolTokens: new Set(tokens),
            callInDegree: 2,
            callOutDegree: 2,
            cfgSkeletonHash: 'cfg-tax-loop-branch',
            dataFlowStages: ['parse_input', 'apply_discount', 'apply_tax', 'round_result'],
            ioShape: {
                arity: 2,
                paramTypes: [contextType, 'TaxRateConfig'],
                returnKind: 'composite',
            },
            algorithmicSteps: ['validate_rate', 'calc_discount', 'calc_tax', 'normalize_cents'],
            ...overrides.fingerprint,
        },
    });
}

function createStateRoutine(
    id: string,
    name: string,
    filePath: string,
    domainName: string,
    stage: string,
    overrides: RoutineDescriptorOverrides = {},
): RoutineSemanticDescriptor {
    return createRoutineDescriptor(id, name, filePath, domainName, {
        endLine: 20,
        cc: 3,
        loc: 20,
        ...overrides,
        fingerprint: {
            symbolTokens: new Set(['cache', 'state']),
            callInDegree: 1,
            callOutDegree: 0,
            cfgSkeletonHash: 'hash-state',
            dataFlowStages: [stage],
            ioShape: { arity: 0, paramTypes: [], returnKind: 'scalar' },
            algorithmicSteps: ['read_state'],
            ...overrides.fingerprint,
        },
    });
}

describe('Semantic Domain & Distributed Redundancy Detector Suite', () => {
    it('distinguishes homologous routines from unrelated network polling across 9 dimensions', () => {
        const routineA = createTaxCalculationRoutine(
            'routine-order-calc',
            'calculateTaxAndDiscount',
            'src/billing/tax.ts',
            'billing',
            ['tax', 'discount', 'subtotal', 'currency', 'rate'],
            'OrderContext',
            { fingerprint: { callInDegree: 3 } },
        );

        const routineB = createTaxCalculationRoutine(
            'routine-checkout-calc',
            'computeCheckoutTotals',
            'src/checkout/totals.ts',
            'checkout',
            ['tax', 'discount', 'subtotal', 'currency', 'amount'],
            'CartContext',
            { startLine: 15, endLine: 45, cc: 7 },
        );

        const routineC = createRoutineDescriptor(
            'routine-socket-poll',
            'pollSocketEvents',
            'src/network/poller.ts',
            'network',
            {
                startLine: 50,
                endLine: 90,
                cc: 12,
                loc: 40,
                fingerprint: {
                    symbolTokens: new Set(['socket', 'epoll', 'buffer', 'fd', 'timeout']),
                    callInDegree: 1,
                    callOutDegree: 5,
                    cfgSkeletonHash: 'cfg-poll-loop',
                    dataFlowStages: ['wait_event', 'drain_buffer', 'dispatch_packet'],
                    ioShape: { arity: 1, paramTypes: ['SocketFd'], returnKind: 'collection' },
                    algorithmicSteps: ['epoll_wait', 'check_errno', 'read_bytes'],
                    sideEffectBoundary: 'io_async',
                    stateOwnership: 'scoped',
                    callFrequencyHotness: 'hot_loop',
                },
            },
        );

        const simAB = computeSemanticSimilarity(routineA, routineB);
        const simAC = computeSemanticSimilarity(routineA, routineC);

        expect(simAB).toBeGreaterThanOrEqual(0.75);
        expect(simAC).toBeLessThanOrEqual(0.25);
    });

    it('clusters cross-file homologous validation routines into one semantic domain', () => {
        const sharedAuthFp: Partial<SemanticFingerprint> = {
            symbolTokens: new Set(['user', 'token', 'auth', 'expire']),
            callInDegree: 2,
            callOutDegree: 1,
            cfgSkeletonHash: 'auth-hash',
            dataFlowStages: ['parse', 'validate', 'return'],
            ioShape: { arity: 1, paramTypes: ['string'], returnKind: 'scalar' },
            algorithmicSteps: ['validate_token', 'check_expiry'],
        };
        const clusterRoutines = [
            createRoutineDescriptor('r1', 'validateAlphaUser', 'src/auth/alpha.ts', 'auth', {
                endLine: 25,
                cc: 4,
                loc: 25,
                fingerprint: sharedAuthFp,
            }),
            createRoutineDescriptor('r2', 'validateBetaUser', 'src/users/beta.ts', 'users', {
                endLine: 25,
                cc: 4,
                loc: 25,
                fingerprint: sharedAuthFp,
            }),
        ];

        const clusters = clusterSemanticDomains(clusterRoutines, 0.7);
        expect(clusters).toHaveLength(1);
        expect(clusters[0].routines).toHaveLength(2);
        expect(clusters[0].primaryCategory).toBe('validation');
    });

    it('identifies legitimate domain divergence when lifecycle or side-effect boundaries differ', () => {
        const divergentCluster = [
            createStateRoutine('d1', 'getCacheState', 'src/cache/state.ts', 'cache', 'read'),
            createStateRoutine('d2', 'writeGlobalState', 'src/global/state.ts', 'global', 'write', {
                fingerprint: {
                    sideEffectBoundary: 'stateful',
                    stateOwnership: 'global_singleton',
                    callFrequencyHotness: 'cold_batch',
                },
            }),
        ];

        const divergenceCheck = evaluateDomainDivergence(divergentCluster);
        expect(divergenceCheck.isDivergence).toBe(true);
        expect(divergenceCheck.reason).toContain('lifecycle');
    });

    it('flags distributed redundancy budget violations and emits CPX-RED-001', () => {
        const vatFp: Partial<SemanticFingerprint> = {
            symbolTokens: new Set(['vat', 'calc', 'rate', 'price', 'cents']),
            callInDegree: 2,
            callOutDegree: 1,
            cfgSkeletonHash: 'vat-calc-cfg',
            dataFlowStages: ['input', 'rate', 'calc', 'round'],
            ioShape: { arity: 2, paramTypes: ['number', 'number'], returnKind: 'scalar' },
            algorithmicSteps: ['validate', 'compute', 'round'],
        };
        const redundantRoutines = [
            createRoutineDescriptor(
                'red-1',
                'computeInvoiceVat',
                'src/invoicing/vat.ts',
                'invoicing',
                {
                    startLine: 10,
                    endLine: 60,
                    cc: 12,
                    loc: 50,
                    fingerprint: vatFp,
                },
            ),
            createRoutineDescriptor('red-2', 'calculateQuoteVat', 'src/quoting/vat.ts', 'quoting', {
                startLine: 10,
                endLine: 60,
                cc: 12,
                loc: 50,
                fingerprint: vatFp,
            }),
            createRoutineDescriptor('red-3', 'evaluateOrderVat', 'src/orders/vat.ts', 'orders', {
                startLine: 10,
                endLine: 60,
                cc: 12,
                loc: 50,
                fingerprint: vatFp,
            }),
        ];

        const result = evaluateDistributedRedundancy(redundantRoutines, 300, {
            redundancyBudgetCC: 15,
        });

        expect(result.isBudgetExceeded).toBe(true);
        expect(result.issues.length).toBeGreaterThanOrEqual(1);
        expect(result.issues[0].rule).toBe('CPX-RED-001');
        expect(result.distributedRedundancyScore).toBe(24);
    });
});
