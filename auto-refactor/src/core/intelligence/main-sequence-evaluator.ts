/**
 * Module: Core Intelligence — Main Sequence Distance & Propagation Cost Evaluator
 * File Path: src/core/intelligence/main-sequence-evaluator.ts
 * Architecture Role: Evaluates Uncle Bob's Abstractness-Instability Main Sequence
 *   and MacCormack's architectural Propagation Cost (transitive closure model).
 * Dependencies & Triggers: Consumed by ArchitectureAnalyzer, CodeQualityScorer, and CI gates;
 *   delegates Warshall transitive closure (>= 12 nodes) to nativeCore with TS fallback.
 * Responsibilities:
 *   1. Calculate Afferent Coupling (Ca), Efferent Coupling (Ce), and Instability (I);
 *   2. Calculate Abstractness (A) and normalized Distance from Main Sequence (D = |A + I - 1|);
 *   3. Classify modules into balanced, Zone of Pain, or Zone of Uselessness;
 *   4. Compute system-wide and node-level transitive closure propagation cost (PC).
 * Exit Semantics & Design Rationale: Pure in-memory calculations; deterministic Warshall
 *   transitive closure; zero transient allocations in hot loops.
 */

import { computeWarshallTransitiveClosure } from '../algorithms/graph';
import { nativeCore } from '../native';

/** Measured N-API crossover: JS beats ~0.7us FFI boundary for N < 12; Rust wins for N >= 12. */
const WARSHALL_NATIVE_MIN_NODES = 12;

/**
 * Architectural classification zone along Uncle Bob's Main Sequence.
 */
export type MainSequenceZone = 'balanced' | 'zone_of_pain' | 'zone_of_uselessness';

/**
 * Metric outcomes for a single module evaluated on the Main Sequence.
 */
export interface ModuleMainSequenceMetric {
    /** Afferent coupling (incoming dependencies from outside) */
    readonly afferentCoupling: number;
    /** Efferent coupling (outgoing dependencies to outside) */
    readonly efferentCoupling: number;
    /** Instability ratio I = Ce / (Ca + Ce) in [0.0, 1.0] */
    readonly instability: number;
    /** Abstractness ratio A = Na / Nc in [0.0, 1.0] */
    readonly abstractness: number;
    /** Normalized distance from main sequence D = |A + I - 1| in [0.0, 1.0] */
    readonly distance: number;
    /** Classification zone based on distance and quadrant */
    readonly zone: MainSequenceZone;
    /** Actionable refactoring guidance */
    readonly recommendation?: string;
}

/**
 * Input node descriptor for evaluating Main Sequence balance.
 */
export interface ModuleCouplingInput {
    readonly afferentCoupling: number;
    readonly efferentCoupling: number;
    readonly abstractTypesCount: number;
    readonly concreteTypesCount: number;
}

/**
 * Propagation Cost outcome across an architectural dependency network.
 */
export interface PropagationCostOutcome {
    /** Total number of nodes evaluated */
    readonly nodeCount: number;
    /** Global propagation cost PC in [1/N, 1.0] */
    readonly propagationCost: number;
    /** Average transitive fan-in across nodes */
    readonly averageBlastRadius: number;
    /** Whether network exhibits architectural hyper-coupling (PC > 0.40) */
    readonly isHyperCoupled: boolean;
    /** Per-node blast radius ratio indexed by node index */
    readonly nodeBlastRadii: readonly number[];
}

const MAIN_SEQUENCE_DISTANCE_THRESHOLD = 0.5;
const HYPER_COUPLED_THRESHOLD = 0.4;

/**
 * Calculates Uncle Bob's Main Sequence metrics for a single module.
 *
 * @param input - Module coupling and type counts.
 * @returns Evaluated Main Sequence outcome.
 */
export function evaluateModuleMainSequence(input: ModuleCouplingInput): ModuleMainSequenceMetric {
    const totalCoupling = input.afferentCoupling + input.efferentCoupling;
    const instability =
        totalCoupling > 0 ? +(input.efferentCoupling / totalCoupling).toFixed(4) : 0.0;

    const totalTypes = input.abstractTypesCount + input.concreteTypesCount;
    const abstractness = totalTypes > 0 ? +(input.abstractTypesCount / totalTypes).toFixed(4) : 0.0;

    const rawDistance = Math.abs(abstractness + instability - 1.0);
    const distance = +rawDistance.toFixed(4);

    const zone = classifyMainSequenceZone(abstractness, instability, distance);
    const recommendation = generateZoneRecommendation(zone, abstractness, instability, distance);

    return Object.freeze({
        afferentCoupling: input.afferentCoupling,
        efferentCoupling: input.efferentCoupling,
        instability,
        abstractness,
        distance,
        zone,
        recommendation,
    });
}

/**
 * Classifies the quadrant zone along the Main Sequence.
 *
 * @param abstractness - A ratio [0.0, 1.0].
 * @param instability - I ratio [0.0, 1.0].
 * @param distance - D ratio [0.0, 1.0].
 * @returns Zone classification.
 */
export function classifyMainSequenceZone(
    abstractness: number,
    instability: number,
    distance: number,
): MainSequenceZone {
    if (distance <= MAIN_SEQUENCE_DISTANCE_THRESHOLD) {
        return 'balanced';
    }
    if (abstractness < 0.5 && instability < 0.5) {
        return 'zone_of_pain';
    }
    if (abstractness > 0.5 && instability > 0.5) {
        return 'zone_of_uselessness';
    }
    return 'balanced';
}

