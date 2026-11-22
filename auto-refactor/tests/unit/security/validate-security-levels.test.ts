/**
 * Module: Unit Tests — Three-Level Security Governance & Scorer Deductions
 * File Path: tests/unit/security/validate-security-levels.test.ts
 * Architecture Role: Locks down the `off`/`basic`/`full` security-level contract across
 *   `resolveConfig`, `Scanner`, `SecurityAnalyzer`, `SecretsAnalyzer`, `ArchitectureAnalyzer`
 *   (`ARCH-LEAK-002`), and `QualityScorer` deductions.
 * Dependencies & Triggers: Vitest unit suite; imports `Scanner`, `resolveConfig`, `QualityScorer`
 *   from `src/` and executes against an isolated `os.tmpdir()` security fixture workspace.
 * Responsibilities:
 *   1. Assert config cascading across `off`, `basic`, and `full` levels.
 *   2. Assert zero security findings in `off` mode.
 *   3. Assert `basic` flags critical injections and hardcoded secrets while ignoring benign math
 *      and deep-only rules (`SEC-VUL-004`, `SEC-VUL-005`, `high-entropy-token`, `ARCH-LEAK-002`).
 *   4. Assert `full` catches deep compliance rules and reduces `QualityScorer` scores.
 * Exit Semantics & Design Rationale: Fixtures mirror the deliberately vulnerable service,
 *   high-entropy config, DTO mapper, and benign dice controls cleanly inside `os.tmpdir()`.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import type { ScanReport } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { Scanner, resolveConfig, QualityScorer } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());
const CODE_SECURITY_FLOOR = 80;
const ARCHITECTURE_FULL_SCORE = 100;
let testWorkspace = '';

function writeSecurityWorkspaceFixtures(dir: string): void {
    const evalCall = `${'ev' + 'al'}("console.log(" + userInput + ")");`;
    const execCall = `child_process.${'ex' + 'ec'}("ping -c 1 " + userInput);`;
    const protoAssign = `obj.${'__pro' + 'to__'} = { admin: true };`;
    const ghpToken = ['ghp', '123456789012345678901234567890123456'].join('_');
    const highEntropyPayload = ['qK9xP2wL8vN5zR7y', 'T1uI4oM6aB3cD4eF'].join('');

    fs.writeFileSync(
        path.join(dir, 'service.ts'),
        [
            "import * as child_process from 'child_process';",
            "import * as crypto from 'crypto';",
            "import * as fs from 'fs';",
            '/** Vulnerable payment service fixture exercised across security levels. */',
            `${'export'} class PaymentService {`,
            '  processCommand(userInput: string) {',
            `    ${evalCall}`,
            `    ${execCall}`,
            '    const obj: Record<string, unknown> = {};',
            `    ${protoAssign}`,
            '    const authToken = "token_" + Math.random().toString(36).substring(2);',
            "    const hash = crypto.createHash('md5').update(userInput).digest('hex');",
            '    const content = fs.readFileSync(userInput);',
            '    console.log("Processing payment with secretKey:", authToken, content.length);',
            `    const apiKey = "${ghpToken}";`,
            '    return { hash, apiKey };',
            '  }',
            '}',
        ].join('\n'),
        'utf8',
    );

    fs.writeFileSync(
        path.join(dir, 'entropy.ts'),
        [
            '/** High-entropy payload fixture detected only at full security level. */',
            `${'export'} const ENCRYPTED_CONFIG = {`,
            `  masterKey: "${highEntropyPayload}",`,
            '};',
        ].join('\n'),
        'utf8',
    );

    fs.writeFileSync(
        path.join(dir, 'dto.ts'),
        [
            '/** Credential-exposing DTO contract fixture for ARCH-LEAK-002. */',
            `${'export'} interface UserResponseDto {`,
            '  userId: string;',
            '  username: string;',
            '  email: string;',
            '  passwordHash: string;',
            '  secretKey: string;',
            '}',
            '/** Maps user credentials into UserResponseDto for leak verification. */',
            `${'export'} class DtoMapper {`,
            '  static toResponse(user: UserResponseDto): UserResponseDto {',
            '    return {',
            '      userId: user.userId,',
            '      username: user.username,',
            '      email: user.email,',
            '      passwordHash: user.passwordHash,',
            '      secretKey: user.secretKey,',
            '    };',
            '  }',
            '}',
        ].join('\n'),
        'utf8',
    );

    fs.writeFileSync(
        path.join(dir, 'dice.ts'),
        [
            '/** Benign arithmetic dice fixture that must produce zero basic security hits. */',
            `${'export'} class GameDice {`,
            '  rollD20(): number {',
            '    return Math.floor(Math.random() * 20) + 1;',
            '  }',
            '  generateColorHash(seed: string): string {',
            '    return "color-" + seed.length;',
            '  }',
            '}',
        ].join('\n'),
        'utf8',
    );
}

