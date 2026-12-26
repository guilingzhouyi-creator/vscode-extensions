/**
 * Module: Feedback Fusion Layer — Unified Cross-Plane Fusion Scorer
 * File Path: src/core/scoring/fusion-scorer.ts
 * Architecture Role: Primary quality synthesis engine uniting Static Analysis Plane (Q_s),
 *   Dynamic Analysis Plane (Q_d), and Historical Feedback Ledger (Q_f):
 *   Q_total = W_s * Q_s + W_d * Q_d + W_f * Q_f.
 * Dependencies & Triggers: Consumes static-quality-model, dynamic-types,
 *   and dynamic-quality-scorer; consumed by reportBuilder, CLI, and change-quality arbiter.
 * Responsibilities:
 *   1. Resolve context-adaptive weights W = f(Stage, Scale, Domain, Risk).
 *   2. Synthesize total unified quality score Q_total.
 *   3. Provide full explainability and mathematical traceability of applied weights.
 * Exit Semantics & Design Rationale: Normalized weights summing to 1.0; bounded score [0.0, 100.0];
 *   graceful fallback when dynamic or historical data is missing.
 */

import type { StaticQualityVector } from './static-quality-model';
import { computeStaticQualityScore } from './static-quality-model';
import type { DynamicQualityVector } from '../dynamic/dynamic-types';
import { computeDynamicQualityScore } from '../dynamic/dynamic-quality-scorer';
import { SCORE_ROUNDING, THEORETICAL_SCORE_CEILING } from './scorer-formulas';

/**
 * Contextual project characteristics driving dynamic weight adaptation.
 */
export interface GovernanceProjectProfile {
    /** Development maturity stage */
    stage?: 'prototype' | 'rapid_development' | 'production' | 'industrial_infrastructure';
    /** Codebase scale tier */
    scale?: 'small' | 'medium' | 'large' | 'massive';
    /** Architectural domain classification */
    domain?: 'algorithm_lib' | 'core_framework' | 'business_app' | 'cli_tool';
    /** Quality and risk posture */
    riskTolerance?: 'strict_zero_defect' | 'balanced' | 'speed_priority';
    /** Learned tri-plane weights supplied by FeedbackAdaptiveSupervisor */
    supervisorWeights?: FusionWeights;
    /** Tri-plane fusion aggregation law (`linear` default or `geometric` weak-plane penalty). */
    fusionMode?: 'linear' | 'geometric';
}

/**
 * Tri-plane weighting vector (sum = 1.0).
 */
export interface FusionWeights {
    /** W_s: Static Analysis Plane weight */
    Ws: number;
    /** W_d: Dynamic Analysis Plane weight */
    Wd: number;
    /** W_f: Historical Feedback Plane weight */
    Wf: number;
}

/**
 * Breakdown of tri-plane fusion quality evaluation.
 */
export interface UnifiedQualityAssessment {
    /** Q_total: Final composite quality score [0.0, 100.0] */
    totalScore: number;
    /** Q_s: Static plane score */
    staticScore: number;
    /** Q_d: Dynamic plane score */
    dynamicScore: number;
    /** Q_f: Historical feedback score */
    feedbackScore: number;
    /** Applied weights: W_s, W_d, W_f */
    weights: FusionWeights;
    /** Static 7-axis vector */
    staticVector: StaticQualityVector;
    /** Dynamic 5-axis vector */
    dynamicVector?: DynamicQualityVector;
    /** Evaluation explanation */
    explanation: string;
}

/** Domain classification for reusable framework code, weighting static structure highest. */
export const DOMAIN_CORE_FRAMEWORK = 'core_framework';
/** Stage classification for shipped code, used when no profile stage is supplied. */
export const STAGE_PRODUCTION = 'production';
const PERCENT_ROUND_FACTOR = 100;
const LABEL_UNOBSERVED = 'unobserved';

