/**
 * Module: Core Engine - Praxis Presentation Semantic Correlation
 * File Path: src/core/praxis/presentation/semantic-correlation.ts
 * Architecture Role: Presentation layer semantic deduplication and correlation aggregator
 *   clustering related diagnostics to reduce developer cognitive fatigue.
 * Dependencies & Triggers: Consumes PraxisDiagnosticCard and PraxisPresentationSeverity plus the
 *   overlap topology from ../../rules/overlap-clusters; triggered by PraxisPresentationAdapter
 *   during presentation payload assembly.
 * Responsibilities: Re-export the overlap topology as SEMANTIC_OVERLAP_GROUPS for compatibility;
 *   identify overlapping diagnostic cards at identical file and line coordinates; elect primary
 *   cards by severity; aggregate secondary rule identifiers into correlatedRules metadata.
 * Exit Semantics & Design Rationale: Pure functional transformation with zero engine-level side
 *   effects; guarantees underlying AST scan completeness while presenting cohesive human UI cards.
 *   The cluster table itself is NOT owned here — it is declared once in the rule layer, so the
 *   documented list, the metric and this aggregator share one definition.
 */

import type { PraxisDiagnosticCard, PraxisPresentationSeverity } from './presentation-types';
import { OVERLAP_CLUSTERS, type OverlapClusterDefinition } from '../../rules/overlap-clusters';

/** Total number of declared semantic overlap clusters. */
const CLUSTER_COUNT = OVERLAP_CLUSTERS.length;

/** Pre-indexed map from rule ID to cluster indices for linear bipartite clustering. */
const RULE_TO_CLUSTER_IDS: ReadonlyMap<string, readonly number[]> = (() => {
    const index = new Map<string, number[]>();
    for (let clusterIdx = 0; clusterIdx < OVERLAP_CLUSTERS.length; clusterIdx++) {
        const members = OVERLAP_CLUSTERS[clusterIdx].members;
        for (let m = 0; m < members.length; m++) {
            const ruleId = members[m];
            const existing = index.get(ruleId);
            if (existing) {
                existing.push(clusterIdx);
            } else {
                index.set(ruleId, [clusterIdx]);
            }
        }
    }
    const frozen = new Map<string, readonly number[]>();
    for (const [ruleId, clusterIds] of index.entries()) {
        frozen.set(ruleId, Object.freeze(clusterIds));
    }
    return frozen;
})();

/**
 * Overlap topology re-exported for consumers that only need the declaration.
 *
 * The former shape was an anonymous `Set<string>[]` living in this file, which meant the cluster
 * table had a single consumer and no owner: documentation restated it by hand and nothing could
 * compare the two. The declaration now lives in the rule layer, and this binding keeps the
 * presentation import path stable.
 */
export const SEMANTIC_OVERLAP_GROUPS: ReadonlyArray<ReadonlySet<string>> = Object.freeze(
    OVERLAP_CLUSTERS.map((cluster: OverlapClusterDefinition) => new Set(cluster.members)),
);

/**
 * Resolves numerical priority weight for presentation severities.
 * Priority order: block (4) > warn (3) > info (2) > pass (1).
 *
 * @param severity - Presentation severity level
 * @returns Numerical priority weight
 */
function getSeverityWeight(severity: PraxisPresentationSeverity): number {
    switch (severity) {
        case 'block':
            return 4;
        case 'warn':
            return 3;
        case 'info':
            return 2;
        case 'pass':
            return 1;
        default:
            return 0;
    }
}

/**
 * Traverses disjoint set parent pointers to resolve the cluster root identifier.
 *
 * @param parent - Disjoint set parent index mapping
 * @param idx - Current card index
 * @returns Cluster root index
 */
function findRoot(parent: number[], idx: number): number {
    let curr = idx;
    while (curr !== parent[curr]) {
        parent[curr] = parent[parent[curr]];
        curr = parent[curr];
    }
    return curr;
}

/**
 * Initializes a disjoint set parent index array.
 *
 * @param count - Total number of elements
 * @returns Initialized parent array
 */
function initializeParentArray(count: number): number[] {
    const parent: number[] = new Array<number>(count);
    for (let i = 0; i < count; i++) {
        parent[i] = i;
    }
    return parent;
}

/**
 * Unions two elements in the disjoint set while maintaining smaller root index as parent
 * so cluster ordering and primary card tie-breaking match quadratic traversal.
 */
function unionRoots(parent: number[], idxA: number, idxB: number): void {
    const rootA = findRoot(parent, idxA);
    const rootB = findRoot(parent, idxB);
    if (rootA === rootB) return;
    if (rootA < rootB) {
        parent[rootB] = rootA;
    } else {
        parent[rootA] = rootB;
    }
}

/**
 * First pass of Kudla bipartite clustering: records the first card per cluster and marks
 * clusters containing at least two distinct rule IDs (matching rulesShareCluster semantics).
 */
function detectClusterOverlaps(
    cardsAtLoc: PraxisDiagnosticCard[],
    firstCardByCluster: Int32Array,
    clusterHasOverlap: Uint8Array,
): boolean {
    let hasOverlap = false;
    for (let i = 0; i < cardsAtLoc.length; i++) {
        const clusterIds = RULE_TO_CLUSTER_IDS.get(cardsAtLoc[i].ruleId);
        if (!clusterIds) continue;
        for (let k = 0; k < clusterIds.length; k++) {
            const clusterId = clusterIds[k];
            const firstIdx = firstCardByCluster[clusterId];
            if (firstIdx === -1) {
                firstCardByCluster[clusterId] = i;
            } else if (cardsAtLoc[i].ruleId !== cardsAtLoc[firstIdx].ruleId) {
                clusterHasOverlap[clusterId] = 1;
                hasOverlap = true;
            }
        }
    }
    return hasOverlap;
}

