/**
 * Module: Unit Tests — Governance Exemptions Ledger Guard
 * File Path: tests/unit/quality/governance-exemptions.test.ts
 * Architecture Role: Validates the centralized governance exemption ledger (C-03, N-04, N-05).
 *   Enforces exact file paths (no globs), mandatory ownership, non-empty reasons, non-expired
 *   expiration timestamps, and strict prohibition of security family exemptions or inline
 *   self-exemptions.
 * Dependencies & Triggers: Run via `npm test` or `node tests/unit/quality/governance-exemptions.test.ts`.
 * Responsibilities: Validate exemption ledger entries, path exactness, and absence of inline
 *   self-exemptions.
 * Exit Semantics & Design Rationale: Exits 0 on verification pass, 1 on failure.
 */
import assert from 'node:assert';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

const ROOT = fileURLToPath(new URL('../../../', import.meta.url));
const LEDGER_PATH = path.join(ROOT, 'governance-exemptions.json');

const GLOB_CHARS = /[*?{}\[\]]/;

it('enforces the exemption ledger format, ownership, paths and expiration', () => {
    assert(fs.existsSync(LEDGER_PATH), `Exemption ledger must exist at ${LEDGER_PATH}`);
    const exemptions: unknown = JSON.parse(fs.readFileSync(LEDGER_PATH, 'utf8'));
    assert(Array.isArray(exemptions), 'governance-exemptions.json must be a JSON array');
    const now = Date.now();
    for (const [i, value] of (exemptions as unknown[]).entries()) {
        assert(typeof value === 'object' && value !== null, `Item #${i}: expected an object`);
        const item = value as Record<string, unknown>;
        const idx = `Item #${i} (${item.ruleId || 'unknown'}:${item.file || 'unknown'})`;

        // 1. Mandatory fields (C-03)
        assert(item.ruleId && typeof item.ruleId === 'string', `${idx}: must have ruleId`);
        assert(item.file && typeof item.file === 'string', `${idx}: must have file`);
        assert(item.owner && typeof item.owner === 'string', `${idx}: must have owner`);
        assert(item.reason && typeof item.reason === 'string', `${idx}: must have reason`);
        assert(item.expiresAt && typeof item.expiresAt === 'string', `${idx}: must have expiresAt`);

        // 2. Exact file path only — globs strictly prohibited (C-03)
        assert(
            !GLOB_CHARS.test(item.file),
            `${idx}: globs are forbidden in file path: ${item.file}`,
        );
        const targetFile = path.join(ROOT, item.file);
        assert(
            fs.existsSync(targetFile),
            `${idx}: exempted file does not exist on disk: ${item.file}`,
        );

        // 3. Expiration date check (C-03)
        const expTime = Date.parse(item.expiresAt);
        assert(
            !Number.isNaN(expTime),
            `${idx}: invalid ISO date format for expiresAt: ${item.expiresAt}`,
        );
        assert(
            expTime > now,
            `${idx}: exemption expired on ${item.expiresAt} (current time: ${new Date(now).toISOString()})`,
        );

        // 4. Security family prohibition (N-05: security rules cannot be exempted or downgraded)
        const isSecurityRule = /^SEC-|^secret-|^secrets/i.test(item.ruleId);
        assert(
            !isSecurityRule,
            `${idx}: security family rules (SEC-*) are strictly prohibited from exemption`,
        );
    }
});

const INLINE_EXEMPTION_PATTERN =
    /(?:#|\/\/|\/\*)\s*(?:allow-root|bypass-security|skip-gate|allow-unsafe|no-audit)\b/i;
const SRC_DIR = path.join(ROOT, 'src');

/** Find prohibited inline exemption directives in a source file. */
function inspectFileForInlineExemptions(filePath: string, violations: string[]): void {
    const content = fs.readFileSync(filePath, 'utf8');
    const lines = content.split(/\r?\n/);
    for (let lineNum = 0; lineNum < lines.length; lineNum++) {
        if (INLINE_EXEMPTION_PATTERN.test(lines[lineNum])) {
            violations.push(
                `${path.relative(ROOT, filePath)}:${lineNum + 1}: ${lines[lineNum].trim()}`,
            );
        }
    }
}

/** Traverse source files that can contain exemption directives. */
function scanForInlineExemptions(dir: string, violations: string[] = []): string[] {
    if (!fs.existsSync(dir)) return violations;
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            scanForInlineExemptions(full, violations);
        } else if (/\.(ts|js|json|md)$/.test(entry.name)) {
            inspectFileForInlineExemptions(full, violations);
        }
    }
    return violations;
}

it('rejects prohibited inline self-exemptions in engine source', () => {
    const violations = scanForInlineExemptions(SRC_DIR);
    expect(violations).toEqual([]);
});
