/**
 * Module: Unit Tests — Rule Registry Consistency
 * File Path: tests/unit/quality/validate-rules-registry.test.ts
 * Architecture Role: Single-source-of-truth contract lock asserting registry uniqueness, topic
 *   continuity, bijective emitted-rule <-> registered-rule closure, analyzer registry parity,
 *   built-in documentation coverage, and overlap cluster validity.
 * Dependencies & Triggers: Imports registry, topic-catalog, aliases, analyzer-registry, config,
 *   router, and overlap-clusters; scans src/ and docs/; executed under vitest.
 * Responsibilities:
 *   1. Assert rule uniqueness, non-empty summaries/remediations, canonical/legacy metadata.
 *   2. Assert topic/sequence continuity, non-3-letter glossary coverage, and emitted closure.
 *   3. Assert analyzer factory/config/router parity, docs coverage >= 25, and overlap clusters.
 * Exit Semantics & Design Rationale: Read-only repository verification; excludes dictionaries dir.
 */

import * as fs from 'fs';
import * as path from 'path';
import { describe, expect, it } from 'vitest';
import { BUILTIN_FACTORIES } from '../../../src/core/analyzer-registry';
import { BUILTIN_ANALYZERS } from '../../../src/core/config/config';
import { ALL_BUILTIN_ANALYZERS } from '../../../src/core/router/sparseRuleRouter';
import { LEGACY_RULE_ALIASES } from '../../../src/core/rules/aliases';
import {
    OVERLAP_CLUSTERS,
    overlapClusterCount,
    overlapMemberCount,
} from '../../../src/core/rules/overlap-clusters';
import {
    RULE_ID_PATTERN,
    RULE_REGISTRY,
    auditTopicAndSequenceContinuity,
    getRule,
    rulesForAnalyzer,
} from '../../../src/core/rules/registry';
import { auditNonStandardTopicCoverage } from '../../../src/core/rules/topic-catalog';

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '..', '..', '..');
const BUILTIN_RULES_DOC = path.join(
    AUTO_REFACTOR_ROOT,
    'docs',
    '04-analyzers-and-rules',
    '01-builtin-rules.md',
);
const CANONICAL_RE = new RegExp(RULE_ID_PATTERN.source);
const PLACEHOLDER_RE = /<(?:TODO|FIXME|TBD|PLACEHOLDER|XXX)[^>]*>|^(?:TODO|FIXME|TBD):\s/im;

function extractMatchesFromText(
    text: string,
    contexts: readonly RegExp[],
    relPath: string,
    found: Map<string, Set<string>>,
): void {
    for (const re of contexts) {
        re.lastIndex = 0;
        let match: RegExpExecArray | null;
        while ((match = re.exec(text)) !== null) {
            const id = match[1];
            if (/^(info|warning|error|string|number|boolean|object)$/.test(id)) {
                continue;
            }
            let fileSet = found.get(id);
            if (!fileSet) {
                fileSet = new Set<string>();
                found.set(id, fileSet);
            }
            fileSet.add(relPath);
        }
    }
}

