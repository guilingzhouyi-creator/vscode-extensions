/**
 * Module: Unit Test — Report Schema Conformance
 * File Path: tests/unit/reporting/validate-report-schema.test.ts
 * Architecture Role: Asserts that reports produced by the built engine satisfy the
 *   published `report.schema.json` before and after JSON serialization as well as in the
 *   unmeasured `N/A` quality score shape.
 * Dependencies & Triggers: Consumes vitest, transitive `ajv`, `report.schema.json`, and
 *   built `dist/api.js` (`scan`); executed via `vitest run` or `test-parallel`.
 * Responsibilities: Compile report.schema.json, validate a live full-analysis report,
 *   validate JSON round-trip serialization, and validate the unmeasured quality payload.
 * Exit Semantics & Design Rationale: Uses an isolated `os.tmpdir()` fixture cleaned up
 *   unconditionally in `afterAll` with path-jail validation.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, describe, expect, it } from 'vitest';

interface AjvValidationError {
    instancePath?: string;
    message?: string;
    keyword?: string;
}

interface SchemaValidator {
    (data: unknown): boolean;
    errors?: AjvValidationError[] | null;
}

interface AjvConstructor {
    new (options?: { allErrors?: boolean; strict?: boolean }): {
        compile(schema: unknown): SchemaValidator;
    };
}

const requireFromHere = createRequire(import.meta.url);
const Ajv = requireFromHere('ajv') as AjvConstructor;
const { scan } = requireFromHere('../../../dist/api.js') as typeof import('../../../src/api');

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const AUTO_ROOT = path.resolve(TEST_DIR, '../../..');
const SCHEMA_PATH = path.join(AUTO_ROOT, 'report.schema.json');
const SANDBOX_BASE = fs.realpathSync(os.tmpdir());
const createdSandboxes: string[] = [];

function buildValidator(): SchemaValidator {
    const schema: unknown = JSON.parse(fs.readFileSync(SCHEMA_PATH, 'utf8'));
    const ajv = new Ajv({ allErrors: true, strict: false });
    return ajv.compile(schema);
}

function assertValidReport(validate: SchemaValidator, report: unknown, label: string): void {
    const valid = validate(report);
    if (!valid) {
        const detail = (validate.errors ?? [])
            .slice(0, 8)
            .map((err) => `${err.instancePath || '/'} ${err.message} (${err.keyword})`)
            .join('\n');
        throw new Error(`${label} violates report.schema.json:\n${detail}`);
    }
    expect(valid).toBe(true);
}

afterAll(() => {
    for (const dir of createdSandboxes) {
        if (!fs.existsSync(dir)) continue;
        const resolved = fs.realpathSync(dir);
        if (!resolved.startsWith(`${SANDBOX_BASE}${path.sep}`)) continue;
        try {
            fs.rmSync(resolved, { recursive: true, force: true });
        } catch {
            // Best-effort cleanup for transient Windows file handles.
        }
    }
});

describe('Report Schema Conformance', () => {
    it('validates live scan reports, JSON roundtrips, and unmeasured N/A shapes against report.schema.json', async () => {
        const validate = buildValidator();
        const dir = fs.mkdtempSync(path.join(SANDBOX_BASE, 'ar-schema-'));
        createdSandboxes.push(dir);

        const src = path.join(dir, 'sample.ts');
        fs.writeFileSync(
            src,
            [
                'export function connect(host: string, port: number): string {',
                '    const password = "hardcoded-secret";',
                '    return host + ":" + port + password;',
                '}',
                '',
            ].join('\n'),
            'utf8',
        );

        const report = await scan({
            root: dir,
            include: ['**/*.ts'],
            logLevel: 'silent',
            cache: false,
            workers: 1,
        });
        assertValidReport(validate, report, 'full-analysis report');

        const roundTripped = JSON.parse(JSON.stringify(report)) as typeof report;
        assertValidReport(validate, roundTripped, 'report after JSON round trip');

        if (roundTripped.qualityScore) {
            const score = roundTripped.qualityScore;
            expect(typeof score.compositeScore === 'number' || score.compositeScore === null).toBe(
                true,
            );
            expect(['A+', 'A', 'B', 'C', 'D', 'F', 'N/A']).toContain(score.grade);
        }

        const unmeasured = {
            ...report,
            qualityScore: {
                indices: {},
                compositeScore: null,
                grade: 'N/A',
                confidence: 0.6,
                coverage: 0,
                weights: {},
                notEvaluated: [],
                evaluatedBy: {},
                deductionsByDimension: {},
            },
            fileQualityScores: {},
        };
        assertValidReport(validate, unmeasured, 'unmeasured quality score');
    });
});
