/**
 * Module: Core Scoring — Unified Quality Quantification & Scoring Index
 * File Path: src/core/scoring/index.ts
 * Architecture Role: Central aggregator and single entrypoint for the multi-dimensional
 *   quality quantification engine, eight-pillar executive model, non-linear risk deductions,
 *   five-level hierarchical scoring, effective density calculations, anti-gaming protection,
 *   and patch quality evaluations.
 * Dependencies & Triggers: Consumes internal scoring modules; exported through src/api.ts.
 * Responsibilities: Export all public scoring models, interfaces, types, and engine entrypoints.
 * Exit Semantics & Design Rationale: Clean barrel re-exports without side-effects.
 */

export * from './scoringTypes';
export * from './scoring-parameters';
export * from './eight-pillar-model';
export * from './risk-weight-model';
export * from './effective-density';
export * from './anti-gaming';
export * from './hierarchical-scorer';
export * from './patch-quality';
export * from './diff-score';
export * from './qualityScorer';
export * from './project-governance-evaluator';
export * from './static-quality-model';
export * from './risk-fusion-engine';
export * from './fusion-scorer';
export * from './change-quality-arbiter';
export * from './dimension-deductions';
export * from './scorer-formulas';
export * from './dual-track-test-evaluator';
export * from './archetype-weight-tuner';
export * from './topological-churn-evaluator';
export * from './modernization-formulas';
export * from './technical-debt-ratio';
export * from './quantitative-risk-model';
export * from './confidence-calibration';
export * from './finding-confidence-arbiter';
export * from './rolling-sampling-governor';
export * from './diff-bounds-governor';
export * from './quality-uncertainty';
