/**
 * Module: Unit Test — Zero Nested Constants Cleanliness Guard
 * File Path: tests/unit/governance/nested-constant-cleanliness.test.ts
 * Architecture Role: Enforces zero redundant constant aliasing in `src/`.
 * Dependencies & Triggers: Vitest + Node `fs`/`path`.
 * Responsibilities: Scan `src/` files and assert no `CONST_A = CONST_B` alias declarations.
 * Exit Semantics & Design Rationale: Fails if any nested constant alias is introduced.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const excludedDirectories = new Set(['node_modules', 'dist', '.git']);
const aliasPattern =
    /^(?:export\s+)?const\s+([A-Z][A-Z0-9_]{2,})\s*(?::\s*[^=]+)?\s*=\s*([A-Z][A-Z0-9_]{2,})\s*;?$/;

function* sourceFiles(directory: string): Generator<string> {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
        const file = join(directory, entry.name);
        if (entry.isDirectory() && !excludedDirectories.has(entry.name)) {
            yield* sourceFiles(file);
        } else if (entry.isFile() && /\.(?:ts|js)$/.test(entry.name)) {
            yield file;
        }
    }
}

it('keeps source constants free of nested aliases', () => {
    const violations: string[] = [];
    for (const file of sourceFiles(join(root, 'src'))) {
        const lines = readFileSync(file, 'utf8').split('\n');
        for (const [index, line] of lines.entries()) {
            const trimmed = line.trim();
            if (
                !trimmed ||
                trimmed.startsWith('//') ||
                trimmed.startsWith('/*') ||
                trimmed.startsWith('*')
            ) {
                continue;
            }
            const match = aliasPattern.exec(trimmed);
            if (match && match[1] !== match[2]) {
                violations.push(`${relative(root, file)}:${index + 1}: ${trimmed}`);
            }
        }
    }
    expect(violations).toEqual([]);
});