function collectEmittedRuleIds(): Map<string, Set<string>> {
    const files: string[] = [];
    const walk = (dir: string): void => {
        for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
            const full = path.join(dir, entry.name);
            if (entry.isDirectory()) {
                walk(full);
            } else if (full.endsWith('.ts') && !full.includes('dictionaries')) {
                files.push(full);
            }
        }
    };
    walk(path.join(AUTO_REFACTOR_ROOT, 'src'));

    const found = new Map<string, Set<string>>();
    const contexts = [
        /rule(?:Id)?:\s*'([A-Za-z][A-Za-z0-9-]*)'/g,
        /mkIssue\(\s*[^,]+,\s*[^,]+,\s*'([A-Za-z][A-Za-z0-9-]*)'/g,
        /(?:emit|flag|describe|reportIssue|pushIssue)\(\s*[^,]+,\s*'([A-Za-z][A-Za-z0-9-]*)'/g,
        /'([A-Z]{2,6}(?:-[A-Z0-9]{2,}){1,3}-\d{3})'/g,
    ];
    for (const file of files) {
        const text = fs.readFileSync(file, 'utf8');
        const relPath = path.relative(AUTO_REFACTOR_ROOT, file).split(path.sep).join('/');
        extractMatchesFromText(text, contexts, relPath, found);
    }
    return found;
}

describe('Rule Registry Consistency', () => {
    it('maintains unique, well-formed metadata, topic continuity, and glossary coverage', () => {
        const ids = RULE_REGISTRY.map((rule) => rule.id);
        expect(new Set(ids).size).toBe(ids.length);

        for (const rule of RULE_REGISTRY) {
            expect(rule.summary.trim().length).toBeGreaterThan(0);
            expect(rule.remediation.trim().length).toBeGreaterThan(0);
            expect(PLACEHOLDER_RE.test(rule.summary)).toBe(false);
            expect(PLACEHOLDER_RE.test(rule.remediation)).toBe(false);
            expect(rule.analyzer && rule.analyzer !== 'unknown').toBe(true);
            expect(rule.docsAnchor).toContain('#');
            if (rule.canonical) {
                expect(CANONICAL_RE.test(rule.id)).toBe(true);
                expect(rule.family).toBe(rule.id.split('-')[0]);
            } else {
                expect((rule.legacyReason ?? '').trim().length).toBeGreaterThan(0);
            }
        }

        const validPatternSample = 'CMT-MOJI-001';
        const invalidPatternSample = 'magic-number';
        expect(RULE_ID_PATTERN.test(validPatternSample)).toBe(true);
        expect(RULE_ID_PATTERN.test(invalidPatternSample)).toBe(false);
        expect(getRule('GOV-EXC-001')?.analyzer).toBe('governance');
        expect(rulesForAnalyzer('hygiene').length).toBeGreaterThanOrEqual(8);

        const topicAudit = auditTopicAndSequenceContinuity(RULE_REGISTRY);
        expect(topicAudit.unregisteredTopics).toEqual([]);
        expect(topicAudit.unexpectedGaps).toEqual([]);
        expect(topicAudit.valid).toBe(true);

        const glossaryCoverage = auditNonStandardTopicCoverage(RULE_REGISTRY);
        expect(glossaryCoverage.missingGlossaryEntries).toEqual([]);
    });

    it('closes emitted src literals against RULE_REGISTRY and verifies analyzer/docs/cluster parity', () => {
        const ids = RULE_REGISTRY.map((rule) => rule.id);
        const aliasTargets = new Set(Object.values(LEGACY_RULE_ALIASES));
        const emitted = collectEmittedRuleIds();
        for (const [id, files] of emitted.entries()) {
            if (!aliasTargets.has(id)) {
                continue;
            }
            const remaining = new Set(files);
            remaining.delete('src/core/rules/aliases.ts');
            if (remaining.size === 0) {
                emitted.delete(id);
            } else {
                emitted.set(id, remaining);
            }
        }
        expect(aliasTargets.size).toBe(Object.keys(LEGACY_RULE_ALIASES).length);

        const missingFromRegistry = [...emitted.keys()].filter((id) => !getRule(id)).sort();
        const neverEmitted = ids.filter((id) => !emitted.has(id)).sort();
        expect(missingFromRegistry).toEqual([]);
        expect(neverEmitted).toEqual([]);

        const factoryIds = Object.keys(BUILTIN_FACTORIES).sort();
        const declaredIds = [...BUILTIN_ANALYZERS].sort();
        const routedIds = [...ALL_BUILTIN_ANALYZERS].sort();
        expect(factoryIds).toEqual(declaredIds);
        expect(declaredIds.filter((id) => !routedIds.includes(id))).toEqual([]);

        const unknownOwners = [...new Set(RULE_REGISTRY.map((r) => r.analyzer))].filter(
            (analyzer) => !factoryIds.includes(analyzer) && analyzer !== 'engine',
        );
        expect(unknownOwners).toEqual([]);

        const documented = new Set<string>();
        for (const line of fs.readFileSync(BUILTIN_RULES_DOC, 'utf8').split(/\r?\n/)) {
            const match = line.match(/^\|\s*`([A-Za-z][A-Za-z0-9-]*)`\s*\|/);
            if (match) {
                documented.add(match[1]);
            }
        }
        expect(ids.filter((id) => documented.has(id)).length).toBeGreaterThanOrEqual(25);

        const registeredSet = new Set(ids);
        const unknownClusterMembers: string[] = [];
        const seenKeys = new Set<string>();
        for (const cluster of OVERLAP_CLUSTERS) {
            expect(seenKeys.has(cluster.key)).toBe(false);
            seenKeys.add(cluster.key);
            expect(cluster.members.length).toBeGreaterThanOrEqual(2);
            for (const member of cluster.members) {
                if (!registeredSet.has(member)) {
                    unknownClusterMembers.push(`${cluster.key}:${member}`);
                }
            }
        }
        expect(unknownClusterMembers).toEqual([]);
        expect(overlapClusterCount()).toBe(OVERLAP_CLUSTERS.length);
        expect(overlapMemberCount()).toBe(
            new Set(OVERLAP_CLUSTERS.flatMap((cluster) => [...cluster.members])).size,
        );
    });
});
