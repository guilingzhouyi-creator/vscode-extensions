#!/usr/bin/env node
/**
 * Module: Verification Harness — Rule Dictionary <-> Registry Closure
 * File Path: scripts/validate-rule-dictionary-closure.ts
 * Architecture Role: Enforces a two-way closure between the presentation dictionaries and
 *   the engine rule registry so neither orphan translations nor untranslated canonical rules
 *   or id-echoing hollow entries can ship silently.
 * Dependencies & Triggers: Loads `<root>/dist/core/rules/registry` and
 *   `<root>/dist/core/praxis/presentation/dictionaries/*` via `createRequire`; invoked by
 *   `npm test` and root `test-gate-guards.js`.
 * Responsibilities:
 *   1. Assert every zh-CN and English key is a registered rule id (no orphan translations).
 *   2. Assert every canonical rule has a zh-CN entry (no untranslated emitted rule).
 *   3. Assert each entry carries real prose rather than echoing its own id (no hollow entry).
 *   4. Run negative and positive self-probes proving orphan and hollow detection actually reject.
 * Exit Semantics & Design Rationale: Exits 0 only when all closure assertions and probes hold,
 *   1 listing each violating id. No numeric floor is declared anywhere because counts drift.
 */

import * as assert from 'node:assert';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type * as EnDictModule from '../dist/core/praxis/presentation/dictionaries/en';
import type { PraxisRuleI18nEntry } from '../dist/core/praxis/presentation/i18n-types';
import type * as ZhCnDictModule from '../dist/core/praxis/presentation/dictionaries/zh-cn';
import type * as RegistryModule from '../dist/core/rules/registry';
import { resolvePackageRoot } from './common/runner-process';

interface AssertionOutcome {
    readonly name: string;
    readonly ok: boolean;
    readonly message?: string;
}

const loadDistModule = createRequire(__filename);
const ROOT = resolvePackageRoot(__dirname);
const { RULE_REGISTRY } = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'rules', 'registry'),
) as typeof RegistryModule;
const { ZH_CN_RULES } = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'praxis', 'presentation', 'dictionaries', 'zh-cn'),
) as typeof ZhCnDictModule;
const { EN_RULES } = loadDistModule(
    path.join(ROOT, 'dist', 'core', 'praxis', 'presentation', 'dictionaries', 'en'),
) as typeof EnDictModule;

/** Any CJK ideograph proves the prose was translated rather than left in English. */
const CJK_RE = /[\u4e00-\u9fa5]/;

const REGISTERED_IDS = new Set(RULE_REGISTRY.map((rule) => rule.id));
const CANONICAL_IDS = RULE_REGISTRY.filter((rule) => rule.canonical !== false).map(
    (rule) => rule.id,
);

function findOrphans(keys: readonly string[]): string[] {
    return keys.filter((key) => !REGISTERED_IDS.has(key));
}

function findMissing(table: Readonly<Record<string, PraxisRuleI18nEntry>>): string[] {
    return CANONICAL_IDS.filter((id) => !Object.prototype.hasOwnProperty.call(table, id));
}

function findHollow(
    table: Readonly<Record<string, Partial<PraxisRuleI18nEntry>>>,
    requiresCjk: boolean,
): string[] {
    return Object.entries(table)
        .filter(([id, entry]) => {
            if (typeof entry.name !== 'string' || entry.name.length === 0) return true;
            if (typeof entry.summary !== 'string' || entry.summary.length === 0) return true;
            if (typeof entry.remediation !== 'string' || entry.remediation.length === 0) {
                return true;
            }
            if (entry.name === id) return true;
            return requiresCjk && !CJK_RE.test(entry.name);
        })
        .map(([id]) => id);
}

function check(name: string, body: () => void, results: AssertionOutcome[]): void {
    try {
        body();
        results.push({ name, ok: true });
    } catch (error) {
        results.push({
            name,
            ok: false,
            message: error instanceof Error ? error.message : String(error),
        });
    }
}

function main(): void {
    const results: AssertionOutcome[] = [];

    check(
        'every zh-CN key names a registered rule',
        () => {
            const orphans = findOrphans(Object.keys(ZH_CN_RULES));
            assert.deepStrictEqual(orphans, [], `orphan zh-CN keys: ${orphans.join(', ')}`);
        },
        results,
    );

    check(
        'every English key names a registered rule',
        () => {
            const orphans = findOrphans(Object.keys(EN_RULES));
            assert.deepStrictEqual(orphans, [], `orphan en keys: ${orphans.join(', ')}`);
        },
        results,
    );

    check(
        'every canonical rule has a zh-CN entry',
        () => {
            const missing = findMissing(ZH_CN_RULES);
            assert.deepStrictEqual(
                missing,
                [],
                `canonical rules without zh-CN entry: ${missing.join(', ')}`,
            );
        },
        results,
    );

    check(
        'no zh-CN entry merely echoes its own id',
        () => {
            const hollow = findHollow(ZH_CN_RULES, true);
            assert.deepStrictEqual(hollow, [], `hollow zh-CN entries: ${hollow.join(', ')}`);
        },
        results,
    );

    check(
        'no English entry is empty or id-only',
        () => {
            const hollow = findHollow(EN_RULES, false);
            assert.deepStrictEqual(hollow, [], `hollow en entries: ${hollow.join(', ')}`);
        },
        results,
    );

    check(
        'orphan detection rejects an unregistered key and accepts a registered one',
        () => {
            const probe: Record<string, Record<string, never>> = { 'GHOST-RUL-999': {} };
            assert.deepStrictEqual(findOrphans(Object.keys(probe)), ['GHOST-RUL-999']);
            const sampleId = CANONICAL_IDS[0];
            assert.ok(sampleId, 'canonical rule registry must not be empty');
            const real: Record<string, Record<string, never>> = { [sampleId]: {} };
            assert.deepStrictEqual(findOrphans(Object.keys(real)), []);
        },
        results,
    );

    check(
        'hollow detection rejects an id-echoing entry and accepts a translated one',
        () => {
            const sampleId = CANONICAL_IDS[0];
            assert.ok(sampleId, 'canonical rule registry must not be empty');
            const echo: Record<string, Partial<PraxisRuleI18nEntry>> = {
                [sampleId]: { name: sampleId, summary: 's', remediation: 'r' },
            };
            assert.deepStrictEqual(findHollow(echo, true), [sampleId]);
            const translated: Record<string, Partial<PraxisRuleI18nEntry>> = {
                [sampleId]: { name: '实际规则名称', summary: '说明', remediation: '修复' },
            };
            assert.deepStrictEqual(findHollow(translated, true), []);
        },
        results,
    );

    const failed = results.filter((entry) => !entry.ok);
    for (const entry of results) {
        console.log(
            `${entry.ok ? 'PASS' : 'FAIL'} ${entry.name}${entry.ok ? '' : ` — ${entry.message}`}`,
        );
    }
    if (failed.length > 0) {
        console.error(`\n${failed.length}/${results.length} dictionary closure assertions failed.`);
        process.exit(1);
    }

    console.log(
        `\n${results.length}/${results.length} closure assertions hold ` +
            `(${Object.keys(ZH_CN_RULES).length} zh-CN / ${Object.keys(EN_RULES).length} en entries, ` +
            `${CANONICAL_IDS.length} canonical rules).`,
    );
}

main();
