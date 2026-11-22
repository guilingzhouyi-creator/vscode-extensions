/**
 * Module: Unit Test — Agent Audit Schema (AAS v1.0) Sidecar Coverage Guard
 * File Path: tests/unit/reporting/validate-sidecar-coverage.test.ts
 * Architecture Role: Enforces that every persisted report artifact in reports/ has an
 *   Agent-Native AAS v1.0 sidecar (*.aas.json) beside it, and that zero legacy CAS v3
 *   (*.cas.json) sidecars exist on disk.
 * Dependencies & Triggers: Consumes vitest, node:fs, and node:path; executed via
 *   `vitest run` or `test-parallel` filter `validate-sidecar-coverage`.
 * Responsibilities: Classify reports/ JSON artifacts, assert AAS v1.0 sibling schemas and
 *   executive health scores, and reject lingering legacy CAS v3 artifacts.
 * Exit Semantics & Design Rationale: Read-only audit over auto-refactor/reports/.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPORTS_DIR = path.resolve(TEST_DIR, '../../../reports');
const JSON_SUFFIX = '.json';
const AAS_SUFFIX = '.aas.json';
const AAS_SCHEMA = 'aas-v1';
const CAS_SUFFIX = '.cas.json';

interface SidecarPayload {
    schema?: unknown;
    health?: {
        score?: unknown;
    } | null;
}

function listFilesWithSuffix(suffix: string, excludeDerived: boolean): string[] {
    if (!fs.existsSync(REPORTS_DIR)) return [];
    return fs
        .readdirSync(REPORTS_DIR, { withFileTypes: true })
        .filter((entry) => entry.isFile() && entry.name.endsWith(suffix))
        .filter(
            (entry) =>
                !excludeDerived ||
                (!entry.name.endsWith(AAS_SUFFIX) && !entry.name.endsWith(CAS_SUFFIX)),
        )
        .map((entry) => path.join(REPORTS_DIR, entry.name))
        .sort();
}

function isReportArtifact(sourcePath: string): boolean {
    try {
        const parsed: unknown = JSON.parse(fs.readFileSync(sourcePath, 'utf8'));
        if (!parsed || typeof parsed !== 'object') return false;
        const payload = parsed as Record<string, unknown>;
        return Boolean(
            payload.schema === AAS_SCHEMA ||
            payload.summary ||
            payload.baselineMetrics ||
            Array.isArray(payload.issues) ||
            payload.cai !== undefined ||
            payload.health !== undefined,
        );
    } catch {
        return false;
    }
}

describe('AAS v1.0 Sidecar Coverage Guard', () => {
    it('ensures zero legacy *.cas.json artifacts remain in reports/', () => {
        const legacyCas = listFilesWithSuffix(CAS_SUFFIX, false);
        expect(legacyCas).toEqual([]);
    });

    it('ensures every recognizable report artifact carries a valid AAS v1.0 sidecar', () => {
        const artifacts = listFilesWithSuffix(JSON_SUFFIX, true);
        expect(artifacts.length).toBeGreaterThan(0);

        const reports = artifacts.filter((artifact) => isReportArtifact(artifact));
        expect(reports.length).toBeGreaterThan(0);

        for (const reportPath of reports) {
            const aasPath = `${reportPath.slice(0, -JSON_SUFFIX.length)}${AAS_SUFFIX}`;
            expect(fs.existsSync(aasPath)).toBe(true);

            const aas = JSON.parse(fs.readFileSync(aasPath, 'utf8')) as SidecarPayload;
            expect(aas.schema).toBe(AAS_SCHEMA);
            expect(typeof aas.health).toBe('object');
            expect(aas.health).not.toBeNull();
            expect(Number.isFinite(aas.health?.score)).toBe(true);
        }
    });
});