/**
 * Second pass of Kudla bipartite clustering: unions every card in an overlapping cluster
 * directly with the cluster's anchor card in O(k) time.
 */
function unionClusterCards(
    cardsAtLoc: PraxisDiagnosticCard[],
    parent: number[],
    firstCardByCluster: Int32Array,
    clusterHasOverlap: Uint8Array,
): void {
    for (let i = 0; i < cardsAtLoc.length; i++) {
        const clusterIds = RULE_TO_CLUSTER_IDS.get(cardsAtLoc[i].ruleId);
        if (!clusterIds) continue;
        for (let k = 0; k < clusterIds.length; k++) {
            const clusterId = clusterIds[k];
            if (clusterHasOverlap[clusterId] === 1) {
                unionRoots(parent, firstCardByCluster[clusterId], i);
            }
        }
    }
}

/**
 * Elects the primary diagnostic card within a cluster based on severity and original order.
 *
 * @param cluster - Non-empty array of overlapping diagnostic cards
 * @returns Elected primary diagnostic card
 */
function electPrimaryCard(cluster: PraxisDiagnosticCard[]): PraxisDiagnosticCard {
    let primary = cluster[0];
    let maxWeight = getSeverityWeight(primary.severity);

    for (let i = 1; i < cluster.length; i++) {
        const candidate = cluster[i];
        const weight = getSeverityWeight(candidate.severity);
        if (weight > maxWeight) {
            primary = candidate;
            maxWeight = weight;
        }
    }

    return primary;
}

/**
 * Merges a cluster of overlapping cards into a single primary card with correlated rules.
 *
 * @param cluster - Array of overlapping cards (length >= 2)
 * @returns Consolidated primary diagnostic card
 */
function mergeCluster(cluster: PraxisDiagnosticCard[]): PraxisDiagnosticCard {
    const primary = electPrimaryCard(cluster);
    const correlatedRules: string[] = [];
    const seen = new Set<string>();

    for (let i = 0; i < cluster.length; i++) {
        const secondary = cluster[i];
        const rule = secondary.ruleId;
        if (secondary !== primary && rule !== primary.ruleId && !seen.has(rule)) {
            seen.add(rule);
            correlatedRules.push(rule);
        }
    }

    return {
        ...primary,
        correlatedRules,
        correlationCount: correlatedRules.length,
    };
}

/**
 * Groups cards at the same location into disjoint clusters by connected overlap roots.
 *
 * @param parent - Disjoint set parent array
 * @param cards - Cards located at identical position
 * @returns Map of cluster root index to grouped cards
 */
function buildClusters(
    parent: number[],
    cards: PraxisDiagnosticCard[],
): Map<number, PraxisDiagnosticCard[]> {
    const clusters = new Map<number, PraxisDiagnosticCard[]>();
    for (let i = 0; i < cards.length; i++) {
        const root = findRoot(parent, i);
        const group = clusters.get(root);
        if (group) {
            group.push(cards[i]);
        } else {
            clusters.set(root, [cards[i]]);
        }
    }
    return clusters;
}

/**
 * Aggregates diagnostic cards residing at the exact same file and line location.
 *
 * @param cardsAtLoc - Diagnostic cards sharing identical file#line coordinates
 * @returns Deduplicated cards for this specific location
 */
function aggregateLocationCards(cardsAtLoc: PraxisDiagnosticCard[]): PraxisDiagnosticCard[] {
    const count = cardsAtLoc.length;
    if (count <= 1) {
        return cardsAtLoc;
    }

    const firstCardByCluster = new Int32Array(CLUSTER_COUNT).fill(-1);
    const clusterHasOverlap = new Uint8Array(CLUSTER_COUNT);

    if (!detectClusterOverlaps(cardsAtLoc, firstCardByCluster, clusterHasOverlap)) {
        return cardsAtLoc;
    }

    const parent = initializeParentArray(count);
    unionClusterCards(cardsAtLoc, parent, firstCardByCluster, clusterHasOverlap);

    const clusters = buildClusters(parent, cardsAtLoc);
    const result: PraxisDiagnosticCard[] = [];
    for (const cluster of clusters.values()) {
        const card = cluster.length > 1 ? mergeCluster(cluster) : cluster[0];
        result.push(card);
    }
    return result;
}

/**
 * Aggregate semantically overlapping diagnostic cards at identical locations.
 * Uncorrelated cards and locations with single cards remain strictly unmodified.
 *
 * @param cards - Input diagnostic cards array
 * @returns Deduplicated array of diagnostic cards
 */
export function aggregateSemanticOverlappingCards(
    cards: PraxisDiagnosticCard[],
): PraxisDiagnosticCard[] {
    if (!cards || cards.length <= 1) {
        return cards;
    }

    const locationMap = new Map<string, PraxisDiagnosticCard[]>();
    for (let i = 0; i < cards.length; i++) {
        const card = cards[i];
        const key = `${card.file}#${card.line}`;
        const group = locationMap.get(key);
        if (group) {
            group.push(card);
        } else {
            locationMap.set(key, [card]);
        }
    }

    if (locationMap.size === cards.length) {
        return cards;
    }

    const result: PraxisDiagnosticCard[] = [];
    for (const group of locationMap.values()) {
        const aggregated = aggregateLocationCards(group);
        for (let j = 0; j < aggregated.length; j++) {
            result.push(aggregated[j]);
        }
    }

    return result;
}
