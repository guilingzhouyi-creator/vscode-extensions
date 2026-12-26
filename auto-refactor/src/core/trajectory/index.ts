/**
 * Module: Core Engine — Change Trajectory and Multi-Agent Governance Barrel
 * File Path: src/core/trajectory/index.ts
 * Architecture Role: Public facade barrel re-exporting all trajectory types, anomaly detectors,
 *   agent attribution trackers, collision detectors, conflict auditors, patch arbiters, and
 *   multi-agent coordinators.
 * Dependencies & Triggers: Consumes all modules under src/core/trajectory/.
 * Responsibilities: Expose clean public imports for the rest of the engine and Praxis layer.
 * Exit Semantics & Design Rationale: Standard barrel with pure re-exports; no runtime overhead.
 */

export * from './types';
export * from './anomaly-detector';
export * from './changeTrajectory';
export * from './agent-attribution';
export * from './agent-collision-detector';
export * from './intent-conflict-detector';
export * from './duplicate-work-auditor';
export * from './patch-arbiter';
export * from './multi-agent-coordinator';
export * from './recipe-types';
export * from './recipe-extractor';
export * from './regression-trajectory-detector';
export * from './eloc-types';
export * from './block-fingerprint-cache';
export * from './quality-efficiency-engine';
export * from './compact-ledger-store';
export * from './trajectory-compactor';
export * from './trajectory-accumulator';
export * from './timeline-projector';
