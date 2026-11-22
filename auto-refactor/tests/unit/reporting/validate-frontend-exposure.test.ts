/**
 * Module: Unit Test — Frontend, Production Hygiene & Client Exposure Rules
 * File Path: tests/unit/reporting/validate-frontend-exposure.test.ts
 * Architecture Role: Unit suite for FrontendAnalyzer (UI-ENG-001..008),
 *   ProductionHygieneAnalyzer (PROD-HYG-001..003), ClientExposureAnalyzer (SEC-EXP-001..005),
 *   MoE expert manifest validation, and scoring dimension partitioning.
 * Dependencies & Triggers: Consumes vitest, frontend/production-hygiene/client-exposure analyzers,
 *   EXPERT_CATALOG, and dimension rule table; executed via `vitest run` or `test-parallel` filter
 *   `validate-frontend-exposure`.
 * Responsibilities: Assert positive/negative fixtures across frontend engineering, production
 *   artifact hygiene, client exposure, and expert/scoring integration.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ClientExposureAnalyzer } from '../../../src/analyzers/client-exposure';
import { FrontendAnalyzer } from '../../../src/analyzers/frontend';
import { ProductionHygieneAnalyzer } from '../../../src/analyzers/production-hygiene';
import { NodeKind } from '../../../src/core/ast/multilang';
import { OxcAdapter } from '../../../src/core/ast/oxc-adapter';
import { getDefaultConfig } from '../../../src/core/config/config';
import { EXPERT_CATALOG, validateExpertManifest } from '../../../src/core/experts';
import { getDimensionRulesForAnalyzer } from '../../../src/core/scoring/dimension-rule-table';
import type { AnalyzerContext } from '../../../src/core/types';

const AUTO_REFACTOR_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');

function createAnalyzerContext(filePath: string, content: string): AnalyzerContext {
    return {
        filePath,
        content,
        root: { kind: NodeKind.SourceFile, children: [] },
        adapter: new OxcAdapter(),
        config: getDefaultConfig(AUTO_REFACTOR_ROOT),
        options: {},
    };
}

describe('Frontend, Production Hygiene & Client Exposure Suite', () => {
    it('enforces UI-ENG-001..004 accessibility, CSS reflow/DOM depth, props footprint, and hook naming', () => {
        const analyzer = new FrontendAnalyzer();

        const badHtml = [
            '<div className="container">',
            '  <img src="/logo.png" />',
            '  <div onClick={handleClick}>Click me</div>',
            '</div>',
        ].join('\n');
        const badA11y = analyzer
            .analyze(undefined, createAnalyzerContext('src/components/Bad.tsx', badHtml))
            .filter((issue) => issue.rule === 'UI-ENG-001');
        expect(badA11y).toHaveLength(2);

        const goodHtml = [
            '<div className="container">',
            '  <img src="/logo.png" alt="Company Logo" />',
            '  <div role="button" tabIndex={0} onClick={handleClick}>Click me</div>',
            '</div>',
        ].join('\n');
        const goodA11y = analyzer
            .analyze(undefined, createAnalyzerContext('src/components/Good.tsx', goodHtml))
            .filter((issue) => issue.rule === 'UI-ENG-001');
        expect(goodA11y).toHaveLength(0);

        const reflowIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/styles/bad.css', '.bar { transition: height 300ms ease; }'),
        );
        expect(reflowIssues.some((issue) => issue.rule === 'UI-ENG-002')).toBe(true);

        const deepDom = `${'<div>'.repeat(15)}${'</div>'.repeat(15)}`;
        const deepIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/components/Deep.tsx', deepDom),
        );
        expect(
            deepIssues.some(
                (issue) =>
                    issue.rule === 'UI-ENG-002' && issue.message.includes('exceeds budget 12'),
            ),
        ).toBe(true);

        const bloatedProps = [
            'interface UserCardProps {',
            '  id: string;',
            '  name: string;',
            '  email: string;',
            '  phone: string;',
            '  address: string;',
            '  role: string;',
            '  avatar: string;',
            '  bio: string;',
            '  department: string;',
            '  location: string;',
            '  status: string;',
            '}',
        ].join('\n');
        const bloatIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/components/Bloat.tsx', bloatedProps),
        );
        expect(bloatIssues.some((issue) => issue.rule === 'UI-ENG-003')).toBe(true);

        const namingIssues = analyzer
            .analyze(
                undefined,
                createAnalyzerContext(
                    'src/hooks/settings.ts',
                    'function customSettingsHook() { return {}; }\nconst submitHandler = () => {};',
                ),
            )
            .filter((issue) => issue.rule === 'UI-ENG-004');
        expect(namingIssues).toHaveLength(2);
    });

    it('enforces UI-ENG-005..008 IME guards, tabular-nums, single border, container queries, and CJK layout', () => {
        const analyzer = new FrontendAnalyzer();

        const unguardedEnter = [
            'const handleKeyDown = (e: React.KeyboardEvent) => {',
            '  if (e.key === "Enter") {',
            '    sendMessage();',
            '  }',
            '};',
        ].join('\n');
        const unguardedIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('src/components/ChatInput.tsx', unguardedEnter),
        );
        expect(unguardedIssues.some((issue) => issue.rule === 'UI-ENG-005')).toBe(true);

        const guardedEnter = [
            'const handleKeyDown = (e: React.KeyboardEvent) => {',
            '  if (e.nativeEvent.isComposing || e.keyCode === 229) return;',
            '  if (e.key === "Enter") {',
            '    sendMessage();',
            '  }',
            '};',
        ].join('\n');
        const guardedIssues = analyzer
            .analyze(undefined, createAnalyzerContext('src/components/ChatInput.tsx', guardedEnter))
            .filter((issue) => issue.rule === 'UI-ENG-005');
        expect(guardedIssues).toHaveLength(0);

        const nonTabularTimer = [
            '<div className="timer-panel">',
            '  <span className="text-xl font-bold">{formatDuration(elapsedMs)}</span>',
            '</div>',
        ].join('\n');
        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext('src/components/Timer.tsx', nonTabularTimer),
                )
                .some((issue) => issue.rule === 'UI-ENG-006'),
        ).toBe(true);

        const tabularTimer = [
            '<div className="timer-panel">',
            '  <span className="text-xl font-bold tabular-nums">{formatDuration(elapsedMs)}</span>',
            '</div>',
        ].join('\n');
        expect(
            analyzer
                .analyze(undefined, createAnalyzerContext('src/components/Timer.tsx', tabularTimer))
                .filter((issue) => issue.rule === 'UI-ENG-006'),
        ).toHaveLength(0);

        const nestedBorder = [
            '<div className="border border-gray-200 rounded-lg p-4">',
            '  <p>Card Content</p>',
            '  <button className="border border-blue-500 rounded px-3 py-1">Submit</button>',
            '</div>',
        ].join('\n');
        expect(
            analyzer
                .analyze(undefined, createAnalyzerContext('src/components/Card.tsx', nestedBorder))
                .some((issue) => issue.rule === 'UI-ENG-007'),
        ).toBe(true);

        const cleanBorder = [
            '<div className="border border-gray-200 rounded-lg p-4">',
            '  <p>Card Content</p>',
            '  <button className="bg-primary hover:bg-primary-hover text-white rounded px-3 py-1">Submit</button>',
            '</div>',
        ].join('\n');
        expect(
            analyzer
                .analyze(undefined, createAnalyzerContext('src/components/Card.tsx', cleanBorder))
                .filter((issue) => issue.rule === 'UI-ENG-007'),
        ).toHaveLength(0);

        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext(
                        'src/components/Card.css',
                        '.card { @media (max-width: 600px) { padding: 8px; } }',
                    ),
                )
                .some((issue) => issue.rule === 'UI-ENG-008'),
        ).toBe(true);

        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext(
                        'src/components/Card.tsx',
                        '<div className="card">\n  <h1>标题文本</h1>\n</div>',
                    ),
                )
                .some((issue) => issue.rule === 'UI-ENG-008'),
        ).toBe(true);
    });

    it('enforces PROD-HYG-001..003 dual-state artifact hygiene vs dev source exemptions', () => {
        const analyzer = new ProductionHygieneAnalyzer();
        const todoPrefix = 'TO' + 'DO';
        const prodArtifact = [
            'function render() {',
            '  console.debug("trace-render");',
            `  // ${todoPrefix}: remove before launch`,
            `  const localPath = "${['C:', 'Users', 'developer', 'secret-repo'].join('/')}";`,
            '}',
        ].join('\n');

        const prodIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('dist/bundle.min.js', prodArtifact),
        );
        expect(
            prodIssues.some(
                (issue) =>
                    issue.rule === 'PROD-HYG-001' &&
                    issue.detail?.violation === 'debug-console-call',
            ),
        ).toBe(true);
        expect(
            prodIssues.some(
                (issue) =>
                    issue.rule === 'PROD-HYG-001' &&
                    issue.detail?.violation === 'todo-marker-in-prod',
            ),
        ).toBe(true);
        expect(
            prodIssues.some(
                (issue) =>
                    issue.rule === 'PROD-HYG-001' &&
                    issue.detail?.violation === 'absolute-path-leak',
            ),
        ).toBe(true);

        const devIssues = analyzer
            .analyze(undefined, createAnalyzerContext('src/components/MyComp.tsx', prodArtifact))
            .filter((issue) => issue.rule === 'PROD-HYG-001');
        expect(devIssues).toHaveLength(0);

        const smIssues = analyzer.analyze(
            undefined,
            createAnalyzerContext('dist/app.js', 'var x = 1;\n//# sourceMappingURL=app.js.map'),
        );
        expect(smIssues.some((issue) => issue.rule === 'PROD-HYG-002')).toBe(true);

        const clientSecretLeak = [
            'export function ClientConfig() {',
            '  const db = process.env.DATABASE_URL;',
            '  const key = process.env.AWS_SECRET_ACCESS_KEY;',
            '}',
        ].join('\n');
        const secIssues = analyzer
            .analyze(undefined, createAnalyzerContext('src/client/Config.tsx', clientSecretLeak))
            .filter((issue) => issue.rule === 'PROD-HYG-003');
        expect(secIssues).toHaveLength(2);
    });

    it('detects SEC-EXP-001..005 client exposure leaks and respects message origin/activation guards', () => {
        const analyzer = new ClientExposureAnalyzer();

        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext(
                        'src/client/api.ts',
                        'async function fetchPrivilegedData() {\n  return fetch("/api/internal/users/audit");\n}',
                    ),
                )
                .some((issue) => issue.rule === 'SEC-EXP-001'),
        ).toBe(true);

        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext(
                        'src/client/Admin.tsx',
                        'function AdminActions() {\n  return <button style="display:none" className="admin-delete">Delete Database</button>;\n}',
                    ),
                )
                .some((issue) => issue.rule === 'SEC-EXP-002'),
        ).toBe(true);

        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext(
                        'src/client/Feature.ts',
                        'function renderContent() {\n  if (!FEATURE_FLAGS.PREVIEW_MODE) {\n    doFullPrivilegedExecution();\n  }\n}',
                    ),
                )
                .some((issue) => issue.rule === 'SEC-EXP-003'),
        ).toBe(true);

        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext(
                        'src/client/routes.ts',
                        'export const routes = [\n  { path: "/home", component: Home },\n  { path: "/test-preview-page", component: TestPreview },\n];',
                    ),
                )
                .some((issue) => issue.rule === 'SEC-EXP-004'),
        ).toBe(true);

        const unguardedListener = [
            'window.addEventListener("message", (event) => {',
            '  window.open(event.data.targetUrl);',
            '});',
        ].join('\n');
        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext('src/client/MessageBridge.ts', unguardedListener),
                )
                .some((issue) => issue.rule === 'SEC-EXP-005'),
        ).toBe(true);

        const guardedListener = [
            'const handler = (event) => {',
            '  if (!event.userActivation || !event.userActivation.isActive) return;',
            '  window.open(event.data.targetUrl);',
            '};',
            'window.addEventListener("message", handler);',
            'window.removeEventListener("message", handler);',
        ].join('\n');
        expect(
            analyzer
                .analyze(
                    undefined,
                    createAnalyzerContext('src/client/MessageBridge.ts', guardedListener),
                )
                .filter((issue) => issue.rule === 'SEC-EXP-005'),
        ).toHaveLength(0);
    });

    it('validates expert catalog registrations and scoring dimension rule partitioning', () => {
        validateExpertManifest(EXPERT_CATALOG);
        const frontendExp = EXPERT_CATALOG.find((expert) => expert.id === 'frontend');
        const prodExp = EXPERT_CATALOG.find((expert) => expert.id === 'production-hygiene');
        const clientExp = EXPERT_CATALOG.find((expert) => expert.id === 'client-exposure');

        expect(frontendExp).toBeDefined();
        expect(prodExp).toBeDefined();
        expect(clientExp).toBeDefined();
        expect(clientExp?.governance.isSecurityFamily).toBe(true);
        expect(clientExp?.serving.fallback).toBe('block');

        expect(getDimensionRulesForAnalyzer('frontend').length).toBeGreaterThanOrEqual(8);
        expect(getDimensionRulesForAnalyzer('production-hygiene').length).toBeGreaterThanOrEqual(3);
        expect(getDimensionRulesForAnalyzer('client-exposure').length).toBeGreaterThanOrEqual(5);
    });
});
