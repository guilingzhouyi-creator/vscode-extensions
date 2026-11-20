/**
 * Module: Core Engine — Unified Declarative Language Registry
 * File Path: src/core/ast/language-registry.ts
 * Architecture Role: Single source of truth unifying file extensions, AST adapter IDs,
 *   and lexical SourceMaskConfig language identifiers for built-in and runtime languages.
 * Dependencies & Triggers: Pure TypeScript data/registry module with zero external imports;
 *   consumed by `src/core/ast/adapters.ts` and `src/core/policy/source-mask.ts`.
 * Responsibilities: Define `LanguageSpec` and `BUILTIN_LANGUAGE_SPECS`; normalize extensions
 *   to lowercased `.ext`; maintain extension-to-language and extension-to-adapter indexes;
 *   support runtime registration/unregistration with deterministic map rebuilding.
 * Exit Semantics & Design Rationale: Unidirectional leaf dependency so adapter resolution and
 *   source masking share one declarative table without circular imports or duplicated maps.
 */

/** Declarative specification binding one language id to its AST adapter and mask preset. */
export interface LanguageSpec {
    readonly id: string;
    readonly adapterId: string;
    readonly extensions: readonly string[];
    readonly maskLanguage?: string;
}

function freezeSpec(spec: LanguageSpec): LanguageSpec {
    return Object.freeze({
        ...spec,
        extensions: Object.freeze([...spec.extensions]),
    });
}

/**
 * Built-in language specifications covering all 19 extensions in `EXTENSION_ADAPTER_IDS`.
 *
 * Order is preserved for deterministic enumeration via `listLanguages()`.
 */
export const BUILTIN_LANGUAGE_SPECS: readonly LanguageSpec[] = Object.freeze([
    freezeSpec({
        id: 'typescript',
        adapterId: 'oxc',
        extensions: ['.ts', '.tsx'],
        maskLanguage: 'typescript',
    }),
    freezeSpec({
        id: 'javascript',
        adapterId: 'oxc',
        extensions: ['.js', '.jsx', '.mjs', '.cjs'],
        maskLanguage: 'javascript',
    }),
    freezeSpec({
        id: 'rust',
        adapterId: 'rust',
        extensions: ['.rs'],
        maskLanguage: 'rust',
    }),
    freezeSpec({
        id: 'gdscript',
        adapterId: 'gdscript',
        extensions: ['.gd'],
        maskLanguage: 'gdscript',
    }),
    freezeSpec({
        id: 'python',
        adapterId: 'python',
        extensions: ['.py'],
        maskLanguage: 'python',
    }),
    freezeSpec({
        id: 'markdown',
        adapterId: 'markdown',
        extensions: ['.md'],
    }),
    freezeSpec({
        id: 'go',
        adapterId: 'go',
        extensions: ['.go'],
        maskLanguage: 'go',
    }),
    freezeSpec({
        id: 'yaml',
        adapterId: 'yaml',
        extensions: ['.yml', '.yaml'],
    }),
    freezeSpec({
        id: 'shell',
        adapterId: 'shell',
        extensions: ['.sh', '.bash', '.zsh'],
        maskLanguage: 'shell',
    }),
    freezeSpec({
        id: 'powershell',
        adapterId: 'shell',
        extensions: ['.ps1', '.psm1', '.psd1'],
        maskLanguage: 'powershell',
    }),
]);

function normalizeExtension(ext: string): string {
    const trimmed = ext.trim().toLowerCase();
    if (!trimmed) return '';
    return trimmed.startsWith('.') ? trimmed : `.${trimmed}`;
}

function normalizeExtensions(extensions: readonly string[]): readonly string[] {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const raw of extensions) {
        const normalized = normalizeExtension(raw);
        if (!normalized || seen.has(normalized)) continue;
        seen.add(normalized);
        out.push(normalized);
    }
    return Object.freeze(out);
}

/**
 * Mutable registry mapping normalized extensions to language specs, adapter IDs, and mask ids.
 */
export class LanguageRegistry {
    private readonly languages = new Map<string, LanguageSpec>();
    private readonly extensionToLanguage = new Map<string, LanguageSpec>();
    private readonly extensionToAdapterId = new Map<string, string>();
    private readonly extensionToLanguageId = new Map<string, string>();