const DOMAIN_WEIGHT_MAP: Readonly<Record<string, readonly [number, number, number]>> =
    Object.freeze({
        [DOMAIN_CORE_FRAMEWORK]: [0.55, 0.3, 0.15],
        algorithm_lib: [0.35, 0.5, 0.15],
        business_app: [0.4, 0.35, 0.25],
        cli_tool: [0.6, 0.25, 0.15],
    });

const STAGE_WEIGHT_MAP: Readonly<Record<string, readonly [number, number, number]>> = Object.freeze(
    {
        prototype: [0.7, 0.2, 0.1],
        industrial_infrastructure: [0.45, 0.4, 0.15],
    },
);

const DEFAULT_FUSION_WEIGHTS: readonly [number, number, number] = [0.5, 0.35, 0.15];

/** Resolves raw tri-plane weights from supervisor snapshot or static configuration lookup table. */
function resolveRawTriplaneWeights(
    profile: GovernanceProjectProfile,
    domain: string,
    stage: string,
): [number, number, number] {
    const learned = profile.supervisorWeights;
    if (
        learned &&
        Number.isFinite(learned.Ws) &&
        Number.isFinite(learned.Wd) &&
        Number.isFinite(learned.Wf) &&
        learned.Ws + learned.Wd + learned.Wf > 0
    ) {
        return [learned.Ws, learned.Wd, learned.Wf];
    }
    const stageOverride = STAGE_WEIGHT_MAP[stage];
    if (stageOverride) {
        return [stageOverride[0], stageOverride[1], stageOverride[2]];
    }
    const domainDefault = DOMAIN_WEIGHT_MAP[domain] ?? DEFAULT_FUSION_WEIGHTS;
    return [domainDefault[0], domainDefault[1], domainDefault[2]];
}

function apportionSimplexWeights(
    weights: readonly [number, number, number],
): [number, number, number] {
    const sum = weights[0] + weights[1] + weights[2];
    if (sum <= 0) {
        return [PERCENT_ROUND_FACTOR, 0, 0];
    }
    const floors = [0, 0, 0];
    const fractions: { index: number; rem: number }[] = [];
    let allocated = 0;
    for (let i = 0; i < 3; i++) {
        if (weights[i] <= 0) {
            floors[i] = 0;
            continue;
        }
        const scaled = (weights[i] / sum) * PERCENT_ROUND_FACTOR;
        const base = Math.floor(scaled);
        floors[i] = base;
        allocated += base;
        fractions.push({ index: i, rem: scaled - base });
    }
    fractions.sort((a, b) => (b.rem !== a.rem ? b.rem - a.rem : a.index - b.index));
    let remaining = PERCENT_ROUND_FACTOR - allocated;
    for (let k = 0; k < fractions.length && remaining > 0; k++) {
        floors[fractions[k].index] += 1;
        remaining -= 1;
    }
    return [
        floors[0] / PERCENT_ROUND_FACTOR,
        floors[1] / PERCENT_ROUND_FACTOR,
        floors[2] / PERCENT_ROUND_FACTOR,
    ];
}

/**
 * Resolves context-adaptive tri-plane weights W = f(Stage, Scale, Domain, Risk).
 *
 * Ground-truth Invariant: An unobserved plane MUST receive zero weight (W_i = 0),
 * and remaining observed planes are apportioned on the simplex so `Ws + Wd + Wf === 1.00`.
 *
 * @param profile - Contextual project profile parameters.
 * @param hasDynamicEvidence - Whether genuine dynamic telemetry was ingested.
 * @param hasHistoricalEvidence - Whether genuine historical reliability feedback was ingested.
 * @returns Normalized FusionWeights summing to 1.00 (or Ws=1.0 when only static is observed).
 */
