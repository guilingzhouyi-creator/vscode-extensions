/**
 * Unit Tests: Preflight Gate False-Negative Parity Guarantees
 * Verifies exact scan() differential parity (`bypassPreflight: false` vs `true`) across:
 *   1. Resolved secrets configurations (securityLevel: 'full', entropy.enabled, patterns, extraPatterns)
 *   2. Native fused LUT complexity triggers (Rust match, Python try/except/elif)
 *   3. Native case-insensitive frontend triggers (ENTER, @MEDIA)
 *   4. Native concurrency triggers (uppercase LOCK/Acquire and tab-separated await)
 */
import * as fs from 'fs';
import { createRequire } from 'module';
import * as os from 'os';
import * as path from 'path';
import { afterEach, describe, expect, it } from 'vitest';
import type { ScanConfig } from '../../../src/core/types';
import {
    evaluateFilePreflightMask,
    isFileAnalyzerActive,
} from '../../../src/core/scanner/file-preflight-gate';

const requireFromHere = createRequire(import.meta.url);
const { resolveConfig, Scanner } = requireFromHere(
    '../../../dist/api',
) as typeof import('../../../src/api');

const tempDirs: string[] = [];

function createTempScanFixture(relPath: string, content: string): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-preflight-parity-'));
    tempDirs.push(dir);
    const fullPath = path.join(dir, relPath);
    fs.mkdirSync(path.dirname(fullPath), { recursive: true });
    fs.writeFileSync(fullPath, content, 'utf8');
    return dir;
}

async function runDifferentialScan(
    relPath: string,
    content: string,
    analyzers: string[],
    mutateConfig?: (cfg: ScanConfig) => void,
    overrides?: { securityLevel?: 'off' | 'basic' | 'full' },
): Promise<{ defaultRules: string[]; bypassRules: string[] }> {
    const root = createTempScanFixture(relPath, content);
    const makeCfg = (bypassPreflight: boolean): ScanConfig => {
        const cfg = resolveConfig({
            root,
            include: ['**/*'],
            exclude: [],
            analyzers,
            workers: 1,
            logLevel: 'silent',
            ...overrides,
        });
        cfg.bypassPreflight = bypassPreflight;
        mutateConfig?.(cfg);
        return cfg;
    };

    const [defaultReport, bypassReport] = await Promise.all([
        new Scanner(makeCfg(false)).scan(),
        new Scanner(makeCfg(true)).scan(),
    ]);

    return {
        defaultRules: defaultReport.issues.map((i) => `${i.rule}@${i.line ?? 0}`).sort(),
        bypassRules: bypassReport.issues.map((i) => `${i.rule}@${i.line ?? 0}`).sort(),
    };
}

