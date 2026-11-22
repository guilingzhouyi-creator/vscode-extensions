/**
 * Module: Sample Analyzer — Console Calls
 * File Path: samples/analyzers/no-console.ts
 * Architecture Role: Demonstrates the external analyzer contract.
 * Dependencies & Triggers: TypeScript AST and custom analyzer registration.
 * Responsibilities: Report console method calls unless the configuration allows them.
 * Exit Semantics & Design Rationale: Return findings through the analyzer contract.
 */
import ts from 'typescript';
import type { Analyzer, AnalyzerContext, Issue } from '../../dist/core/types.js';

class NoConsoleAnalyzer implements Analyzer {
    readonly name = 'no-console';

    analyze(sourceFile: ts.SourceFile | undefined, context: AnalyzerContext): Issue[] {
        if (!sourceFile) return [];
        const issues: Issue[] = [];
        const allowed = new Set<string>(context.options.allowed || []);
        const severity: Issue['severity'] = context.options.severity || 'warning';

        const visit = (node: ts.Node): void => {
            if (
                ts.isCallExpression(node) &&
                ts.isPropertyAccessExpression(node.expression) &&
                ts.isIdentifier(node.expression.expression) &&
                node.expression.expression.text === 'console'
            ) {
                const method = node.expression.name.text;
                if (!allowed.has(method)) {
                    const start = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile));
                    const end = sourceFile.getLineAndCharacterOfPosition(node.getEnd());
                    issues.push({
                        id: `no-console:no-console-call:${context.filePath}:${start.line + 1}`,
                        analyzer: 'no-console',
                        rule: 'no-console-call',
                        severity,
                        message: `Avoid console.${method}() in committed code.`,
                        location: {
                            file: context.filePath,
                            start: { line: start.line + 1, column: start.character + 1 },
                            end: { line: end.line + 1, column: end.character + 1 },
                        },
                        detail: { method },
                        suggestion: `Remove console.${method}() or route through a structured logger.`,
                    });
                }
            }
            ts.forEachChild(node, visit);
        };
        ts.forEachChild(sourceFile, visit);
        return issues;
    }
}

export = NoConsoleAnalyzer;
