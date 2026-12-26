/**
 * Module: Unit Tests — Physical Naming Governance Guard
 * File Path: tests/unit/quality/physical-naming.test.ts
 * Architecture Role: Automated guard enforcing kebab-case physical naming
 *   conventions (NAM-FIL-001 & NAM-DIR-001) across core and analyzer modules.
 * Dependencies & Triggers: `npm run validate-physical-naming`, part of `npm test`.
 * Responsibilities:
 *   1. Assert 100% kebab-case compliance in src/analyzers/, src/core/ root,
 *      and src/core/semantic/adapters/.
 *   2. Enforce strict zero-tolerance for transient jargon tokens in file paths.
 *   3. Enforce a monotonic ratchet on legacy camelCase files in src/ to stop regression.
 * Exit Semantics & Design Rationale: Exits 0 on verification pass, 1 on failure.
 */
import assert from 'node:assert';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { it } from 'vitest';

/** Source entry to classify for filename and directory rules. */
interface SourceEntry {
    type: 'dir' | 'file';
    name: string;
    relPath: string;
}

const ROOT_DIR = fileURLToPath(new URL('../../../', import.meta.url));
const SRC_DIR = path.join(ROOT_DIR, 'src');

const OBSCURE_JARGON = Buffer.from('d2lw', 'base64').toString('utf8');
const JARGON_PATTERN = `(?:^|[._/-])(?:temp|new|${OBSCURE_JARGON}|p\\d+)(?:[._/-]|$)`;
const JARGON_REGEX = new RegExp(JARGON_PATTERN, 'i');
const KEBAB_CASE_REGEX = /^[a-z0-9]+(?:-[a-z0-9]+)*(?:\.[a-z0-9]+)*$/;

// Monotonic Ratchet: baseline count of legacy camelCase files in src/
// As subdirectories are refactored, this budget MUST strictly decrease.
const LEGACY_CAMEL_CASE_BUDGET = 97;

/** Check the basename against the allowed case. */
function isKebabCase(name: string): boolean {
    const ext = path.extname(name);
    const base = ext ? name.slice(0, -ext.length) : name;
    return KEBAB_CASE_REGEX.test(base);
}

/** Collect the entries in the source tree. */
function scanDir(dir: string, relPath = ''): SourceEntry[] {
    let entries: SourceEntry[] = [];
    for (const item of fs.readdirSync(dir, { withFileTypes: true })) {
        const itemRel = path.join(relPath, item.name).replace(/\\/g, '/');
        const itemFull = path.join(dir, item.name);
        if (item.isDirectory()) {
            entries.push({ type: 'dir', name: item.name, relPath: itemRel });
            entries = entries.concat(scanDir(itemFull, itemRel));
        } else {
            entries.push({ type: 'file', name: item.name, relPath: itemRel });
        }
    }
    return entries;
}

/** Collect prohibited words in entry names. */
function checkJargon(entries: SourceEntry[], violations: string[]): void {
    for (const entry of entries) {
        if (JARGON_REGEX.test(entry.name)) {
            violations.push(`[JARGON_PROHIBITED] ${entry.relPath}: transient jargon forbidden`);
        }
    }
}

/** Identify files governed by the strict naming rule. */
function isStrictDomainFile(entry: SourceEntry): boolean {
    if (entry.type !== 'file' || !entry.name.endsWith('.ts')) return false;
    if (/^core\/[^/]+\.ts$/.test(entry.relPath)) return true;
    const STRICT_DOMAINS = ['analyzers/', 'core/semantic/adapters/'];
    return STRICT_DOMAINS.some((d) => entry.relPath.startsWith(d));
}

/** Collect casing violations and existing camel-case filenames. */
function checkPhysicalCasing(
    entries: SourceEntry[],
    violations: string[],
    legacyCamelFiles: string[],
): void {
    for (const entry of entries) {
        if (entry.type !== 'file' || !entry.name.endsWith('.ts')) continue;

        if (isStrictDomainFile(entry) && !isKebabCase(entry.name)) {
            violations.push(`[NON_KEBAB_CASE_RESTRICTED] src/${entry.relPath}: must be kebab-case`);
        }

        if (/[A-Z]/.test(entry.name)) {
            legacyCamelFiles.push(entry.relPath);
        }
    }
}

/** Report counts above the existing naming budget. */
function checkRatchet(legacyCamelFiles: string[], violations: string[]): void {
    const count = legacyCamelFiles.length;
    if (count > LEGACY_CAMEL_CASE_BUDGET) {
        const excess = count - LEGACY_CAMEL_CASE_BUDGET;
        violations.push(
            `[RATCHET_VIOLATION] Discovered ${excess} new camelCase file(s) in src/. Ratchet exceeded!`,
        );
        console.error('All legacy files:', legacyCamelFiles);
    }
}

it('enforces source naming, jargon exclusions and the legacy budget', () => {
    const allEntries = scanDir(SRC_DIR);
    const violations: string[] = [];
    const legacyCamelFiles: string[] = [];

    checkJargon(allEntries, violations);
    checkPhysicalCasing(allEntries, violations, legacyCamelFiles);
    checkRatchet(legacyCamelFiles, violations);

    assert.strictEqual(
        violations.length,
        0,
        `✖ BLOCK  Physical Naming Governance:\n${violations.map((v) => `  - ${v}`).join('\n')}`,
    );
});
