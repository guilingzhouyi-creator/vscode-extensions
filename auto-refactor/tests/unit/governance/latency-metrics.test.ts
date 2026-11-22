import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it } from 'vitest';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const legacyReferenceLimit = 7;

function collectLegacyReferences(directory: string, occurrences: string[]): void {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
        const filePath = join(directory, entry.name);
        if (entry.isDirectory()) {
            collectLegacyReferences(filePath, occurrences);
        } else if (entry.name.endsWith('.ts')) {
            const lines = readFileSync(filePath, 'utf8').split('\n');
            for (const [index, line] of lines.entries()) {
                if (/\blatencyMs\b/.test(line)) {
                    occurrences.push(`${relative(root, filePath)}:${index + 1}: ${line.trim()}`);
                }
            }
        }
    }
}

it('provides a monotonic high-resolution timer', () => {
    expect(typeof process.hrtime.bigint).toBe('function');
    const before = process.hrtime.bigint();
    expect(process.hrtime.bigint()).toBeGreaterThanOrEqual(before);
});

it('keeps legacy millisecond references within the frozen budget', () => {
    const occurrences: string[] = [];
    collectLegacyReferences(join(root, 'src'), occurrences);
    expect(occurrences.length, occurrences.join('\n')).toBeLessThanOrEqual(legacyReferenceLimit);
});
