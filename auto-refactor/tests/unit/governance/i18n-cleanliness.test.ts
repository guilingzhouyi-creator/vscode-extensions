/**
 * Module: Unit Test — Internationalization & Kernel Cleanliness Guard
 * File Path: tests/unit/governance/i18n-cleanliness.test.ts
 * Architecture Role: Regression guard enforcing the strict boundary between engine core
 *   diagnostics (100% normalized English for LLM Agents and parsers) and presentation
 *   dictionaries (localized human-facing translations).
 * Dependencies & Triggers: Consumes vitest, node:fs, node:path, ZH_CN_RULES, and RULE_REGISTRY;
 *   executed via `vitest run` or `npm run validate-i18n-cleanliness`.
 * Responsibilities:
 *   1. Verify that no diagnostic field in `src/` (excluding `dictionaries/`) contains CJK chars;
 *   2. Verify that `zh-cn.ts` and `zh-cn/` exist and cover every canonical rule in RULE_REGISTRY.
 * Exit Semantics & Design Rationale: Read-only source scan plus live registry parity assertions.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ZH_CN_RULES } from '../../../src/core/praxis/presentation/dictionaries/zh-cn';
import { RULE_REGISTRY } from '../../../src/core/rules/registry';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(TEST_DIR, '../../..');
const SRC_DIR = path.join(ROOT, 'src');
const CHINESE_CHAR_RE = /[\u4e00-\u9fa5]/;

const DIAGNOSTIC_FIELD_PREFIXES = [
    'message:',
    'suggestion:',
    'reason:',
    'rationale:',
    'description:',
    'summary:',
    'remediation:',
    'name:',
] as const;

interface DiagnosticViolation {
    file: string;
    line: number;
    content: string;
}

/**
 * Recursively collect TypeScript and JavaScript source files outside dictionary directories.
 *
 * @param dir - Directory path to scan.
 * @returns List of absolute source file paths.
 */
function scanEngineSources(dir: string): string[] {
    const results: string[] = [];
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            if (entry.name === 'dictionaries') continue;
            results.push(...scanEngineSources(fullPath));
        } else if (entry.isFile() && (entry.name.endsWith('.ts') || entry.name.endsWith('.js'))) {
            results.push(fullPath);
        }
    }
    return results;
}

/**
 * Inspect diagnostic property lines in a single file for non-English Chinese characters.
 *
 * @param filePath - Absolute source file path.
 * @returns List of discovered violations with relative file, line number, and trimmed line.
 */
function findDiagnosticViolations(filePath: string): DiagnosticViolation[] {
    const content = fs.readFileSync(filePath, 'utf8');
    const lines = content.split('\n');
    const rel = path.relative(ROOT, filePath).replace(/\\/g, '/');
    const violations: DiagnosticViolation[] = [];

    lines.forEach((line, idx) => {
        const trimmed = line.trim();
        const isDiagnosticField = DIAGNOSTIC_FIELD_PREFIXES.some((prefix) =>
            trimmed.startsWith(prefix),
        );
        if (isDiagnosticField && CHINESE_CHAR_RE.test(trimmed)) {
            violations.push({
                file: rel,
                line: idx + 1,
                content: trimmed,
            });
        }
    });

    return violations;
}

describe('Internationalization & Kernel Cleanliness Guard', () => {
    it('keeps engine diagnostic fields outside dictionaries free of Chinese characters', () => {
        const files = scanEngineSources(SRC_DIR);
        expect(files.length).toBeGreaterThan(0);

        const violations = files.flatMap((file) => findDiagnosticViolations(file));
        expect(violations).toEqual([]);
    });

    it('provides complete zh-cn presentation dictionary coverage for all canonical rules', () => {
        const dictFacadePath = path.join(
            SRC_DIR,
            'core',
            'praxis',
            'presentation',
            'dictionaries',
            'zh-cn.ts',
        );
        const dictModularDir = path.join(
            SRC_DIR,
            'core',
            'praxis',
            'presentation',
            'dictionaries',
            'zh-cn',
        );

        expect(fs.existsSync(dictFacadePath)).toBe(true);
        expect(fs.existsSync(dictModularDir)).toBe(true);
        expect(ZH_CN_RULES).toBeDefined();
        expect(ZH_CN_RULES['STDLIB-PANIC-001']).toBeDefined();

        const canonicalIds = RULE_REGISTRY.filter((rule) => rule.canonical).map((rule) => rule.id);
        const missingCanonical = canonicalIds.filter((id) => !ZH_CN_RULES[id]);

        expect(missingCanonical).toEqual([]);
        expect(Object.keys(ZH_CN_RULES).length).toBeGreaterThanOrEqual(canonicalIds.length);
    });
});