export function resolveAdaptiveFusionWeights(
    profile: GovernanceProjectProfile = {},
    hasDynamicEvidence = true,
    hasHistoricalEvidence = false,
): FusionWeights {
    if (!hasDynamicEvidence && !hasHistoricalEvidence) {
        // Pure static observation: 100% ground-truth weight on static analysis plane
        return { Ws: 1.0, Wd: 0.0, Wf: 0.0 };
    }

    const domain = profile.domain ?? DOMAIN_CORE_FRAMEWORK;
    const stage = profile.stage ?? STAGE_PRODUCTION;
    const [rawWs, rawWd, rawWf] = resolveRawTriplaneWeights(profile, domain, stage);

    const effectiveWs = rawWs;
    const effectiveWd = hasDynamicEvidence ? rawWd : 0.0;
    const effectiveWf = hasHistoricalEvidence ? rawWf : 0.0;

    const sum = effectiveWs + effectiveWd + effectiveWf;
    if (sum <= 0) {
        return { Ws: 1.0, Wd: 0.0, Wf: 0.0 };
    }

    const [ws, wd, wf] = apportionSimplexWeights([effectiveWs, effectiveWd, effectiveWf]);
    return { Ws: ws, Wd: wd, Wf: wf };
}

/**
 * Computes the unified tri-plane quality score (linear weighted sum or geometric mode).
 *
 * When dynamic or historical data is absent, its weight drops to 0.0 and the active
 * planes are strictly renormalized, eliminating unearned score inflation.
 *
 * @param staticVector - 8-axis Static Quality Vector.
 * @param dynamicVector - Optional 5-axis Dynamic Quality Vector.
 * @param historicalScore - Optional historical reliability / incident score.
 * @param profile - Contextual project profile for adaptive weighting.
 * @returns Fully explained UnifiedQualityAssessment.
 */
export function computeUnifiedQualityScore(
    staticVector: StaticQualityVector,
    dynamicVector?: DynamicQualityVector,
    historicalScore?: number | null,
    profile: GovernanceProjectProfile = {},
): UnifiedQualityAssessment {
    const hasDynamic = dynamicVector !== undefined;
    const hasHistorical = typeof historicalScore === 'number' && Number.isFinite(historicalScore);
    const weights = resolveAdaptiveFusionWeights(profile, hasDynamic, hasHistorical);

    const staticScore = computeStaticQualityScore(staticVector);
    const dynamicScore = hasDynamic ? computeDynamicQualityScore(dynamicVector!) : staticScore;
    const feedbackScore = hasHistorical
        ? Math.max(0.0, Math.min(THEORETICAL_SCORE_CEILING, historicalScore!))
        : staticScore;

    let totalRaw: number;
    if (profile.fusionMode === 'geometric') {
        const floor = 1.0;
        let logSum = weights.Ws * Math.log(Math.max(floor, staticScore));
        if (weights.Wd > 0) logSum += weights.Wd * Math.log(Math.max(floor, dynamicScore));
        if (weights.Wf > 0) logSum += weights.Wf * Math.log(Math.max(floor, feedbackScore));
        totalRaw = Math.exp(logSum);
    } else {
        totalRaw =
            weights.Ws * staticScore +
            (weights.Wd > 0 ? weights.Wd * dynamicScore : 0.0) +
            (weights.Wf > 0 ? weights.Wf * feedbackScore : 0.0);
    }

    const totalScore = Math.min(
        THEORETICAL_SCORE_CEILING,
        Math.round(totalRaw * SCORE_ROUNDING) / SCORE_ROUNDING,
    );

    const dynLabel = hasDynamic
        ? `${dynamicScore} (${(weights.Wd * PERCENT_ROUND_FACTOR).toFixed(0)}%)`
        : LABEL_UNOBSERVED;
    const histLabel = hasHistorical
        ? `${feedbackScore} (${(weights.Wf * PERCENT_ROUND_FACTOR).toFixed(0)}%)`
        : LABEL_UNOBSERVED;
    const explanation =
        `Unified quality synthesized: Q_total=${totalScore} ` +
        `[Static (${(weights.Ws * PERCENT_ROUND_FACTOR).toFixed(0)}%): ${staticScore}, ` +
        `Dynamic: ${dynLabel}, ` +
        `Feedback: ${histLabel}]`;

    return {
        totalScore,
        staticScore,
        dynamicScore,
        feedbackScore,
        weights,
        staticVector,
        dynamicVector,
        explanation,
    };
}
