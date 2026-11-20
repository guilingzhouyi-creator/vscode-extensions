/**
 * Module: Core Engine — Declarative Plugin Pack Contracts
 * File Path: src/core/plugins/plugin-pack-types.ts
 * Architecture Role: Type-level SSOT for declarative analyzer descriptors, plugin packs,
 *   and registration receipts crossing the extensibility boundary.
 * Dependencies & Triggers: Imports type-only contracts from ../types and ../ast/multilang;
 *   consumed by plugin-pack-registry, analyzer-registry, and public api.ts exports.
 * Responsibilities: Define AnalyzerStage (0..3), AnalyzerDescriptor, PluginPack, and
 *   PluginPackRegistrationReceipt without runtime side effects or circular imports.
 * Exit Semantics & Design Rationale: Pure compile-time contract module erased at emit;
 *   keeping descriptors declarative avoids scattering pack metadata across six core files.
 */

import type { Analyzer } from '../types';
import type { LanguageAdapter } from '../ast/multilang';

/** Pipeline execution stage index for an analyzer (0=Physical .. 3=Graph). */
export type AnalyzerStage = 0 | 1 | 2 | 3;

/** Single-source declarative descriptor for an analyzer contributed by a plugin pack. */
export interface AnalyzerDescriptor {
    readonly id: string;
    readonly stage: AnalyzerStage;
    readonly factory: () => Analyzer;
    readonly modulePath?: string;
    readonly languages?: readonly string[];
    readonly extensions?: readonly string[];
    readonly triggers?: readonly string[];
    readonly defaultEnabled?: boolean;
    readonly defaultOptions?: Readonly<Record<string, unknown>>;
    readonly dependsOn?: readonly string[];
    readonly description?: string;
}

/** First-class plugin pack bundling related analyzers and language adapters. */
export interface PluginPack {
    readonly id: string;
    readonly version: string;
    readonly description?: string;
    readonly analyzers?: readonly AnalyzerDescriptor[];
    readonly languageAdapters?: readonly LanguageAdapter[];
}

/** Receipt returned upon atomic registration of a PluginPack. */
export interface PluginPackRegistrationReceipt {
    readonly packId: string;
    readonly analyzerIds: readonly string[];
    readonly adapterIds: readonly string[];
}
