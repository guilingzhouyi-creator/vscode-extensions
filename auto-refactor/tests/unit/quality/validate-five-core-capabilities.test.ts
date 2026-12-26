/**
 * Module: Unit Tests — Five Core Architectural Governance Capabilities
 * File Path: tests/unit/quality/validate-five-core-capabilities.test.ts
 * Architecture Role: End-to-end integration test validating Spatiotemporal Complexity,
 *   Data Architecture, Test Modernity, Dependency Layout, Architecture Decoupling, and
 *   Constant Governance rules against an isolated sandbox project.
 * Dependencies & Triggers: Loads built dist/api scan() via createRequire and fixture sources
 *   from validate-five-core-fixtures.ts; executed under vitest.
 * Responsibilities:
 *   1. Assert CPX-SPACE-001 / CPX-AMP-001 and DAT-NPL-001 / DAT-QRY-001 detection.
 *   2. Assert TST-SKP-001 / TST-TAU-001 / TST-ILS-001 and DEP-WLD / DEP-LAZ / DEP-RES-001.
 *   3. Assert ARCH-HDL-001 / ARCH-CFG-001 / ARCH-GLB-001 and nested-constant detection.
 * Exit Semantics & Design Rationale: Uses isolated os.tmpdir() sandbox cleaned in afterAll.
 */

import * as fs from 'fs';
import { createRequire } from 'node:module';
import * as os from 'os';
import * as path from 'path';
import { afterAll, describe, expect, it } from 'vitest';
import {
    COMPLEXITY_HOT_SOURCE,
    DATA_ARCH_ORDER_SOURCE,
    DOMAIN_ORDER_ENTITY_SOURCE,
    FIVE_CORE_CONFIG,
    SERVICE_LAYOUT_SOURCE,
    TEST_MODERNITY_SAMPLE_SOURCE,
} from './validate-five-core-fixtures';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const tempDirs: string[] = [];

describe('Five Core Architectural Governance Capabilities', () => {
    afterAll(() => {
        const resolvedTmp = path.resolve(os.tmpdir());
        for (const dir of tempDirs) {
            const resolvedDir = path.resolve(dir);
            if (resolvedDir.startsWith(resolvedTmp) && resolvedDir !== resolvedTmp) {
                fs.rmSync(resolvedDir, { recursive: true, force: true });
            }
        }
    });

    it('detects all five core capability rule families plus nested-constant in a sandbox scan', async () => {
        const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-five-caps-test-'));
        tempDirs.push(tmpDir);

        fs.writeFileSync(
            path.join(tmpDir, 'auto-refactor.config.json'),
            JSON.stringify(FIVE_CORE_CONFIG, null, 2),
        );
        fs.writeFileSync(path.join(tmpDir, 'complexity_hot.ts'), COMPLEXITY_HOT_SOURCE);
        fs.writeFileSync(path.join(tmpDir, 'order_controller.ts'), DATA_ARCH_ORDER_SOURCE);
        fs.writeFileSync(path.join(tmpDir, 'user_service.test.ts'), TEST_MODERNITY_SAMPLE_SOURCE);
        fs.writeFileSync(path.join(tmpDir, 'service_layout.ts'), SERVICE_LAYOUT_SOURCE);
        const domainDir = path.join(tmpDir, 'domain');
        fs.mkdirSync(domainDir, { recursive: true });
        fs.writeFileSync(path.join(domainDir, 'order_entity.ts'), DOMAIN_ORDER_ENTITY_SOURCE);

        const report = await scan({
            root: tmpDir,
            cache: false,
            logLevel: 'silent',
            analyzers: [
                'constants',
                'complexity',
                'data-architecture',
                'test-modernity',
                'dependency-layout',
                'architecture',
            ],
        });

        const rules = new Set(report.issues.map((issue) => issue.rule));
        expect(rules.has('CPX-SPACE-001')).toBe(true);
        expect(rules.has('CPX-AMP-001')).toBe(true);
        expect(rules.has('DAT-NPL-001')).toBe(true);
        expect(rules.has('DAT-QRY-001')).toBe(true);
        expect(rules.has('TST-SKP-001')).toBe(true);
        expect(rules.has('TST-TAU-001')).toBe(true);
        expect(rules.has('TST-ILS-001')).toBe(true);
        expect(rules.has('DEP-WLD-001')).toBe(true);
        expect(rules.has('DEP-LAZ-001')).toBe(true);
        expect(rules.has('DEP-RES-001')).toBe(true);
        expect(rules.has('ARCH-HDL-001')).toBe(true);
        expect(rules.has('ARCH-CFG-001')).toBe(true);
        expect(rules.has('ARCH-GLB-001')).toBe(true);
        expect(rules.has('nested-constant')).toBe(true);
    });
});
