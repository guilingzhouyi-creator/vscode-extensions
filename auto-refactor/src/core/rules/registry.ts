/**
 * Module: Core Engine — Rule Registry (single source of rule identity, shadow mode)
 * File Path: src/core/rules/registry.ts
 * Architecture Role: Index over the per-domain rule entry modules. Nothing reads the registry
 *   for behaviour yet — it exists so naming conventions, the emitted-id set and the
 *   documentation table are validated against ONE source instead of drifting apart.
 * Dependencies & Triggers: ./types plus ./entries/*; consumed by `npm run validate-rules-registry`
 *   (tests/unit/quality/validate-rules-registry.test.ts) and by docs/SARIF generators.
 * Responsibilities: Concatenate the domain entry lists into RULE_REGISTRY and expose getRule(),
 *   rulesForAnalyzer() and canonicalRuleIds(); re-export the shared types for consumers.
 * Exit Semantics & Design Rationale: Pure data plus pure lookups. Ids that predate the canonical
 *   naming convention stay listed with canonical:false and a legacyReason instead of being
 *   renamed, because rule ids are part of baselines and consumer configs — renames must go
 *   through an alias window, not a silent rewrite.
 */
import { ANALYZER_RULES } from './entries/analyzers';
import { CONSTANT_GOVERNANCE_RULES } from './entries/constant-governance';
import { GATE_GOVERNANCE_RULES } from './entries/gate-governance';
import { GOVERNANCE_RULES } from './entries/governance';
import { NAMING_RULES } from './entries/naming';
import { PLATFORM_RULES } from './entries/platform';
import { STDLIB_RULES } from './entries/stdlib';
import { VOLUME_DENSITY_RULES } from './entries/volume-density';
import type { RuleDefinition, RuleDescriptor } from './types';

export type { RuleDefinition, RuleDescriptor, RuleFamily, RuleSeverity } from './types';
export { RULE_ID_PATTERN, defineRule } from './types';
export {
    CANONICAL_TOPIC_CATALOG,
    HISTORICAL_SEQUENCE_ANOMALIES,
    auditTopicAndSequenceContinuity,
} from './topic-catalog';
export type { TopicDescriptor, SequenceAnomalyRecord, SequenceAuditResult } from './topic-catalog';

/**
 * Single-source map of auto-fixable rule IDs to their built-in codemod transform IDs
 * dispatched by `core/codemod/transforms/fix-dispatcher`.
 */
export const FIXABLE_RULE_CODEMOD_MAP: Readonly<Record<string, string>> = Object.freeze({
    'ARCH-ABS-001': 'trampoline-inliner',
    'CMT-CON-001': 'jsdoc-template',
    'CMT-DOC-001': 'jsdoc-template',
    'HYG-DED-001': 'dead-code-cleaner',
    'HYG-STB-002': 'jargon-cleaner',
    'HYG-WRAP-001': 'passthrough-wrapper',
    'SIM-BOOL-001': 'modern-construct',
    'SIM-TRN-001': 'simplify-ternary',
    'hardcoded-string': 'extract-constant',
    'magic-number': 'extract-constant',
});

function enrichRuleWithCodemod(rule: RuleDescriptor): RuleDescriptor {
    const codemodId = Object.prototype.hasOwnProperty.call(FIXABLE_RULE_CODEMOD_MAP, rule.id)
        ? FIXABLE_RULE_CODEMOD_MAP[rule.id]
        : undefined;
    if (!codemodId) {
        return rule;
    }
    return Object.freeze({
        ...rule,
        fixable: true,
        codemodId,
    });
}

/** Every rule id the engine can emit, sorted by id for stable output. */
export const RULE_REGISTRY: readonly RuleDescriptor[] = [
    ...ANALYZER_RULES,
    ...CONSTANT_GOVERNANCE_RULES,
    ...GATE_GOVERNANCE_RULES,
    ...GOVERNANCE_RULES,
    ...NAMING_RULES,
    ...PLATFORM_RULES,
    ...STDLIB_RULES,
    ...VOLUME_DENSITY_RULES,
]
    .map(enrichRuleWithCodemod)
    .sort((ruleA, ruleB) => ruleA.id.localeCompare(ruleB.id));

const RULE_BY_ID: ReadonlyMap<string, RuleDescriptor> = new Map(
    RULE_REGISTRY.map((rule) => [rule.id, rule]),
);

const FIXABLE_RULES: readonly RuleDescriptor[] = Object.freeze(
    RULE_REGISTRY.filter((rule) => rule.fixable === true),
);

/**
 * Look up one rule definition.
 *
 * @param ruleId - Rule id to resolve.
 * @returns The definition, or undefined when the ruleId is not registered.
 */
export function getRule(ruleId: string): RuleDescriptor | undefined {
    return RULE_BY_ID.get(ruleId);
}

/**
 * List the rules owned by one analyzer.
 *
 * @param analyzer - Analyzer id (e.g. 'hygiene', 'governance').
 * @returns Registered definitions for that analyzer.
 */
export function rulesForAnalyzer(analyzer: string): RuleDefinition[] {
    return RULE_REGISTRY.filter((rule) => rule.analyzer === analyzer);
}

/**
 * List canonical ids only, for naming and documentation-coverage checks.
 *
 * @returns Ids whose shape matches RULE_ID_PATTERN.
 */
export function canonicalRuleIds(): string[] {
    return RULE_REGISTRY.filter((rule) => rule.canonical).map((rule) => rule.id);
}

/**
 * List every registered rule that carries a built-in automated codemod transform.
 *
 * @returns Frozen array of fixable RuleDescriptor entries.
 */
export function getFixableRules(): readonly RuleDescriptor[] {
    return FIXABLE_RULES;
}

/**
 * Resolve the built-in codemod transform ID for a rule ID, if auto-fixable.
 *
 * @param ruleId - Registered rule ID to resolve.
 * @returns Codemod transform ID, or undefined when no codemod is registered for the rule.
 */
export function getCodemodForRule(ruleId: string): string | undefined {
    return RULE_BY_ID.get(ruleId)?.codemodId;
}
