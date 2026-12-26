/**
 * Module: Unit Tests — Config-Driven Architecture Recognition
 * File Path: tests/unit/architecture/config-driven-architecture.test.ts
 * Architecture Role: Verifies Config-Driven Architecture (CDA) recognition, anti-pattern
 *     detectors (`ARCH-CFG-002` through `ARCH-CFG-007`), token-boundary key matching,
 *     and scale-calibrated CDAMS maturity scoring.
 * Dependencies & Triggers: Executed by Vitest (`npm test` / `npm run test:unit`); consumes
 *     `auditConfigDrivenArchitecture` from `src/core/architecture/config-driven-architecture`.
 * Responsibilities:
 *     1. Verify high-maturity clean CDA projects score >= 80 with 0 issues;
 *     2. Detect dead keys (`ARCH-CFG-002`), duplicate keys (`ARCH-CFG-003`), domain `process.env`
 *        (`ARCH-CFG-004`), scattered access (`ARCH-CFG-005`), domain I/O (`ARCH-CFG-006`),
 *        and small-project over-abstraction (`ARCH-CFG-007`);
 *     3. Verify scale calibration bonus and word-boundary matching (`port` vs `import`).
 * Exit Semantics & Design Rationale: Pure deterministic in-memory evaluation tests.
 */

import { describe, expect, it } from 'vitest';
import { auditConfigDrivenArchitecture } from '../../../src/core/architecture/config-driven-architecture';

describe('Config-Driven Architecture clean maturity and scale calibration', () => {
    it('scores clean config-driven projects high with zero ARCH-CFG violations', () => {
        const files = [
            {
                filePath: 'config/game_rules.json',
                content: JSON.stringify({
                    max_retries: 3,
                    timeout_ms: 5000,
                    feature_flag_pvp: true,
                }),
            },
            {
                filePath: 'src/domain/battle.ts',
                content:
                    'export function executeBattle(config: { max_retries: number; ' +
                    'feature_flag_pvp: boolean }) {\n' +
                    '  if (config.feature_flag_pvp) return config.max_retries > 0;\n' +
                    '  return false;\n}',
                isDomainCore: true,
            },
            {
                filePath: 'src/infra/config_provider.ts',
                content: 'export function loadConfig() { return { timeout_ms: 5000 }; }',
            },
        ];

        const assessment = auditConfigDrivenArchitecture(files, { fileCount: 3, domainCount: 1 });
        expect(assessment.maturityScore).toBeGreaterThanOrEqual(80);
        expect(assessment.maturityLevel).toBeGreaterThanOrEqual(3);
        expect(assessment.issues).toHaveLength(0);
    });
});

describe('Config-Driven Architecture elastic scale and word boundaries', () => {
    it('applies elastic tolerance for small scale profiles and word-boundary matching', () => {
        const smallFiles = [
            { filePath: 'config/simple.json', content: '{"rate": 1.5}' },
            { filePath: 'src/core/calc.ts', content: 'const ratio = rate;', isDomainCore: true },
        ];
        const smallAssessment = auditConfigDrivenArchitecture(smallFiles, {
            fileCount: 5,
            domainCount: 1,
        });
        const largeAssessment = auditConfigDrivenArchitecture(smallFiles, {
            fileCount: 300,
            domainCount: 15,
        });
        expect(smallAssessment.maturityScore).toBeGreaterThanOrEqual(largeAssessment.maturityScore);

        const boundaryAssessment = auditConfigDrivenArchitecture(
            [
                { filePath: 'config/network.json', content: JSON.stringify({ port: 8080 }) },
                {
                    filePath: 'src/domain/app.ts',
                    content:
                        "import { something } from 'somewhere';\nconst localVal = 42;\n" +
                        'console.log(localVal);',
                    isDomainCore: true,
                },
            ],
            { fileCount: 2, domainCount: 1 },
        );
        const deadIssue = boundaryAssessment.issues.find((item) => item.rule === 'ARCH-CFG-002');
        expect(deadIssue?.message).toContain('port');
    });
});

