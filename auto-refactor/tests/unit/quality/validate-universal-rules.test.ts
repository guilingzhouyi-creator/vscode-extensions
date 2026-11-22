/**
 * Verifies the three-tier rule pyramid (`classifyRuleLayer`), universal Layer 1 rules
 * (`UniversalCleanArchitectureRule`, `UniversalCycleRule`), `SemanticPraxisContextEnricher`,
 * and `defaultPraxisGovernanceService`.
 */
import { createRequire } from 'node:module';
import { describe, expect, it } from 'vitest';

const requireFromHere = createRequire(import.meta.url);
const {
    SemanticGraph,
    classifyRuleLayer,
    UniversalCycleRule,
    UniversalCleanArchitectureRule,
    SemanticPraxisContextEnricher,
    defaultPraxisGovernanceService,
} = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

describe('universal rules pyramid and Praxis diff governance integration', () => {
    it('classifies rule IDs into layer1_universal, layer2_family, and layer3_dialect', () => {
        expect(classifyRuleLayer('import-cycle')).toBe('layer1_universal');
        expect(classifyRuleLayer('clean-layer-violation')).toBe('layer1_universal');
        expect(classifyRuleLayer('ARCH-CLN-001')).toBe('layer1_universal');
        expect(classifyRuleLayer('typescript-modern')).toBe('layer2_family');
        expect(classifyRuleLayer('python-imports')).toBe('layer2_family');
        expect(classifyRuleLayer('magic-literal')).toBe('layer3_dialect');
    });

    it('enforces clean architecture dependency boundaries via UniversalCleanArchitectureRule', () => {
        const archGraph = new SemanticGraph();
        const coreNode = {
            id: 'typescript:src/core/domain/entity.ts#UserEntity',
            language: 'typescript',
            kind: 'type' as const,
            name: 'UserEntity',
            location: {
                file: 'src/core/domain/entity.ts',
                start: { line: 10, column: 1 },
                end: { line: 20, column: 1 },
            },
        };
        const uiNode = {
            id: 'typescript:src/frontend/ui/button.ts#RenderButton',
            language: 'typescript',
            kind: 'function' as const,
            name: 'RenderButton',
            location: {
                file: 'src/frontend/ui/button.ts',
                start: { line: 5, column: 1 },
                end: { line: 15, column: 1 },
            },
        };
        archGraph.addNode(coreNode).addNode(uiNode);
        archGraph.addEdge({
            id: 'edge:core-violates-ui',
            fromNodeId: coreNode.id,
            toNodeId: uiNode.id,
            kind: 'calls',
        });

        const issues = new UniversalCleanArchitectureRule().evaluate(archGraph, {});
        expect(issues).toHaveLength(1);
        expect(issues[0].rule).toBe('clean-layer-violation');
        expect(issues[0].message).toContain('boundary breach');
    });

    it('detects circular dependencies across languages via UniversalCycleRule', () => {
        const cycleGraph = new SemanticGraph();
        const modA = {
            id: 'python:services/payment.py#module',
            language: 'python',
            kind: 'module' as const,
            name: 'payment',
            location: {
                file: 'services/payment.py',
                start: { line: 1, column: 1 },
                end: { line: 50, column: 1 },
            },
        };
        const modB = {
            id: 'python:services/order.py#module',
            language: 'python',
            kind: 'module' as const,
            name: 'order',
            location: {
                file: 'services/order.py',
                start: { line: 1, column: 1 },
                end: { line: 40, column: 1 },
            },
        };
        cycleGraph.addNode(modA).addNode(modB);
        cycleGraph.addEdge({
            id: 'e:a-b',
            fromNodeId: modA.id,
            toNodeId: modB.id,
            kind: 'depends_on',
        });
        cycleGraph.addEdge({
            id: 'e:b-a',
            fromNodeId: modB.id,
            toNodeId: modA.id,
            kind: 'depends_on',
        });

        const issues = new UniversalCycleRule().evaluate(cycleGraph, {});
        expect(issues).toHaveLength(1);
        expect(issues[0].rule).toBe('import-cycle');
    });

    it('resolves enclosing symbol and upstream impactFiles via SemanticPraxisContextEnricher', () => {
        const enrichGraph = new SemanticGraph();
        const callee = {
            id: 'typescript:src/service/calculator.ts#add',
            language: 'typescript',
            kind: 'function' as const,
            name: 'add',
            location: {
                file: 'src/service/calculator.ts',
                start: { line: 10, column: 1 },
                end: { line: 20, column: 1 },
            },
        };
        const callerA = {
            id: 'typescript:src/controllers/billing.ts#calculateTotal',
            language: 'typescript',
            kind: 'function' as const,
            name: 'calculateTotal',
            location: {
                file: 'src/controllers/billing.ts',
                start: { line: 1, column: 1 },
                end: { line: 30, column: 1 },
            },
        };
        const callerB = {
            id: 'typescript:src/cli/reportCmd.ts#run',
            language: 'typescript',
            kind: 'function' as const,
            name: 'run',
            location: {
                file: 'src/cli/reportCmd.ts',
                start: { line: 1, column: 1 },
                end: { line: 25, column: 1 },
            },
        };

        enrichGraph.addNode(callee).addNode(callerA).addNode(callerB);
        enrichGraph.addEdge({
            id: 'e1',
            fromNodeId: callerA.id,
            toNodeId: callee.id,
            kind: 'calls',
        });
        enrichGraph.addEdge({
            id: 'e2',
            fromNodeId: callerB.id,
            toNodeId: callee.id,
            kind: 'calls',
        });

        const enricher = new SemanticPraxisContextEnricher(enrichGraph);
        const enrichedContext = enricher.enrichHunk('src/service/calculator.ts', {
            hunkId: 'hunk-1',
            header: '@@ -12,4 +12,6 @@ function add()',
            oldSpan: { startLine: 12, lineCount: 4 },
            newSpan: { startLine: 12, lineCount: 6 },
            lines: [
                { type: 'context', content: 'const a = 1;' },
                { type: 'insert', content: 'const b = 2;' },
            ],
        });

        expect(enrichedContext.enclosingSymbol).toBe('add');
        expect(enrichedContext.symbolKind).toBe('function');
        expect(Array.isArray(enrichedContext.impactFiles)).toBe(true);
        expect(enrichedContext.impactFiles).toHaveLength(2);
        expect(enrichedContext.impactFiles).toContain('src/controllers/billing.ts');
        expect(enrichedContext.impactFiles).toContain('src/cli/reportCmd.ts');
    });

    it('passes clean controller diffs through defaultPraxisGovernanceService', async () => {
        const result = await defaultPraxisGovernanceService.reviewDiff({
            kind: 'full',
            filePath: 'src/controllers/authController.ts',
            oldContent: '',
            newContent: [
                "import { Token } from './token';",
                'export function login(user: string): boolean {',
                '    return Token.verify(user);',
                '}',
            ].join('\n'),
        });

        expect(Array.isArray(result.hunks)).toBe(true);
        expect(Array.isArray(result.issues)).toBe(true);
        expect(result.verdict).toBeDefined();
        expect(result.impactSummary).toBeDefined();
        expect(result.verdict.status).toBe('passed');
    });
});
