/**
 * Verifies multi-language test modernity rules (`TST-TAU-001`, `TST-SKP-001`, `TST-ILS-001`,
 * `TST-ORC-001`, `TST-DEN-001`), semantic graph EMTD/CBCR mapping, and Praxis test diff gating.
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';

const requireFromHere = createRequire(import.meta.url);
const {
    SemanticGraph,
    auditTestSource,
    mapBusinessToTests,
    defaultTestModernityEvaluator,
    defaultPraxisGovernanceService,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

describe('test modernity auditing, mapping metrics, and Praxis gate enforcement', () => {
    it('detects tautological and empty assertions (TST-TAU-001) across TS, Python, GDScript, and Rust', () => {
        const tsTautologyCode = [
            "describe('OrderService Tests', () => {",
            '    ' + 'i' + "t('verifies order processing', () => {",
            '        ' + 'ex' + 'pect(true).toBe(true);',
            '        ' + 'ex' + 'pect(1).toBe(1);',
            '    });',
            '    ' + 'i' + "t('empty test without assertions', () => {",
            '    });',
            '});',
        ].join('\n');
        const tsTauIssues = auditTestSource('tests/orderService.test.ts', tsTautologyCode).filter(
            (issue) => issue.rule === 'TST-TAU-001',
        );
        expect(tsTauIssues.length).toBeGreaterThanOrEqual(2);

        const pyTautologyCode = [
            'import pytest',
            '',
            'def test_order_creation():',
            '    ' + 'as' + 'sert True',
            '    ' + 'as' + 'sert 1 == 1',
            '    x = 42',
            '    ' + 'as' + 'sert x == x',
        ].join('\n');
        const pyTauIssues = auditTestSource('tests/test_orders.py', pyTautologyCode).filter(
            (issue) => issue.rule === 'TST-TAU-001',
        );
        expect(pyTauIssues.length).toBeGreaterThanOrEqual(1);

        const gdTautologyCode = [
            'extends TestCase',
            '',
            'func test_character_health():',
            '    ' + 'as' + 'sert_true(true)',
            '    ' + 'as' + 'sert_eq(1, 1)',
        ].join('\n');
        const gdTauIssues = auditTestSource('tests/unit/test_player.gd', gdTautologyCode).filter(
            (issue) => issue.rule === 'TST-TAU-001',
        );
        expect(gdTauIssues.length).toBeGreaterThanOrEqual(1);

        const rustTautologyCode = [
            '#[cfg(test)]',
            'mod tests {',
            '    #[test]',
            '    fn test_compute_state() {',
            '        ' + 'as' + 'sert!(true);',
            '        ' + 'as' + 'sert_eq!(1, 1);',
            '    }',
            '}',
        ].join('\n');
        const rsTauIssues = auditTestSource('tests/integration_test.rs', rustTautologyCode).filter(
            (issue) => issue.rule === 'TST-TAU-001',
        );
        expect(rsTauIssues.length).toBeGreaterThanOrEqual(1);
    });

    it('detects orphaned skipped tests (TST-SKP-001) across TS, Python, and Rust', () => {
        const tsSkippedCode = [
            "describe('Billing Service', () => {",
            '    ' + 'it' + ".skip('flaky invoice generation test', () => {",
            '        const res = billing.generate();',
            '        ' + 'ex' + "pect(res.status).toBe('ok');",
            '    });',
            '});',
        ].join('\n');
        expect(
            auditTestSource('tests/billing.test.ts', tsSkippedCode).some(
                (issue) => issue.rule === 'TST-SKP-001',
            ),
        ).toBe(true);

        const pySkippedCode = [
            'import pytest',
            '',
            '@pytest' + '.mark.skip(reason="intermittent failure")',
            'def test_network_sync():',
            '    res = sync_remote()',
            '    ' + 'as' + 'sert res.ok is True',
        ].join('\n');
        expect(
            auditTestSource('tests/test_sync.py', pySkippedCode).some(
                (issue) => issue.rule === 'TST-SKP-001',
            ),
        ).toBe(true);

        const rsSkippedCode = [
            '#[test]',
            '#[ignore' + ']',
            'fn test_heavy_computation() {',
            '    ' + 'as' + 'sert_eq!(calculate(), 100);',
            '}',
        ].join('\n');
        expect(
            auditTestSource('tests/test_calc.rs', rsSkippedCode).some(
                (issue) => issue.rule === 'TST-SKP-001',
            ),
        ).toBe(true);
    });

    it('detects mock-only illusions and obsolete contract assertions (TST-ILS-001)', () => {
        const mockOnlyCode = [
            "describe('Payment Service', () => {",
            '    ' + 'i' + "t('executes payment mock', () => {",
            '        const mockRepo = { save: jest.fn() };',
            '        mockRepo.save.mockReturnValue(true);',
            '        ' + 'ex' + 'pect(mockRepo.save).toHaveBeenCalled();',
            '        ' + 'ex' + 'pect(mockRepo.save).toHaveBeenCalledTimes(1);',
            '    });',
            '});',
        ].join('\n');
        expect(
            auditTestSource('tests/payment.test.ts', mockOnlyCode).some(
                (issue) => issue.rule === 'TST-ILS-001',
            ),
        ).toBe(true);

        const obsoleteContractCode = [
            "describe('Customer Contract', () => {",
            '    ' + 'i' + "t('verifies customer V1 schema', () => {",
            '        const legacy = readSchema();',
            '        ' + 'ex' + "pect(legacy.deprecatedContract).toBe('ContractV1');",
            '    });',
            '});',
        ].join('\n');
        expect(
            auditTestSource('tests/customer.test.ts', obsoleteContractCode).some(
                (issue) => issue.rule === 'TST-ILS-001',
            ),
        ).toBe(true);
    });

    it('detects brittle scalar entity counts (TST-ORC-001)', () => {
        const brittleOracleCode = [
            "describe('Catalog Scanner Tests', () => {",
            '    ' + 'i' + "t('verifies catalog rules count against brittle scalar', () => {",
            '        const catalog = { totalRules: 338, filesScanned: 50 };',
            '        ' + 'ex' + 'pect(catalog.totalRules).toBe(338);',
            '        ' + 'as' + 'sert.strictEqual(catalog.filesScanned, 50);',
            '    });',
            '});',
        ].join('\n');
        const brittleOrcIssues = auditTestSource('tests/catalog.test.ts', brittleOracleCode).filter(
            (issue) => issue.rule === 'TST-ORC-001',
        );

        expect(brittleOrcIssues.length).toBeGreaterThanOrEqual(1);
    });

    it('maps business symbols to test sites and emits TST-DEN-001 below threshold', () => {
        const graph = new SemanticGraph();
        graph.addNode({
            id: 'src/services/paymentService.ts:PaymentProcessor',
            name: 'PaymentProcessor',
            kind: 'type',
            language: 'typescript',
            location: {
                file: 'src/services/paymentService.ts',
                start: { line: 1, column: 1 },
                end: { line: 10, column: 1 },
            },
        });
        graph.addNode({
            id: 'src/services/orderService.ts:OrderService',
            name: 'OrderService',
            kind: 'type',
            language: 'typescript',
            location: {
                file: 'src/services/orderService.ts',
                start: { line: 1, column: 1 },
                end: { line: 20, column: 1 },
            },
        });
        graph.addNode({
            id: 'src/utils/stringHelper.ts:formatId',
            name: 'formatId',
            kind: 'function',
            language: 'typescript',
            location: {
                file: 'src/utils/stringHelper.ts',
                start: { line: 1, column: 1 },
                end: { line: 5, column: 1 },
            },
        });

        const mappingResult = mapBusinessToTests(
            graph,
            [
                {
                    file: 'tests/orderService.test.ts',
                    line: 10,
                    testName: 'OrderService should create new order',
                    isSkipped: false,
                    isTautological: false,
                    isMockOnly: false,
                    referencesDeprecatedContract: false,
                    testedSymbol: 'OrderService',
                },
            ],
            100,
            { minEmtd: 50, minCbcr: 0.8 },
        );

        expect(mappingResult.semanticUnits).toHaveLength(3);
        expect(mappingResult.uncoveredSymbols).toContain('PaymentProcessor');
        expect(typeof mappingResult.metrics.emtd).toBe('number');
        expect(typeof mappingResult.metrics.cbcr).toBe('number');
        expect(mappingResult.issues.some((issue) => issue.rule === 'TST-DEN-001')).toBe(true);
    });

    it('blocks fake test diffs and passes genuine test diffs in Praxis diff governance', async () => {
        const fakeTestDiff = {
            kind: 'full' as const,
            filePath: 'tests/authService.test.ts',
            oldContent: '',
            newContent: [
                "describe('AuthService Security Tests', () => {",
                '    ' + 'i' + "t('authenticates admin token', () => {",
                '        ' + 'ex' + 'pect(true).toBe(true);',
                '    });',
                '});',
            ].join('\n'),
        };
        const fakeResult = await defaultPraxisGovernanceService.reviewDiff(fakeTestDiff, {
            testIntegrityFatal: true,
        });

        expect(fakeResult.issues.some((issue) => issue.rule === 'TST-TAU-001')).toBe(true);
        expect(fakeResult.verdict.status).toBe('major_rework_needed');
        expect(fakeResult.verdict.shouldEscalateToL3A).toBe(true);

        const cleanTestDiff = {
            kind: 'full' as const,
            filePath: 'tests/userProfile.test.ts',
            oldContent: '',
            newContent: [
                "describe('UserProfile Tests', () => {",
                '    ' + 'i' + "t('validates user email formatting', () => {",
                "        const profile = new UserProfile('alice', 'alice@example.com');",
                '        ' + 'ex' + 'pect(profile.isValidEmail()).toBe(true);',
                '        ' + 'ex' + "pect(profile.getUsername()).toBe('alice');",
                '    });',
                '});',
            ].join('\n'),
        };
        const cleanResult = await defaultPraxisGovernanceService.reviewDiff(cleanTestDiff);

        expect(cleanResult.issues).toHaveLength(0);
        expect(cleanResult.verdict.status).toBe('passed');
    });

    it('exposes bound audit method on defaultTestModernityEvaluator', () => {
        const evalIssues = defaultTestModernityEvaluator.audit(
            'tests/dummy.test.ts',
            'i' + 't("test", () => { ' + 'ex' + 'pect(1).toBe(1); });',
        );
        expect(evalIssues.length).toBeGreaterThanOrEqual(1);
    });
});
