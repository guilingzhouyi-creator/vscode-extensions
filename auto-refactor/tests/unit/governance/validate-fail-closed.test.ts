/**
 * Module: Unit Test — Fail-Closed Routing & Validation Guard
 * File Path: tests/unit/governance/validate-fail-closed.test.ts
 * Architecture Role: Enforces Zero-Tolerance Fail-Closed Policy, N-02 (no fail-open
 *   fallback for unknown categories), N-03 (no silent skip for unclassified files),
 *   and N-08 (track declaration for custom analyzers).
 * Dependencies & Triggers: Consumes vitest, config.schema.json, resolveConfig,
 *   sparseRuleRouter, diffClassifier, and sliceTypes; executed via `vitest run`.
 * Responsibilities: Validate fail-closed routing behavior, unknown category errors,
 *   and custom analyzer schema/config enforcement.
 * Exit Semantics & Design Rationale: Read-only against config.schema.json; resets
 *   routing fallback listener in `afterEach`.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { resolveConfig } from '../../../src/core/config/config';
import {
    ALL_LANGUAGE_SPECIFIC_ANALYZERS,
    ROUTING_EVENT_UNCLASSIFIED_LANGUAGE,
    ROUTING_EVENT_UNKNOWN_CATEGORY,
    applyLanguageGating,
    isFailClosedMode,
    resolveCategoryTargets,
    setRoutingFallbackListener,
} from '../../../src/core/router/sparseRuleRouter';
import {
    CATEGORY_GENERAL_CODE,
    ERR_INVALID_CUSTOM_ANALYZER,
    ERR_UNCLASSIFIED_FILE,
    ERR_UNKNOWN_CATEGORY,
    type DiffSemanticCategory,
} from '../../../src/core/router/sliceTypes';
import type { ProjectArchetype } from '../../../src/core/types';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = path.resolve(TEST_DIR, '../../..');
const CONFIG_SCHEMA_PATH = path.join(AUTO_ROOT, 'config.schema.json');

interface ConfigSchemaShape {
    properties?: {
        customAnalyzers?: {
            items?: {
                properties?: {
                    signals?: unknown;
                    track?: unknown;
                };
                required?: string[];
            };
        };
    };
}

afterEach(() => {
    setRoutingFallbackListener(null);
});

describe('Fail-Closed Routing & Config Schema Guard', () => {
    it('enforces signals and track declarations on customAnalyzers in config.schema.json (N-08)', () => {
        expect(fs.existsSync(CONFIG_SCHEMA_PATH)).toBe(true);
        const configSchema = JSON.parse(
            fs.readFileSync(CONFIG_SCHEMA_PATH, 'utf8'),
        ) as ConfigSchemaShape;
        const customAnalyzerItems = configSchema.properties?.customAnalyzers?.items;
        expect(customAnalyzerItems).toBeDefined();

        const customAnalyzerProps = customAnalyzerItems?.properties;
        expect(customAnalyzerProps).toBeDefined();
        expect(customAnalyzerProps?.signals).toBeDefined();
        expect(customAnalyzerProps?.track).toBeDefined();
        expect(customAnalyzerItems?.required).toContain('signals');
        expect(customAnalyzerItems?.required).toContain('track');
    });

    it('rejects unknown categories, archetypes, and unclassified files while pruning artifacts (N-02, N-03)', () => {
        expect(isFailClosedMode()).toBe(true);

        const events: Array<{ type: string }> = [];
        setRoutingFallbackListener((evt) => {
            events.push(evt);
        });

        expect(() =>
            resolveCategoryTargets('NON_EXISTENT_CATEGORY_TEST' as DiffSemanticCategory),
        ).toThrow(ERR_UNKNOWN_CATEGORY);
        expect(events.some((evt) => evt.type === ROUTING_EVENT_UNKNOWN_CATEGORY)).toBe(true);

        expect(() =>
            resolveCategoryTargets(
                CATEGORY_GENERAL_CODE,
                'non_existent_archetype' as ProjectArchetype,
            ),
        ).toThrow(ERR_UNKNOWN_CATEGORY);

        const dummySet = new Set(['some-analyzer']);
        expect(() => applyLanguageGating(dummySet, undefined)).toThrow(ERR_UNCLASSIFIED_FILE);
        expect(events.some((evt) => evt.type === ROUTING_EVENT_UNCLASSIFIED_LANGUAGE)).toBe(true);

        const artifactSet = new Set(['comments', ...ALL_LANGUAGE_SPECIFIC_ANALYZERS]);
        applyLanguageGating(artifactSet, 'artifact');
        expect(artifactSet.has('comments')).toBe(true);
        for (const spec of ALL_LANGUAGE_SPECIFIC_ANALYZERS) {
            expect(artifactSet.has(spec)).toBe(false);
        }
    });

    it('enforces signals and track declarations on customAnalyzers in resolveConfig (N-08)', () => {
        expect(() =>
            resolveConfig({
                root: AUTO_ROOT,
                customAnalyzers: [{ name: 'test-bad-plugin', module: './bad.js', track: 'fast' }],
            }),
        ).toThrow(ERR_INVALID_CUSTOM_ANALYZER);

        expect(() =>
            resolveConfig({
                root: AUTO_ROOT,
                customAnalyzers: [
                    { name: 'test-bad-plugin', module: './bad.js', signals: ['LITERAL'] },
                ],
            }),
        ).toThrow(ERR_INVALID_CUSTOM_ANALYZER);

        const validResolved = resolveConfig({
            root: AUTO_ROOT,
            customAnalyzers: [
                {
                    name: 'test-good-plugin',
                    module: './good.js',
                    signals: ['LITERAL'],
                    track: 'fast',
                },
            ],
        });
        expect(validResolved.customAnalyzers).toHaveLength(1);
    });
});
