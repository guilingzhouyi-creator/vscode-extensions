/**
 * Module: Core Engine — Single-Source Plugin Pack Registry
 * File Path: src/core/plugins/plugin-pack-registry.ts
 * Architecture Role: Central extensibility registry coordinating analyzer descriptors,
 *   trigger prefilters, and language adapters from declarative PluginPack definitions.
 * Dependencies & Triggers: Imports plugin-pack-types, registerAdapter from ../ast/adapters,
 *   and defaultTriggerCatalog from ../scanner/trigger-catalog; consumed by analyzer-registry
 *   and public api.ts helpers.
 * Responsibilities: Validate plugin packs fail-closed; atomically register descriptors,
 *   non-empty trigger sets, and language adapters; support clean unregistration and queries.
 * Exit Semantics & Design Rationale: Fail-closed validation runs completely before any map
 *   or catalog mutation so invalid or conflicting packs leave zero partial state behind.
 *   Set/Map lookups replace linear array scans to preserve O(1) lookup invariants.
 */

import type { LanguageAdapter } from '../ast/multilang';
import { registerAdapter } from '../ast/adapters';
import { defaultTriggerCatalog, type AnalyzerTriggerCatalog } from '../scanner/trigger-catalog';
import type {
    AnalyzerDescriptor,
    PluginPack,
    PluginPackRegistrationReceipt,
} from './plugin-pack-types';

const VALID_STAGES = new Set<number>([0, 1, 2, 3]);

interface RegisteredPackRecord {
    readonly pack: PluginPack;
    readonly analyzerIds: readonly string[];
    readonly adapterIds: readonly string[];
    readonly triggerAnalyzerIds: readonly string[];
}

function isNonEmptyString(value: unknown): value is string {
    return typeof value === 'string' && value.trim().length > 0;
}

function normalizeTriggers(triggers?: readonly string[]): string[] {
    if (!triggers || triggers.length === 0) return [];
    const normalized: string[] = [];
    for (const token of triggers) {
        if (typeof token === 'string' && token.length > 0) {
            normalized.push(token);
        }
    }
    return normalized;
}

function validateAnalyzerDescriptor(
    desc: AnalyzerDescriptor,
    packId: string,
    seenIds: Set<string>,
    registeredDescriptors: ReadonlyMap<string, AnalyzerDescriptor>,
): void {
    if (!desc || typeof desc !== 'object') {
        throw new Error(`Plugin pack "${packId}" contains a non-object analyzer descriptor`);
    }
    if (!isNonEmptyString(desc.id)) {
        throw new Error(`Plugin pack "${packId}" contains an analyzer descriptor with an empty id`);
    }
    if (!VALID_STAGES.has(desc.stage)) {
        throw new Error(
            `Analyzer "${desc.id}" in pack "${packId}" has invalid stage "${String(desc.stage)}"`,
        );
    }
    if (typeof desc.factory !== 'function') {
        throw new Error(
            `Analyzer "${desc.id}" in pack "${packId}" must provide a callable factory`,
        );
    }
    if (seenIds.has(desc.id)) {
        throw new Error(`Plugin pack "${packId}" declares duplicate analyzer id "${desc.id}"`);
    }
    if (registeredDescriptors.has(desc.id)) {
        throw new Error(
            `Analyzer "${desc.id}" in pack "${packId}" conflicts with an existing descriptor`,
        );
    }
    seenIds.add(desc.id);
}

function validateLanguageAdapter(
    adapter: LanguageAdapter,
    packId: string,
    seenIds: Set<string>,
): void {
    if (!adapter || typeof adapter !== 'object') {
        throw new Error(`Plugin pack "${packId}" contains a non-object language adapter`);
    }
    if (!isNonEmptyString(adapter.id)) {
        throw new Error(`Plugin pack "${packId}" contains a language adapter with an empty id`);
    }
    if (!Array.isArray(adapter.extensions) || typeof adapter.parse !== 'function') {
        throw new Error(
            `Language adapter "${adapter.id}" in pack "${packId}" must declare extensions and parse()`,
        );
    }
    if (seenIds.has(adapter.id)) {
        throw new Error(`Plugin pack "${packId}" declares duplicate adapter id "${adapter.id}"`);
    }
    seenIds.add(adapter.id);
}

function validatePackInput(
    pack: PluginPack,
    packs: ReadonlyMap<string, RegisteredPackRecord>,
    descriptors: ReadonlyMap<string, AnalyzerDescriptor>,
): { analyzers: readonly AnalyzerDescriptor[]; adapters: readonly LanguageAdapter[] } {
    if (!pack || typeof pack !== 'object') {
        throw new Error('Plugin pack definition must be a non-null object');
    }
    if (!isNonEmptyString(pack.id)) {
        throw new Error('Plugin pack must declare a non-empty string id');
    }
    if (!isNonEmptyString(pack.version)) {
        throw new Error(`Plugin pack "${pack.id}" must declare a non-empty string version`);
    }
    if (packs.has(pack.id)) {
        throw new Error(`Plugin pack "${pack.id}" is already registered`);
    }
    if (pack.analyzers !== undefined && !Array.isArray(pack.analyzers)) {
        throw new Error(`Plugin pack "${pack.id}" analyzers field must be an array`);
    }
    if (pack.languageAdapters !== undefined && !Array.isArray(pack.languageAdapters)) {
        throw new Error(`Plugin pack "${pack.id}" languageAdapters field must be an array`);
    }

    const analyzers = pack.analyzers ?? [];
    const seenAnalyzerIds = new Set<string>();
    for (const desc of analyzers) {
        validateAnalyzerDescriptor(desc, pack.id, seenAnalyzerIds, descriptors);
    }

    const adapters = pack.languageAdapters ?? [];
    const seenAdapterIds = new Set<string>();
    for (const adapter of adapters) {
        validateLanguageAdapter(adapter, pack.id, seenAdapterIds);
    }

    return { analyzers, adapters };
}