describe('Config-Driven Architecture dead, duplicate, and env rules (002..004)', () => {
    it('flags dead keys (ARCH-CFG-002) and duplicate config definitions (ARCH-CFG-003)', () => {
        const deadReport = auditConfigDrivenArchitecture(
            [
                {
                    filePath: 'config/app_settings.json',
                    content: JSON.stringify({
                        active_feature: true,
                        obsolete_key_never_used: 'dead_value',
                    }),
                },
                {
                    filePath: 'src/domain/service.ts',
                    content: 'export function run(cfg: any) { return cfg.active_feature; }',
                },
            ],
            { fileCount: 2, domainCount: 1 },
        );
        expect(deadReport.issues.find((item) => item.rule === 'ARCH-CFG-002')?.message).toContain(
            'obsolete_key_never_used',
        );

        const dupReport = auditConfigDrivenArchitecture(
            [
                {
                    filePath: 'config/primary.json',
                    content: JSON.stringify({ database_url: 'postgres://localhost:5432/main' }),
                },
                {
                    filePath: 'config/secondary.json',
                    content: JSON.stringify({ database_url: 'postgres://remote:5432/backup' }),
                },
                { filePath: 'src/index.ts', content: 'console.log(database_url);' },
            ],
            { fileCount: 3, domainCount: 1 },
        );
        expect(dupReport.issues.find((item) => item.rule === 'ARCH-CFG-003')?.detail.key).toBe(
            'database_url',
        );
    });
});

describe('Config-Driven Architecture domain env, coupling, and sprawl (004..007)', () => {
    it('flags implicit process.env (004), scattered access (005), I/O (006), and sprawl (007)', () => {
        const envReport = auditConfigDrivenArchitecture(
            [
                {
                    filePath: 'src/domain/pricing.ts',
                    content:
                        'export function calculateDiscount(base: number): number {\n' +
                        '  const secretRate = process.env.DISCOUNT_RATE;\n' +
                        '  return base * Number(secretRate || 1);\n}',
                    isDomainCore: true,
                },
            ],
            { fileCount: 1, domainCount: 1 },
        );
        expect(envReport.issues.find((item) => item.rule === 'ARCH-CFG-004')?.location.file).toBe(
            'src/domain/pricing.ts',
        );

        const scattered = auditConfigDrivenArchitecture(
            ['a', 'b', 'c'].map((suffix) => ({
                filePath: `src/domain/module_${suffix}.ts`,
                content: 'const raw = readFileSync("config/app.json");',
            })),
            { fileCount: 3, domainCount: 1 },
        );
        expect(scattered.issues.some((item) => item.rule === 'ARCH-CFG-005')).toBe(true);

        const coupling = auditConfigDrivenArchitecture(
            [
                {
                    filePath: 'src/domain/combat_engine.ts',
                    content:
                        "import * as fs from 'fs';\nexport class CombatEngine {\n" +
                        '  init() { return fs.readFileSync("config/combat.json"); }\n}',
                    isDomainCore: true,
                },
            ],
            { fileCount: 1, domainCount: 1 },
        );
        expect(coupling.issues.some((item) => item.rule === 'ARCH-CFG-006')).toBe(true);

        const overAbstracted = auditConfigDrivenArchitecture(
            [
                ...['a', 'b', 'c', 'd', 'e', 'f'].map((key) => ({
                    filePath: `config/${key}.json`,
                    content: `{"${key}":1}`,
                })),
                { filePath: 'src/main.ts', content: 'console.log(a, b, c, d, e, f);' },
            ],
            { fileCount: 7, domainCount: 1 },
        );
        expect(overAbstracted.issues.some((item) => item.rule === 'ARCH-CFG-007')).toBe(true);
    });
});
