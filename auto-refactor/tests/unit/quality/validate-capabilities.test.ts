/**
 * Module: Unit Tests — Advanced Review System Capability Validation
 * File Path: tests/unit/quality/validate-capabilities.test.ts
 * Architecture Role: Verifies seven advanced review capabilities: semantic literal classification,
 *   secrets test-path exemption, AbortSignal cooperative cancellation, maturity tier tuning,
 *   symbol-level dependency impact analysis, pluggable reporters, and dataset purification export.
 * Dependencies & Triggers: Loads dist/api via createRequire plus ModuleDependencyGraph and
 *   SecretsAnalyzer; reads samples/ directory read-only for maturity/abort; executed under vitest.
 * Responsibilities:
 *   1. Assert literal kinds/prefixes and delimiter/zero suppression via classifyLiteral.
 *   2. Assert SecretsAnalyzer basic-mode test-path exemption vs production detection.
 *   3. Assert pre-aborted AbortSignal, maturity tuning, ModuleDependencyGraph, reporters, and exporter.
 * Exit Semantics & Design Rationale: Deterministic unit & read-only integration checks.
 */

import { createRequire } from 'node:module';
import * as path from 'path';
import { describe, expect, it } from 'vitest';
import { SecretsAnalyzer } from '../../../src/analyzers/secrets';
import { ModuleDependencyGraph } from '../../../src/core/dependency-graph';
import type { QualityScoreBreakdown } from '../../../src/core/scoring/scoringTypes';
import type { AnalyzerContext, Thresholds } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const {
    scan,
    classifyLiteral,
    registerReporter,
    getReporter,
    listReporters,
    detectMaturityTier,
    getMaturityTunedThresholds,
    getMaturityTunedAnalyzerOptions,
    TrainingDatasetExporter,
    ReviewMemoryManager,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SAMPLES_DIR = path.resolve(__dirname, '..', '..', '..', 'samples');

describe('Advanced Review System Capabilities', () => {
    it('classifies semantic literals, enforces secrets test exemptions, and honors AbortSignal', async () => {
        const urlRes = classifyLiteral('https://api.example.com/v1/users', false);
        expect(urlRes.kind).toBe('url');
        expect(urlRes.isReasonable).toBe(false);
        expect(classifyLiteral('/etc/config/app.json', false).kind).toBe('file-path');
        expect(
            classifyLiteral(
                '<svg viewBox="0 0 100 100"><circle cx="50" cy="50" r="40"/></svg>',
                false,
            ).kind,
        ).toBe('inline-svg');

        const statusRes = classifyLiteral('404', true);
        expect(statusRes.kind).toBe('http-status');
        expect(statusRes.suggestedConstPrefix).toBe('HTTP_STATUS_404');

        const portRes = classifyLiteral('8080', true);
        expect(portRes.kind).toBe('port');
        expect(portRes.suggestedConstPrefix).toBe('PORT_8080');
        expect(classifyLiteral(',', false).isReasonable).toBe(true);
        expect(classifyLiteral('0', true).isReasonable).toBe(true);

        const secretsAnalyzer = new SecretsAnalyzer();
        const secretToken = ['ghp', '123456789012345678901234567890123456'].join('_');
        const testIssues = secretsAnalyzer.analyze(undefined, {
            filePath: 'tests/unit/test_api_client.ts',
            content: `const testToken = "${secretToken}";`,
            config: { securityLevel: 'basic' },
            options: {},
        } as unknown as AnalyzerContext);
        expect(testIssues).toHaveLength(0);

        const prodIssues = secretsAnalyzer.analyze(undefined, {
            filePath: 'src/services/api_client.ts',
            content: `const prodToken = "${secretToken}";`,
            config: { securityLevel: 'basic' },
            options: {},
        } as unknown as AnalyzerContext);
        expect(prodIssues).toHaveLength(1);

        const controller = new AbortController();
        controller.abort();
        let aborted = false;
        try {
            await scan({ root: SAMPLES_DIR, signal: controller.signal, logLevel: 'silent' });
        } catch (err) {
            if (err instanceof Error && err.message.includes('aborted')) {
                aborted = true;
            }
        }
        expect(aborted).toBe(true);
    });

    it('tunes thresholds by maturity tier and traces symbol-level dependency impact', () => {
        expect(detectMaturityTier(SAMPLES_DIR)).toBe('demo');

        const baseThresholds = {
            fileLinesWarn: 400,
            fileLinesFail: 800,
            fileFunctionsWarn: 15,
            complexityWarn: 8,
            complexityFail: 12,
            magicNumberMin: 2,
            duplicateLiteralThreshold: 3,
            hardcodedStringMinLength: 3,
        } as unknown as Thresholds;

        const demoThresholds = getMaturityTunedThresholds('demo', baseThresholds);
        expect(demoThresholds.fileLinesWarn).toBe(600);
        expect(demoThresholds.complexityWarn).toBe(15);

        const industrialThresholds = getMaturityTunedThresholds('industrial', baseThresholds);
        expect(industrialThresholds.fileLinesWarn).toBe(350);
        expect(industrialThresholds.complexityWarn).toBe(8);

        const demoCommentOpts = getMaturityTunedAnalyzerOptions('demo', 'comments', {
            requireHeader: true,
        });
        expect(demoCommentOpts.requireHeader).toBe(false);
        expect(demoCommentOpts.level).toBe('basic');

        const indCommentOpts = getMaturityTunedAnalyzerOptions('industrial', 'comments', {
            requireHeader: false,
        });
        expect(indCommentOpts.requireHeader).toBe(true);
        expect(indCommentOpts.level).toBe('strict');

        const graph = new ModuleDependencyGraph();
        graph.registerFromContent(
            'src/services/paymentService.ts',
            'export class PaymentService {\n  process() { return true; }\n}\nexport function createInvoice() { return {}; }\n',
        );
        graph.registerFromContent(
            'src/controllers/paymentController.ts',
            "import { PaymentService, createInvoice as makeBill } from '../services/paymentService';\nexport class PaymentController {\n  constructor(private service: PaymentService) {}\n}\n",
        );

        const impact = graph.getSymbolImpact('src/services/paymentService.ts', ['PaymentService']);
        expect(impact.affectedFiles).toHaveLength(1);
        expect(impact.impactedImportSites).toHaveLength(1);
        expect(impact.impactedImportSites[0].importerFile).toBe(
            'src/controllers/paymentController',
        );
        expect(impact.impactedImportSites[0].importedSymbol).toBe('PaymentService');
        expect(impact.suggestedRefactorPlan).toHaveLength(3);
    });

    it('registers custom reporters and purifies empirical rules in dataset exports', () => {
        const availableReporters = listReporters();
        expect(availableReporters).toEqual(
            expect.arrayContaining(['json', 'markdown', 'sarif', 'badge']),
        );

        registerReporter({
            name: 'custom-csv',
            format(rep) {
                return `file,issues\n${rep.fileMetrics.map((m) => `${m.file},${m.lines}`).join('\n')}`;
            },
        });
        const custom = getReporter('custom-csv');
        expect(custom).toBeDefined();

        const memory = new ReviewMemoryManager();
        memory.put({
            filePath: 'src/core/auth.ts',
            fileHash: 'hash123',
            astDigest: 'ast123',
            codeDomains: [
                {
                    domainId: 'func:login',
                    kind: 'function',
                    name: 'login',
                    span: { startLine: 1, endLine: 10, startCol: 1, endCol: 1 },
                    semanticHash: 'sem123',
                    cyclomaticComplexity: 3,
                    ruleViolations: [],
                },
            ],
            ruleHits: [
                {
                    id: '1',
                    analyzer: 'security',
                    rule: 'SEC-VUL-001',
                    severity: 'error',
                    line: 5,
                    message: 'Eval injection detected',
                },
                {
                    id: '2',
                    analyzer: 'comments',
                    rule: 'CMT-DOC-001',
                    severity: 'info',
                    line: 1,
                    message: 'Missing doc',
                },
            ],
            qualityScores: {
                compositeScore: 65,
                grade: 'C',
                confidence: 0.9,
                indices: {},
                weights: {},
                rationales: [],
                evaluatedAt: Date.now(),
            } as unknown as QualityScoreBreakdown,
            lastAudited: Date.now(),
            revisionId: 'rev1',
            contextWindows: { imports: [], exports: [] },
            fixResults: [],
        });

        const exporter = new TrainingDatasetExporter(memory);
        const alpacaData = exporter.exportAlpaca({ includeEmpirical: false });
        expect(alpacaData).toHaveLength(1);
        expect(alpacaData[0].output).toContain('SEC-VUL-001');
        expect(alpacaData[0].metadata?.ruleIds).toBeDefined();
        expect(alpacaData[0].metadata?.ruleIds).not.toContain('CMT-DOC-001');

        const shareGptData = exporter.exportShareGpt();
        expect(shareGptData).toHaveLength(1);
        expect(shareGptData[0].conversations).toHaveLength(2);
    });
});