/**
 * In-memory registry managing declarative plugin packs, analyzer descriptors, and trigger
 * prefilters with atomic fail-closed validation.
 */
export class PluginPackRegistry {
    private readonly packs = new Map<string, RegisteredPackRecord>();
    private readonly descriptors = new Map<string, AnalyzerDescriptor>();

    constructor(private readonly triggerCatalog: AnalyzerTriggerCatalog = defaultTriggerCatalog) {}

    /**
     * Validate and atomically register a PluginPack along with its analyzers, triggers, and
     * language adapters.
     *
     * @param pack - Declarative plugin pack definition to register.
     * @returns Receipt summarizing registered pack, analyzer, and adapter IDs.
     */
    public register(pack: PluginPack): PluginPackRegistrationReceipt {
        const { analyzers, adapters } = validatePackInput(pack, this.packs, this.descriptors);
        const analyzerIds: string[] = [];
        const adapterIds: string[] = [];
        const triggerAnalyzerIds: string[] = [];

        for (const desc of analyzers) {
            this.descriptors.set(desc.id, desc);
            analyzerIds.push(desc.id);
            const triggers = normalizeTriggers(desc.triggers);
            if (triggers.length > 0) {
                this.triggerCatalog.register(desc.id, triggers);
                triggerAnalyzerIds.push(desc.id);
            }
        }

        for (const adapter of adapters) {
            registerAdapter(adapter);
            adapterIds.push(adapter.id);
        }

        this.packs.set(pack.id, { pack, analyzerIds, adapterIds, triggerAnalyzerIds });
        return { packId: pack.id, analyzerIds, adapterIds };
    }

    /**
     * Unregister a previously registered plugin pack and remove its analyzer descriptors and
     * trigger catalog entries.
     *
     * @param packId - Identifier of the plugin pack to remove.
     * @returns True if the pack existed and was removed, false otherwise.
     */
    public unregister(packId: string): boolean {
        const record = this.packs.get(packId);
        if (!record) return false;

        for (const analyzerId of record.analyzerIds) {
            this.descriptors.delete(analyzerId);
        }
        for (const triggerAnalyzerId of record.triggerAnalyzerIds) {
            this.triggerCatalog.unregister(triggerAnalyzerId);
        }
        this.packs.delete(packId);
        return true;
    }

    /**
     * Look up a registered analyzer descriptor by identifier.
     *
     * @param id - Analyzer identifier.
     * @returns Matching AnalyzerDescriptor or undefined if not registered.
     */
    public getAnalyzerDescriptor(id: string): AnalyzerDescriptor | undefined {
        return this.descriptors.get(id);
    }

    /**
     * List all analyzer descriptors currently registered across all plugin packs.
     *
     * @returns Detached array of AnalyzerDescriptor entries in registration order.
     */
    public listAnalyzerDescriptors(): AnalyzerDescriptor[] {
        return Array.from(this.descriptors.values());
    }

    /**
     * List all plugin packs currently registered.
     *
     * @returns Detached array of registered PluginPack objects.
     */
    public listPacks(): PluginPack[] {
        return Array.from(this.packs.values(), (record) => record.pack);
    }

    /**
     * Check whether a plugin pack with the given identifier is currently registered.
     *
     * @param packId - Plugin pack identifier.
     * @returns True if registered.
     */
    public hasPack(packId: string): boolean {
        return this.packs.has(packId);
    }

    /**
     * Remove all registered plugin packs, analyzer descriptors, and their trigger entries.
     */
    public clear(): void {
        for (const packId of Array.from(this.packs.keys())) {
            this.unregister(packId);
        }
    }
}

/** Global singleton plugin pack registry used by the core scan pipeline. */
export const defaultPluginPackRegistry = new PluginPackRegistry();

/**
 * Register a PluginPack into the global defaultPluginPackRegistry.
 *
 * @param pack - Declarative plugin pack definition.
 * @returns Registration receipt listing registered pack, analyzer, and adapter IDs.
 */
export function registerPluginPack(pack: PluginPack): PluginPackRegistrationReceipt {
    return defaultPluginPackRegistry.register(pack);
}

/**
 * Unregister a PluginPack from the global defaultPluginPackRegistry.
 *
 * @param packId - Identifier of the pack to unregister.
 * @returns True if the pack was registered and removed.
 */
export function unregisterPluginPack(packId: string): boolean {
    return defaultPluginPackRegistry.unregister(packId);
}
