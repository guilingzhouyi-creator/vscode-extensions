/**
 * Module: Unit Test — Review Memory & Quality System Validation
 * File Path: tests/unit/praxis/validate-review-memory.test.ts
 * Architecture Role: Integration suite exercising review memory, semantic domain reuse,
 *   trajectory modeling, transparent quality scoring, and persistent cache semantics.
 * Dependencies & Triggers: Consumes vitest, built dist/api.js via createRequire, resolveConfig,
 *   rmSyncWithRetry, and validate-review-memory-fixtures; executed via `vitest run` or
 *   `test-parallel` filter `validate-review-memory`.
 * Responsibilities: Assert all 11 review memory, trajectory, scoring, constraint synthesis,
 *   and cache persistence/compaction guarantees.
 * Exit Semantics & Design Rationale: Uses isolated os.tmpdir() sandboxes cleaned up on exit.
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { rmSyncWithRetry } from '../../../scripts/lib/resilient-fs-cleanup';
import { resolveConfig } from '../../../src/core/config/config';
import type { FileRevision } from '../../../src/core/trajectory/types';
import {
    buildMinimalMemoryRecord,
    buildMockScoringIssues,
    buildOrderConstraintMemory,
    buildTrajectoryBadIssues,
    FIXED_AUDIT_TIMESTAMP_MS,
    LINE_SHIFT_CODE_V1,
    LINE_SHIFT_CODE_V2,
    SAMPLE_TAX_AND_ORDER_CODE,
    SELECTIVE_REAUDIT_CODE_V1,
    SELECTIVE_REAUDIT_CODE_V2,
} from './validate-review-memory-fixtures';

const requireFromHere = createRequire(import.meta.url);
const {
    scan,
    resolveReviewMemoryDir,
    ReviewMemoryManager,
    QualityScorer,
    ChangeTrajectoryManager,
    AgentConstraintGenerator,
    extractCodeDomains,
    computeAstDigest,
    matchDomains,
} = requireFromHere('../../../dist/api.js') as typeof import('../../../src/api');

const AUTO_REFACTOR_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');

describe('Review Memory & Quality System Suite', () => {
    it('extracts review memory records and persists compact identity after stable eviction', () => {
        const domains = extractCodeDomains(undefined, SAMPLE_TAX_AND_ORDER_CODE, []);
        expect(domains.length).toBeGreaterThanOrEqual(2);

        const taxFn = domains.find((domain) => domain.name === 'calculateTax');
        expect(taxFn).toBeDefined();
        expect(taxFn?.kind).toBe('function');
        expect(taxFn?.semanticHash.length).toBeGreaterThan(0);

        const scorer = new QualityScorer();
        const memory = new ReviewMemoryManager();
        const record = buildMinimalMemoryRecord({
            filePath: 'src/tax.ts',
            fileHash: 'dummy-hash-1',
            astDigest: computeAstDigest(undefined, SAMPLE_TAX_AND_ORDER_CODE),
            scorer,
            codeDomains: domains,
            exports: ['calculateTax', 'OrderService'],
            revisionId: 'rev-01',
            agentUid: 'agent-alpha',
            layer: 'domain',
        });

        memory.saveRecord(record);
        expect(memory.size()).toBe(1);

        const retrieved = memory.getRecord('src/tax.ts');
        expect(retrieved).toBeDefined();
        expect(retrieved?.codeDomains).toHaveLength(domains.length);

        memory.evictStable('src/tax.ts');
        const postEvict = memory.getRecord('src/tax.ts');
        expect(postEvict).toBeDefined();
        expect(postEvict?.codeDomains[0].name).toBe('calculateTax');
    });

    it('preserves semantic identity under line-shift-only blank lines and comments', () => {
        const domainsV1 = extractCodeDomains(undefined, LINE_SHIFT_CODE_V1, []);
        const domainsV2 = extractCodeDomains(undefined, LINE_SHIFT_CODE_V2, []);

        const fnV1 = domainsV1.find((domain) => domain.name === 'add');
        const fnV2 = domainsV2.find((domain) => domain.name === 'add');
        expect(fnV1).toBeDefined();
        expect(fnV2).toBeDefined();
        expect(fnV1?.semanticHash).toBe(fnV2?.semanticHash);

        const recordV1 = buildMinimalMemoryRecord({
            filePath: 'src/math.ts',
            fileHash: 'hash-v1',
            astDigest: computeAstDigest(undefined, LINE_SHIFT_CODE_V1),
            scorer: new QualityScorer(),
            codeDomains: domainsV1,
            exports: ['add'],
        });

        const match = matchDomains(recordV1, LINE_SHIFT_CODE_V2, domainsV2);
        expect(match.isByteEqual).toBe(false);
        expect(match.isLineShiftOnly).toBe(true);
        expect(match.unaffectedDomains).toHaveLength(1);
        expect(match.impactedDomains).toHaveLength(0);
    });

    it('selectively re-audits modified functions without invalidating untouched ones', () => {
        const domainsV1 = extractCodeDomains(undefined, SELECTIVE_REAUDIT_CODE_V1, []);
        const domainsV2 = extractCodeDomains(undefined, SELECTIVE_REAUDIT_CODE_V2, []);
        const recordV1 = buildMinimalMemoryRecord({
            filePath: 'src/calc.ts',
            fileHash: 'hash-calc-v1',
            astDigest: computeAstDigest(undefined, SELECTIVE_REAUDIT_CODE_V1),
            scorer: new QualityScorer(),
            codeDomains: domainsV1,
            exports: ['untouched', 'modified'],
            revisionId: 'rev-c1',
        });

        const match = matchDomains(recordV1, SELECTIVE_REAUDIT_CODE_V2, domainsV2);
        expect(match.isByteEqual).toBe(false);
        expect(match.unaffectedDomains).toHaveLength(1);
        expect(match.unaffectedDomains[0].name).toBe('untouched');
        expect(match.impactedDomains).toHaveLength(1);
        expect(match.impactedDomains[0].name).toBe('modified');
        expect(match.impactedDomains[0].reason).toBe('modified');
    });

    it('evaluates 10 transparent quality scoring indices with explicit rationales', () => {
        const scorer = new QualityScorer();
        const metrics = {
            file: 'src/domain/user.ts',
            lines: 100,
            nonBlankLines: 80,
            functions: 5,
            maxNestingDepth: 4,
            topLevelDeclarations: 3,
            exportedSymbols: 2,
        };

        const breakdown = scorer.evaluateFile(
            'src/domain/user.ts',
            buildMockScoringIssues(),
            metrics,
        );
        const cleanBreakdown = scorer.evaluateFile('src/domain/user.ts', [], metrics);

        expect(breakdown.indices.architectureConsistency).toBeLessThanOrEqual(80);
        expect(breakdown.indices.maintainability).toBeLessThanOrEqual(85);
        expect(breakdown.indices.codeSecurity).toBeLessThanOrEqual(50);
        expect(breakdown.indices.modernity).toBe(cleanBreakdown.indices.modernity);
        expect(breakdown.indices.modernity).toBeLessThan(100);
        expect(breakdown.compositeScore).toBeLessThan(90);
        expect(breakdown.rationales.length).toBeGreaterThanOrEqual(3);
        expect(
            breakdown.rationales.some(
                (rationale) => rationale.dimension === 'codeSecurity' && rationale.delta === -50,
            ),
        ).toBe(true);
        expect(breakdown.confidence).toBeGreaterThanOrEqual(0.6);
        expect(breakdown.confidence).toBeLessThanOrEqual(1.0);
    });

    it('detects quality regression, style drift, logical rollback, and issue re-introduction', () => {
        const trajManager = new ChangeTrajectoryManager();
        const scorer = new QualityScorer();
        const badIssues = buildTrajectoryBadIssues();

        const comp1 = trajManager.recordRevision('src/service.ts', {
            revisionId: 'rev-001',
            timestamp: 1000,
            agentUid: 'agent-alpha',
            fileHash: 'hash-clean',
            astDigest: 'ast-clean',
            qualityScore: scorer.evaluateFile('src/service.ts', []),
            ruleHitIds: [],
        });
        expect(comp1).toBeUndefined();

        const comp2 = trajManager.recordRevision('src/service.ts', {
            revisionId: 'rev-002',
            timestamp: 2000,
            agentUid: 'agent-beta',
            fileHash: 'hash-regressed',
            astDigest: 'ast-regressed',
            qualityScore: scorer.evaluateFile('src/service.ts', badIssues),
            ruleHitIds: [
                'secrets:secret-detected:src/service.ts:5',
                'comments:banned-jargon:src/service.ts:12',
            ],
        });
        expect(comp2).toBeDefined();
        expect(comp2?.compositeDelta).toBeLessThan(-5);
        expect(comp2?.anomalies.some((anomaly) => anomaly.kind === 'quality-regression')).toBe(
            true,
        );
        expect(comp2?.anomalies.some((anomaly) => anomaly.kind === 'style-drift')).toBe(true);

        const rev3: FileRevision = {
            revisionId: 'rev-003',
            timestamp: 3000,
            agentUid: 'agent-gamma',
            fileHash: 'hash-clean',
            astDigest: 'ast-clean',
            qualityScore: scorer.evaluateFile('src/service.ts', []),
            ruleHitIds: [],
        };
        const comp3 = trajManager.recordRevision('src/service.ts', rev3);
        expect(comp3).toBeDefined();
        expect(comp3?.isLogicalRollback).toBe(true);
        expect(comp3?.anomalies.some((anomaly) => anomaly.kind === 'logical-rollback')).toBe(true);
        expect(rev3.rolledBackToRevisionId).toBe('rev-001');

        const comp4 = trajManager.recordRevision('src/service.ts', {
            revisionId: 'rev-004',
            timestamp: 4000,
            agentUid: 'agent-delta',
            fileHash: 'hash-v4',
            astDigest: 'ast-v4',
            qualityScore: scorer.evaluateFile('src/service.ts', [badIssues[1]]),
            ruleHitIds: ['comments:banned-jargon:src/service.ts:12'],
        });
        expect(comp4).toBeDefined();
        expect(comp4?.anomalies.some((anomaly) => anomaly.kind === 're-introduced-issue')).toBe(
            true,
        );
    });

    it('synthesizes localized agent constraint prompts from review memory history', () => {
        const gen = new AgentConstraintGenerator();
        const mockMemory = buildOrderConstraintMemory(new QualityScorer());

        const prompt = gen.generateConstraints(
            {
                filePath: 'src/domain/order.ts',
                domainName: 'calculateDiscount',
                layer: 'domain',
            },
            mockMemory,
            undefined,
        );

        expect(prompt.renderedMarkdown).toContain('calculateDiscount');
        expect(prompt.hardConstraints.some((constraint) => constraint.includes('Domain'))).toBe(
            true,
        );
        expect(
            prompt.frequentViolations.some((violation) => violation.includes('allocation-in-loop')),
        ).toBe(true);
        expect(prompt.recommendedPatterns.length).toBeGreaterThan(0);
    });

    it('discovers review-memory cache directories upward to scanned root', () => {
        const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-memory-walk-'));
        try {
            fs.mkdirSync(path.join(root, '.auto-refactor-cache'), { recursive: true });
            fs.mkdirSync(path.join(root, 'app', 'deep'), { recursive: true });
            const expected = path.join(root, '.auto-refactor-cache');
            expect(resolveReviewMemoryDir(path.join(root, 'app', 'deep'))).toBe(expected);
            expect(resolveReviewMemoryDir(root)).toBe(expected);
            expect(resolveReviewMemoryDir(path.join(root, 'app'))).toBe(expected);
        } finally {
            rmSyncWithRetry(root);
        }
    });

    it('compacts JSONL memory logs within budget without losing in-memory uniqueness', () => {
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-memory-compact-'));
        const scorer = new QualityScorer();
        try {
            const manager = new ReviewMemoryManager(dir);
            for (let round = 0; round < 4; round += 1) {
                for (let file = 0; file < 200; file += 1) {
                    manager.saveRecord(
                        buildMinimalMemoryRecord({
                            filePath: `src/file_${file}.ts`,
                            fileHash: `hash-${round}`,
                            astDigest: `digest-${round}`,
                            scorer,
                        }),
                    );
                }
            }
            const lines = fs
                .readFileSync(path.join(dir, 'memory.jsonl'), 'utf8')
                .split(/\r?\n/)
                .filter((line) => line.trim().length > 0).length;
            expect(lines).toBeLessThanOrEqual(400);
            expect(manager.size()).toBe(200);
        } finally {
            rmSyncWithRetry(dir);
        }
    });

    it('keeps newest audit per file on JSONL reload and enforces maxFilesInMemory cap', () => {
        const reloadDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-memory-reload-'));
        const evictDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-memory-evict-'));
        const scorer = new QualityScorer();

        try {
            const manager = new ReviewMemoryManager(reloadDir);
            for (const hash of ['first', 'second', 'third']) {
                manager.saveRecord(
                    buildMinimalMemoryRecord({
                        filePath: 'src/repeat.ts',
                        fileHash: hash,
                        astDigest: 'digest',
                        scorer,
                    }),
                );
            }
            manager.flush();

            const reloaded = new ReviewMemoryManager(reloadDir);
            expect(reloaded.getStats().recordsCount).toBe(1);
            expect(reloaded.get('src/repeat.ts')?.fileHash).toBe('third');

            const makeLogEntry = (filePath: string, index: number): string =>
                JSON.stringify({
                    filePath,
                    fileHash: `hash-${index}`,
                    astDigest: `digest-${index}`,
                    codeDomains: [],
                    ruleHits: [],
                    lastAudited: FIXED_AUDIT_TIMESTAMP_MS + index,
                });
            const log = [
                makeLogEntry('src/a.ts', 1),
                makeLogEntry('src/a.ts', 2),
                makeLogEntry('src/a.ts', 3),
                makeLogEntry('src/b.ts', 4),
            ];
            fs.writeFileSync(path.join(evictDir, 'memory.jsonl'), `${log.join('\n')}\n`, 'utf8');

            const cappedManager = new ReviewMemoryManager(evictDir, { maxFilesInMemory: 1 });
            cappedManager.saveRecord(
                buildMinimalMemoryRecord({
                    filePath: 'src/c.ts',
                    fileHash: 'hash-5',
                    astDigest: 'digest-5',
                    scorer,
                }),
            );
            expect(cappedManager.size()).toBe(1);
            expect(cappedManager.get('src/c.ts')).toBeDefined();
        } finally {
            rmSyncWithRetry(reloadDir);
            rmSyncWithRetry(evictDir);
        }
    });

    it('creates zero disk cache on cache:false while persisting memory.jsonl on default cold scans', async () => {
        expect(resolveConfig({ cache: false }).cacheEnabled).toBe(false);
        expect(resolveConfig({}).cacheEnabled).toBe(true);

        const noCacheRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-memory-nocache-'));
        const persistRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-memory-persist-'));

        try {
            fs.writeFileSync(path.join(noCacheRoot, 'probe.ts'), 'export const value = 1;\n');
            const noCacheCfg = path.join(noCacheRoot, 'auto-refactor.config.json');
            fs.writeFileSync(noCacheCfg, JSON.stringify({ include: ['**/*.ts'] }, null, 2));

            await scan({
                root: noCacheRoot,
                configFile: noCacheCfg,
                logLevel: 'silent',
                cache: false,
                daemon: 'off',
            });
            expect(fs.existsSync(path.join(noCacheRoot, '.auto-refactor-cache'))).toBe(false);

            fs.writeFileSync(path.join(persistRoot, 'probe.ts'), 'export const value = 1;\n');
            const persistCfg = path.join(persistRoot, 'auto-refactor.config.json');
            fs.writeFileSync(persistCfg, JSON.stringify({ include: ['**/*.ts'] }, null, 2));

            const child = spawnSync(
                process.execPath,
                [
                    '-e',
                    "require('./dist/api').scan({ root: process.env.AR_ROOT, configFile: process.env.AR_CFG, logLevel: 'silent', daemon: 'off' }).then(() => process.exit(0)).catch(() => process.exit(1));",
                ],
                {
                    cwd: AUTO_REFACTOR_ROOT,
                    env: {
                        ...process.env,
                        AR_ROOT: persistRoot,
                        AR_CFG: persistCfg,
                    },
                },
            );
            expect(child.status).toBe(0);
            expect(
                fs.existsSync(path.join(persistRoot, '.auto-refactor-cache', 'memory.jsonl')),
            ).toBe(true);
        } finally {
            rmSyncWithRetry(noCacheRoot);
            rmSyncWithRetry(persistRoot);
        }
    });
});