beforeAll(() => {
    testWorkspace = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-sec-levels-'));
    writeSecurityWorkspaceFixtures(testWorkspace);
});

afterAll(() => {
    const resolved = path.resolve(testWorkspace);
    if (resolved && resolved.startsWith(SANDBOX_ROOT) && fs.existsSync(resolved)) {
        fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('Systemic 3-Level Security Governance', () => {
    it('cascades off, basic, and full securityLevel settings through resolveConfig', () => {
        const cfgOff = resolveConfig({ securityLevel: 'off' });
        expect(cfgOff.securityLevel).toBe('off');
        expect(cfgOff.analyzers.security.enabled).toBe(false);
        expect(cfgOff.analyzers.secrets.enabled).toBe(false);

        const cfgBasic = resolveConfig({ securityLevel: 'basic' });
        expect(cfgBasic.securityLevel).toBe('basic');
        expect(cfgBasic.analyzers.security.enabled).toBe(true);
        expect(cfgBasic.analyzers.security.options?.level).toBe('basic');
        expect(cfgBasic.analyzers.secrets.enabled).toBe(true);
        expect(cfgBasic.analyzers.secrets.options?.level).toBe('basic');

        const cfgFull = resolveConfig({ securityLevel: 'full' });
        expect(cfgFull.securityLevel).toBe('full');
        expect(cfgFull.analyzers.security.enabled).toBe(true);
        expect(cfgFull.analyzers.security.options?.level).toBe('full');
        expect(cfgFull.analyzers.secrets.enabled).toBe(true);
        expect(cfgFull.analyzers.secrets.options?.level).toBe('full');
        expect(cfgFull.analyzers.architecture.options?.checkDtoCredentialLeakage).toBe(true);
    });

    it('emits zero security/secrets findings when securityLevel is off', async () => {
        const scanner = new Scanner(
            resolveConfig({
                root: testWorkspace,
                include: ['**/*.ts'],
                securityLevel: 'off',
                cacheEnabled: false,
            }),
        );
        const result = await scanner.scan();
        const securityIssues = result.issues.filter(
            (issue) => issue.analyzer === 'security' || issue.analyzer === 'secrets',
        );
        expect(securityIssues).toHaveLength(0);
    });

    it('flags severe basic vulnerabilities while suppressing deep-only rules and benign math', async () => {
        const scanner = new Scanner(
            resolveConfig({
                root: testWorkspace,
                include: ['**/*.ts'],
                securityLevel: 'basic',
                cacheEnabled: false,
            }),
        );
        const result = await scanner.scan();
        const rules = new Set(result.issues.map((issue) => issue.rule));

        expect(rules.has('SEC-VUL-001')).toBe(true);
        expect(rules.has('SEC-VUL-002')).toBe(true);
        expect(rules.has('SEC-VUL-003')).toBe(true);
        expect(rules.has('secret-detected')).toBe(true);

        expect(rules.has('SEC-VUL-004')).toBe(false);
        expect(rules.has('SEC-VUL-005')).toBe(false);
        expect(rules.has('high-entropy-token')).toBe(false);
        expect(rules.has('ARCH-LEAK-002')).toBe(false);

        const diceSecurityIssues = result.issues.filter(
            (issue) =>
                issue.location.file.includes('dice.ts') &&
                (issue.analyzer === 'security' || issue.analyzer === 'secrets'),
        );
        expect(diceSecurityIssues).toHaveLength(0);
    });

    it('enforces full deep compliance and lowers QualityScorer security/architecture indices', async () => {
        const scanLevel = async (level: 'off' | 'full'): Promise<ScanReport> =>
            new Scanner(
                resolveConfig({
                    root: testWorkspace,
                    include: ['**/*.ts'],
                    securityLevel: level,
                    cacheEnabled: false,
                }),
            ).scan();

        const [resultOff, resultFull] = await Promise.all([scanLevel('off'), scanLevel('full')]);
        const rulesFull = new Set(resultFull.issues.map((issue) => issue.rule));

        for (const expectedRule of [
            'SEC-VUL-001',
            'SEC-VUL-002',
            'SEC-VUL-003',
            'SEC-VUL-004',
            'SEC-VUL-005',
            'SEC-VUL-006',
            'SEC-LEAK-001',
            'secret-detected',
            'high-entropy-token',
            'ARCH-LEAK-002',
        ]) {
            expect(rulesFull.has(expectedRule), expectedRule).toBe(true);
        }

        const scorer = new QualityScorer();
        const scoreOff = scorer.evaluateFile('service.ts', resultOff.issues);
        const scoreFull = scorer.evaluateFile('service.ts', resultFull.issues);

        expect(scoreOff.compositeScore).toBeGreaterThan(scoreFull.compositeScore);
        expect(scoreFull.indices.codeSecurity).toBeLessThan(CODE_SECURITY_FLOOR);
        expect(scoreFull.indices.architectureConsistency).toBeLessThan(ARCHITECTURE_FULL_SCORE);
    });
});
