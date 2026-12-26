/**
 * Module: Unit Tests — Facade & Trampoline Governance
 * File Path: tests/unit/governance/facade-governance.test.ts
 * Architecture Role: Verifies vacuous trampoline blocking (ARCH-ABS-001), substantive facade
 *     payload enforcement (ARCH-FAC-001), cognitive hop penalties, message descriptors,
 *     and SSOT rule-catalog registration.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `facade-governance-evaluator`, `cognitive-cost-model`, `messages/architecture`, and
 *     the workspace `scripts/common/rule-catalog.json` SSOT.
 * Responsibilities:
 *     1. Intercept vacuous forwarding trampolines with error-level `ARCH-ABS-001`;
 *     2. Allow substantive barrels, `Object.freeze` facades, and exempt test/spec files;
 *     3. Flag hollow facades below `DEFAULT_MIN_FACADE_ELOC` with warning-level `ARCH-FAC-001`;
 *     4. Verify cognitive hop penalty scaling, ArchitectureMessages descriptors, and catalog sync.
 * Exit Semantics & Design Rationale: Pure in-memory evaluator assertions plus read-only check
 *     of the single-source `rule-catalog.json` file.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
    DEFAULT_MIN_FACADE_ELOC,
    auditFacadeGovernance,
} from '../../../src/core/architecture/facade-governance-evaluator';
import { ArchitectureMessages } from '../../../src/core/messages/architecture';
import { evaluateNetCognitiveCost } from '../../../src/core/scoring/cognitive-cost-model';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const RULE_CATALOG_PATH = path.resolve(TEST_DIR, '../../../../scripts/common/rule-catalog.json');

const SUBSTANTIVE_BARREL = [
    '/**',
    ' * Module: Substantive Chinese Dictionary Barrel',
    ' */',
    "import { ZH_CN_ARCHITECTURE_RULES } from './zh-cn/rules-architecture';",
    "import { ZH_CN_GOVERNANCE_RULES } from './zh-cn/rules-governance';",
    "import { ZH_CN_LANGUAGE_RULES } from './zh-cn/rules-languages';",
    "import { ZH_CN_SECURITY_RULES } from './zh-cn/rules-security';",
    '',
    "export { ZH_CN_COMMON } from './zh-cn/common';",
    '',
    'export const ZH_CN_RULES = Object.freeze({',
    '    ...ZH_CN_ARCHITECTURE_RULES,',
    '    ...ZH_CN_LANGUAGE_RULES,',
    '    ...ZH_CN_GOVERNANCE_RULES,',
    '    ...ZH_CN_SECURITY_RULES,',
    '});',
    '',
].join('\n');

describe('Facade and trampoline governance evaluation', () => {
    it('intercepts vacuous trampolines (ARCH-ABS-001) and passes substantive barrels', () => {
        const trampoline = "/** Jump trampoline */\nexport * from './zh-cn/index';\n";
        const flagged = auditFacadeGovernance('src/dictionaries/zh-cn.ts', trampoline);
        expect(flagged.trampolineCount).toBe(1);
        expect(flagged.issues).toHaveLength(1);
        expect(flagged.issues[0].rule).toBe('ARCH-ABS-001');
        expect(flagged.issues[0].severity).toBe('error');
        expect(
            flagged.issues[0].message.toLowerCase().includes('vacuous forwarding trampoline') ||
                flagged.issues[0].message.includes('空包跳板'),
        ).toBe(true);

        const clean = auditFacadeGovernance('src/dictionaries/zh-cn.ts', SUBSTANTIVE_BARREL);
        expect(clean.trampolineCount).toBe(0);
        expect(clean.hollowFacadeCount).toBe(0);
        expect(clean.issues).toHaveLength(0);
    });

    it('detects hollow facades (ARCH-FAC-001) while exempting frozen facades and tests', () => {
        const hollowCode = '\nexport class UserFacade {\n    forward() { return true; }\n}\n';
        const hollow = auditFacadeGovernance('src/facades/user-facade.ts', hollowCode, {
            minFacadeEloc: DEFAULT_MIN_FACADE_ELOC,
        });
        expect(hollow.hollowFacadeCount).toBe(1);
        expect(hollow.issues).toHaveLength(1);
        expect(hollow.issues[0].rule).toBe('ARCH-FAC-001');
        expect(hollow.issues[0].severity).toBe('warning');

        const frozenCode =
            '\nexport class DataFacade {\n    static config = Object.freeze({ active: true });\n}\n';
        const frozen = auditFacadeGovernance('src/facades/data-facade.ts', frozenCode, {
            minFacadeEloc: DEFAULT_MIN_FACADE_ELOC,
        });
        expect(frozen.hollowFacadeCount).toBe(0);
        expect(frozen.issues).toHaveLength(0);

        const mockTrampoline = "export * from './mock';\n";
        expect(
            auditFacadeGovernance('tests/fixtures/test-facade.ts', mockTrampoline).issues,
        ).toHaveLength(0);
        expect(auditFacadeGovernance('src/sub/facade.spec.ts', mockTrampoline).issues).toHaveLength(
            0,
        );
    });
});

describe('Cognitive hop penalties, descriptors, and SSOT rule registration', () => {
    it('scales cognitive hop penalties and provides complete ArchitectureMessages descriptors', () => {
        expect(evaluateNetCognitiveCost('src/sample.ts', [], 0, 0).hopPenalty).toBe(0);
        expect(evaluateNetCognitiveCost('src/sample.ts', [], 0, 1).hopPenalty).toBe(3.0);
        expect(evaluateNetCognitiveCost('src/sample.ts', [], 0, 2).hopPenalty).toBe(6.0);

        const trampolineMsg = ArchitectureMessages.VACUOUS_TRAMPOLINE_MODULE('test/a.ts', './b');
        expect(trampolineMsg.message.toLowerCase()).toContain('vacuous forwarding trampoline');
        expect((trampolineMsg.suggestion ?? '').length).toBeGreaterThan(0);
        expect((trampolineMsg.rationale ?? '').length).toBeGreaterThan(0);

        const hollowMsg = ArchitectureMessages.HOLLOW_FACADE_PAYLOAD('test/facade.ts', 5, 15);
        expect(hollowMsg.message.toLowerCase()).toContain('hollow facade module');
        expect((hollowMsg.suggestion ?? '').length).toBeGreaterThan(0);
    });

    it('registers ARCH-ABS-001 and ARCH-FAC-001 in the workspace SSOT rule catalog', () => {
        expect(fs.existsSync(RULE_CATALOG_PATH)).toBe(true);
        const catalog = JSON.parse(fs.readFileSync(RULE_CATALOG_PATH, 'utf8')) as {
            rules?: Array<{ id?: string }> | Record<string, { id?: string }>;
        };
        const entries = Array.isArray(catalog.rules)
            ? catalog.rules
            : Object.values(catalog.rules ?? {});
        expect(entries.some((entry) => entry.id === 'ARCH-ABS-001')).toBe(true);
        expect(entries.some((entry) => entry.id === 'ARCH-FAC-001')).toBe(true);
    });
});