    constructor(initialSpecs: readonly LanguageSpec[] = BUILTIN_LANGUAGE_SPECS) {
        for (const spec of initialSpecs) {
            this.registerLanguage(spec);
        }
    }

    /**
     * Register or replace a language specification and update extension lookup indexes.
     *
     * @param spec - Language specification with id, adapterId, extensions, and optional mask id.
     */
    registerLanguage(spec: LanguageSpec): void {
        if (!spec.id || !spec.adapterId) {
            throw new Error('LanguageSpec requires non-empty id and adapterId');
        }
        const isUpdate = this.languages.has(spec.id);
        const normalizedSpec: LanguageSpec = Object.freeze({
            id: spec.id,
            adapterId: spec.adapterId,
            extensions: normalizeExtensions(spec.extensions),
            ...(spec.maskLanguage !== undefined ? { maskLanguage: spec.maskLanguage } : {}),
        });
        this.languages.set(spec.id, normalizedSpec);
        if (isUpdate) {
            this.rebuildExtensionMaps();
            return;
        }
        this.indexLanguage(normalizedSpec);
    }

    /**
     * Remove a registered language by id and rebuild extension lookup maps.
     *
     * @param id - Language identifier to remove.
     * @returns True when a language existed and was removed, false otherwise.
     */
    unregisterLanguage(id: string): boolean {
        if (!this.languages.delete(id)) return false;
        this.rebuildExtensionMaps();
        return true;
    }

    /**
     * Look up the language specification claiming a file extension.
     *
     * @param ext - File extension (with or without leading dot, case-insensitive).
     * @returns Matching LanguageSpec or undefined when unclaimed.
     */
    getLanguageByExtension(ext: string): LanguageSpec | undefined {
        const normalized = normalizeExtension(ext);
        return normalized ? this.extensionToLanguage.get(normalized) : undefined;
    }

    /**
     * Look up the AST adapter id registered for a file extension.
     *
     * @param ext - File extension (with or without leading dot, case-insensitive).
     * @returns Adapter identifier or undefined when unclaimed.
     */
    getAdapterIdForExtension(ext: string): string | undefined {
        const normalized = normalizeExtension(ext);
        return normalized ? this.extensionToAdapterId.get(normalized) : undefined;
    }

    /**
     * Look up the source-mask language id registered for a file extension.
     *
     * @param ext - File extension (with or without leading dot, case-insensitive).
     * @returns Mask language id or undefined when unmapped or omitted.
     */
    getMaskLanguageForExtension(ext: string): string | undefined {
        return this.getLanguageByExtension(ext)?.maskLanguage;
    }

    /**
     * List normalized extensions registered for a language id.
     *
     * @param id - Canonical language identifier.
     * @returns Frozen extension list, or an empty array when unknown.
     */
    getExtensionsForLanguage(id: string): readonly string[] {
        return this.languages.get(id)?.extensions ?? [];
    }

    /**
     * Build an immutable extension-to-adapterId lookup map from current registrations.
     *
     * @returns Frozen record mapping each `.ext` to its adapter id.
     */
    buildExtensionAdapterMap(): Readonly<Record<string, string>> {
        const record: Record<string, string> = {};
        for (const [ext, adapterId] of this.extensionToAdapterId) {
            record[ext] = adapterId;
        }
        return Object.freeze(record);
    }

    /**
     * Return all currently registered language specifications in registration order.
     *
     * @returns Snapshot array of LanguageSpec entries.
     */
    listLanguages(): readonly LanguageSpec[] {
        return Array.from(this.languages.values());
    }

    private indexLanguage(spec: LanguageSpec): void {
        for (const ext of spec.extensions) {
            this.extensionToLanguage.set(ext, spec);
            this.extensionToAdapterId.set(ext, spec.adapterId);
            this.extensionToLanguageId.set(ext, spec.id);
        }
    }

    private rebuildExtensionMaps(): void {
        this.extensionToLanguage.clear();
        this.extensionToAdapterId.clear();
        this.extensionToLanguageId.clear();
        for (const spec of this.languages.values()) {
            this.indexLanguage(spec);
        }
    }
}

/** Shared singleton registry pre-populated with all built-in language specifications. */
export const defaultLanguageRegistry = new LanguageRegistry(BUILTIN_LANGUAGE_SPECS);
