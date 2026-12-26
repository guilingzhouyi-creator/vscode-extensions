import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { expect, it } from 'vitest';

const loadCompiled = createRequire(import.meta.url);
const sourceDir = new URL('../../../src/core/constants/', import.meta.url);

it('keeps every required constants module in the source barrel directory', () => {
    const modules = ['ast-tokens', 'diagnostic-tokens', 'system-tokens', 'rule-codes', 'index'];
    for (const name of modules) {
        expect(existsSync(new URL(`${name}.ts`, sourceDir)), name).toBe(true);
    }
});

it('exports canonical tokens and standardized rule codes from the compiled barrel', () => {
    const constants: Record<string, unknown> = loadCompiled('../../../dist/core/constants');
    const requiredKeys = [
        'AST_FUNCTION_DECLARATION',
        'PRIMITIVE_STRING',
        'LANG_TYPESCRIPT',
        'SEVERITY_WARNING',
        'ANALYZER_CONSTANTS',
        'RULE_MAGIC_NUMBER',
        'CODE_CONST_HARDCODED_STRING',
    ];
    for (const key of requiredKeys) {
        expect(typeof constants[key], key).toBe('string');
    }

    const entries = Object.entries(constants);
    const codes = entries.filter(([key]) => key.startsWith('CODE_'));
    expect(codes.length).toBeGreaterThanOrEqual(8);
    for (const [key, value] of codes) {
        expect(value, key).toMatch(/^AR:[A-Z]+:\d{3}$/);
    }

    expect(entries.length).toBeGreaterThanOrEqual(50);
    for (const [key, value] of entries) {
        expect(value, key).toBeDefined();
    }
});
