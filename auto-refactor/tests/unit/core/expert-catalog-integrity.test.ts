/**
 * Module: Unit Test — MoE Expert Catalog Integrity & Matrix Derivation
 * File Path: tests/unit/core/expert-catalog-integrity.test.ts
 * Architecture Role: Verifies that EXPERT_CATALOG is the authoritative 32-expert SSOT,
 *   enforces C-04 security fallback invariants, and derives category/archetype matrices.
 * Dependencies & Triggers: Consumes vitest and src/core/experts; executed via `vitest run`
 *   or `npm run validate-expert-manifest`.
 * Responsibilities:
 *   1. Assert EXPERT_CATALOG contains 32 entries and passes validateExpertManifest;
 *   2. Assert security-family experts never declare fallback 'skip';
 *   3. Assert dynamic category and archetype matrices populate expected partitions.
 * Exit Semantics & Design Rationale: Pure deterministic unit tests; zero disk or network I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    EXPERT_CATALOG,
    deriveArchetypeMatrix,
    deriveCategoryMatrix,
    validateExpertManifest,
} from '../../../src/core/experts';

describe('MoE Expert Catalog Integrity (C-01, C-02, C-04, N-08)', () => {
    it('contains exactly 32 experts and passes structural validation', () => {
        expect(Array.isArray(EXPERT_CATALOG)).toBe(true);
        expect(EXPERT_CATALOG).toHaveLength(32);
        expect(() => validateExpertManifest(EXPERT_CATALOG)).not.toThrow();
    });

    it('forbids skip fallback on all security-family experts', () => {
        const securityExperts = EXPERT_CATALOG.filter((e) => e.governance.isSecurityFamily);
        expect(securityExperts.length).toBeGreaterThan(0);

        for (const expert of securityExperts) {
            expect(expert.serving.fallback).not.toBe('skip');
            expect(['escalate-deep', 'block']).toContain(expert.serving.fallback);
        }

        const invalidCatalog = EXPERT_CATALOG.map((expert, idx) =>
            idx === 0 && expert.governance.isSecurityFamily
                ? { ...expert, serving: { ...expert.serving, fallback: 'skip' as const } }
                : idx === 0
                  ? {
                        ...expert,
                        governance: { ...expert.governance, isSecurityFamily: true },
                        serving: { ...expert.serving, fallback: 'skip' as const },
                    }
                  : expert,
        );
        expect(() => validateExpertManifest(invalidCatalog)).toThrow(/SECURITY_FALLBACK_VIOLATION/);
    });

    it('dynamically derives non-empty category matrices from the catalog', () => {
        const categoryMatrix = deriveCategoryMatrix(EXPERT_CATALOG);
        expect(categoryMatrix.LITERAL_ONLY.length).toBeGreaterThan(0);
        expect(categoryMatrix.CONTROL_FLOW.length).toBeGreaterThan(0);
        expect(categoryMatrix.INTERFACE_SIGNATURE.length).toBeGreaterThan(0);
        expect(categoryMatrix.IMPORT_EXPORT.length).toBeGreaterThan(0);
        expect(categoryMatrix.GENERAL_CODE).toHaveLength(EXPERT_CATALOG.length);
    });

    it('dynamically derives archetype matrices including stdlib activation', () => {
        const archetypeMatrix = deriveArchetypeMatrix(EXPERT_CATALOG);
        expect(archetypeMatrix.demo.length).toBeGreaterThan(0);
        expect(archetypeMatrix.web.length).toBeGreaterThan(0);
        expect(archetypeMatrix.game.length).toBeGreaterThan(0);
        expect(archetypeMatrix.library.length).toBeGreaterThan(0);
        expect(archetypeMatrix.stdlib.length).toBeGreaterThan(0);
        expect(archetypeMatrix.stdlib).toContain('stdlib');
        expect(archetypeMatrix.systems_runtime.length).toBeGreaterThan(0);
        expect(archetypeMatrix.systems_runtime).toContain('stdlib');
    });
});