describe('file-preflight-gate narrow parity', () => {
    afterEach(() => {
        while (tempDirs.length > 0) {
            const dir = tempDirs.pop();
            if (dir) {
                fs.rmSync(dir, { recursive: true, force: true });
            }
        }
    });

    it('matches bypassPreflight for secrets entropy and custom pattern configurations', async () => {
        const highEntropyTs = 'export const a = "x9Qm7Kp2Lz8Vw4Nb6Yc3Tf5Rj1Hd0Gs8Eu9Qa2Zk4Wm7";\n';
        const fullLevel = await runDifferentialScan(
            'cfg.ts',
            highEntropyTs,
            ['secrets'],
            undefined,
            {
                securityLevel: 'full',
            },
        );
        expect(fullLevel.defaultRules).toEqual(fullLevel.bypassRules);
        expect(fullLevel.bypassRules.length).toBeGreaterThan(0);

        const entropyAtBasic = await runDifferentialScan(
            'cfg-opt.ts',
            highEntropyTs,
            ['secrets'],
            (cfg) => {
                cfg.analyzers.secrets.options = {
                    ...(cfg.analyzers.secrets.options ?? {}),
                    entropy: { enabled: true, minLength: 20, threshold: 3.5 },
                };
            },
        );
        expect(entropyAtBasic.defaultRules).toEqual(entropyAtBasic.bypassRules);
        expect(entropyAtBasic.bypassRules.length).toBeGreaterThan(0);

        const customPattern = await runDifferentialScan(
            'custom.ts',
            'export const a = "MYAPP_LIVE_9988776655";\n',
            ['secrets'],
            (cfg) => {
                cfg.analyzers.secrets.options = {
                    ...(cfg.analyzers.secrets.options ?? {}),
                    patterns: ['MYAPP_LIVE_\\d+'],
                };
            },
        );
        expect(customPattern.defaultRules).toEqual(customPattern.bypassRules);
        expect(customPattern.bypassRules.length).toBeGreaterThan(0);

        const customExtra = await runDifferentialScan(
            'custom-extra.ts',
            'export const a = "EXTRA_CRED_123456";\n',
            ['secrets'],
            (cfg) => {
                cfg.analyzers.secrets.options = {
                    ...(cfg.analyzers.secrets.options ?? {}),
                    extraPatterns: ['EXTRA_CRED_\\d+'],
                };
            },
        );
        expect(customExtra.defaultRules).toEqual(customExtra.bypassRules);
        expect(customExtra.bypassRules.length).toBeGreaterThan(0);
    });

    it('matches bypassPreflight for Rust match and Python try/except/elif complexity', async () => {
        const arms = Array.from({ length: 14 }, (_, i) => `        ${i} => ${i},`).join('\n');
        const rustMatch = `fn dispatch(x: i32) -> i32 {\n    match x {\n${arms}\n        _ => 0,\n    }\n}\n`;
        const rustParity = await runDifferentialScan('m.rs', rustMatch, ['complexity']);
        expect(rustParity.defaultRules).toEqual(rustParity.bypassRules);
        expect(rustParity.bypassRules.length).toBeGreaterThan(0);

        const pyBlocks = Array.from(
            { length: 14 },
            (_, i) => `    try:\n        y += ${i}\n    except Exception:\n        y -= 1\n`,
        ).join('');
        const pyTry = `def dispatch(x):\n    y = x\n${pyBlocks}    return y\n`;
        const pyParity = await runDifferentialScan('m.py', pyTry, ['complexity']);
        expect(pyParity.defaultRules).toEqual(pyParity.bypassRules);
        expect(pyParity.bypassRules.length).toBeGreaterThan(0);
    });

    it('matches bypassPreflight for case-insensitive frontend rules in TS/JS', async () => {
        const enterUpper =
            'export function onInput(e: KeyboardEvent): boolean {\n    return e.key === "ENTER";\n}\n';
        const enterParity = await runDifferentialScan('kbd.ts', enterUpper, ['frontend']);
        expect(enterParity.defaultRules).toEqual(enterParity.bypassRules);
        expect(enterParity.bypassRules.some((r) => r.startsWith('UI-ENG-005@'))).toBe(true);

        // FrontendAnalyzer.analyze only invokes auditMediaQueryDiscipline (UI-ENG-008) when `<` or a
        // style/markup extension is present; assert native @MEDIA CI bitmask parity directly too.
        const mediaUpper = '@MEDIA (max-width: 600px) {\n    .card { width: 100%; }\n}\n';
        expect(
            isFileAnalyzerActive(
                evaluateFilePreflightMask(mediaUpper, 'src/styles.ts'),
                'frontend',
            ),
        ).toBe(true);

        const mediaHtmlLike =
            '<style>\n@MEDIA (max-width: 600px) {\n    .card { width: 100%; }\n}\n</style>\n';
        const mediaParity = await runDifferentialScan('styles.ts', mediaHtmlLike, ['frontend']);
        expect(mediaParity.defaultRules).toEqual(mediaParity.bypassRules);
        expect(mediaParity.bypassRules.some((r) => r.startsWith('UI-ENG-008@'))).toBe(true);
    });

    it('matches bypassPreflight for uppercase lock acquire and tab or NBSP await', async () => {
        const lockTabAwait = 'const mu = { LOCK: () => {} };\nmu.LOCK();\nawait\tp();\n';
        const ccyTabParity = await runDifferentialScan('ccy.ts', lockTabAwait, ['concurrency']);
        expect(ccyTabParity.defaultRules).toEqual(ccyTabParity.bypassRules);
        expect(ccyTabParity.bypassRules.some((r) => r.startsWith('RSM-LOCK-001@'))).toBe(true);

        const lockNbspAwait = 'const mu = { LOCK: () => {} };\nmu.LOCK();\nawait\u00A0p();\n';
        const ccyNbspParity = await runDifferentialScan('ccy-nbsp.ts', lockNbspAwait, [
            'concurrency',
        ]);
        expect(ccyNbspParity.defaultRules).toEqual(ccyNbspParity.bypassRules);
        expect(ccyNbspParity.bypassRules.some((r) => r.startsWith('RSM-LOCK-001@'))).toBe(true);
    });
});