/**
 * Generates an actionable guidance message based on zone classification.
 *
 * @param zone - Architectural zone.
 * @param abstractness - A ratio.
 * @param instability - I ratio.
 * @param distance - D ratio.
 * @returns Optional recommendation string.
 */
export function generateZoneRecommendation(
    zone: MainSequenceZone,
    abstractness: number,
    instability: number,
    distance: number,
): string | undefined {
    if (zone === 'zone_of_pain') {
        return (
            `Module is in the Zone of Pain (D=${distance}, A=${abstractness}, I=${instability}). ` +
            `It is concrete and heavily depended upon, making changes rigid and volatile. ` +
            `Introduce abstract interfaces or facade boundaries to invert dependencies.`
        );
    }
    if (zone === 'zone_of_uselessness') {
        return (
            `Module is in the Zone of Uselessness (D=${distance}, A=${abstractness}, I=${instability}). ` +
            `It is overly abstract with few external dependents, indicating speculative generality. ` +
            `Collapse unnecessary interfaces or merge with concrete implementations.`
        );
    }
    return undefined;
}

/**
 * Computes each node's blast radius: the share of nodes that transitively reach it.
 *
 * The docblock above this one describes Propagation Cost and belongs to the caller that assembles
 * the closure; keeping it here made the names disagree with the signature.
 *
 * @param closure - Flat row-major NxN transitive-closure matrix (1 = source reaches target).
 * @param nodeCount - Number of nodes N.
 * @returns One ratio per node, each the dependent share rounded to four decimals.
 */
function computeNodeBlastRadii(closure: Uint8Array, nodeCount: number): number[] {
    const nodeBlastRadii = new Array<number>(nodeCount);
    for (let target = 0; target < nodeCount; target++) {
        let dependentsCount = 0;
        for (let source = 0; source < nodeCount; source++) {
            if (closure[source * nodeCount + target] === 1) {
                dependentsCount++;
            }
        }
        nodeBlastRadii[target] = +(dependentsCount / nodeCount).toFixed(4);
    }
    return nodeBlastRadii;
}

/**
 * Executes Warshall transitive closure on a pre-validated 0/1 NxN buffer, routing N >= 12
 * to the Rust ops-graph N-API kernel with fail-safe fallback to the TypeScript reference.
 *
 * @param closure - Zero-initialized flat NxN 0/1 buffer of exact length nodeCount * nodeCount.
 * @param nodeCount - Positive matrix dimension N.
 * @returns Closure buffer containing transitive reachability.
 */
function executeWarshallClosure(closure: Uint8Array, nodeCount: number): Uint8Array {
    const canUseNative =
        Number.isInteger(nodeCount) &&
        nodeCount >= WARSHALL_NATIVE_MIN_NODES &&
        nodeCount <= 0xffffffff &&
        closure.length === nodeCount * nodeCount;
    if (!canUseNative) {
        return computeWarshallTransitiveClosure(closure, nodeCount);
    }
    try {
        const nativeResult = nativeCore.computeWarshallTransitiveClosure(closure, nodeCount);
        if (nativeResult.length === closure.length) {
            return nativeResult;
        }
        return computeWarshallTransitiveClosure(closure, nodeCount);
    } catch {
        return computeWarshallTransitiveClosure(closure, nodeCount);
    }
}

/**
 * Evaluates MacCormack (2006) Propagation Cost (PC) from an architectural dependency matrix.
 *
 * @param adjacencyMatrix - Flat row-major NxN matrix (1 = direct dependency from i to j).
 * @param nodeCount - Number of nodes N.
 * @returns Propagation Cost outcome.
 */
export function computePropagationCost(
    adjacencyMatrix: readonly (readonly number[])[],
    nodeCount: number,
): PropagationCostOutcome {
    if (nodeCount <= 0 || adjacencyMatrix.length === 0) {
        return Object.freeze({
            nodeCount: 0,
            propagationCost: 0.0,
            averageBlastRadius: 0.0,
            isHyperCoupled: false,
            nodeBlastRadii: Object.freeze([]),
        });
    }

    const closure = new Uint8Array(nodeCount * nodeCount);

    // Initialize closure with identity and direct edges
    for (let i = 0; i < nodeCount; i++) {
        closure[i * nodeCount + i] = 1;
        const row = adjacencyMatrix[i];
        if (!row) {
            continue;
        }
        for (let j = 0; j < nodeCount; j++) {
            if (row[j]) {
                closure[i * nodeCount + j] = 1;
            }
        }
    }

    // Warshall's algorithm for transitive reachability
    const resolvedClosure = executeWarshallClosure(closure, nodeCount);

    const nodeBlastRadii = computeNodeBlastRadii(resolvedClosure, nodeCount);

    let totalReachablePairs = 0;
    for (let idx = 0; idx < nodeCount * nodeCount; idx++) {
        totalReachablePairs += resolvedClosure[idx];
    }

    const totalPossiblePairs = nodeCount * nodeCount;
    const propagationCost = +(totalReachablePairs / totalPossiblePairs).toFixed(4);
    const averageBlastRadius = +(totalReachablePairs / (nodeCount * nodeCount)).toFixed(4);
    const isHyperCoupled = propagationCost > HYPER_COUPLED_THRESHOLD;

    return Object.freeze({
        nodeCount,
        propagationCost,
        averageBlastRadius,
        isHyperCoupled,
        nodeBlastRadii: Object.freeze(nodeBlastRadii),
    });
}
