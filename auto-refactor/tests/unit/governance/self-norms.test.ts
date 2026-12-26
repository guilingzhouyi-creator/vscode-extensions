/**
 * Module: Unit Tests — Engine Self-Governance & Source Purity Norms
 * File Path: tests/unit/governance/self-norms.test.ts
 * Architecture Role: Enforces self-governance invariants across auto-refactor/src:
 *     ASCII-only unmasked TypeScript positions, named threshold constants, zero unbudgeted
 *     hardcoded path literals, English core message strings, and clean analyzer messages.
 * Dependencies & Triggers: Consumes vitest, node fs/path/url, and policy/source-mask;
 *     executed under Vitest unit test runs.
 * Responsibilities: Scan src TypeScript files to reject CJK/non-ASCII tokens in executable code,
 *     multi-digit inline comparison literals, untracked path rules, and Chinese UI text.
 * Exit Semantics & Design Rationale: Read-only static audit over live src/; zero disk writes
 *     or network calls; Chinese allowlist literals use Unicode escapes to stay ASCII-pure.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { maskSourceText, SOURCE_MASK_PRESETS } from '../../../src/core/policy/source-mask';

const PROJECT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../');
const SRC_ROOT = path.join(PROJECT_ROOT, 'src');

const HARDCODED_PATH_DEBT = new Set(['debug-logging.ts', 'exception-safety.ts', 'sanitization.ts']);

const ALLOWED_ZH_LITERALS_IN_MESSAGES = new Set([
    '\u6a21\u5757\u5f52\u5c5e',
    '\u6587\u4ef6\u8def\u5f84',
    '\u67b6\u6784\u5b9a\u4f4d',
    '\u4f9d\u8d56\u4e0e\u89e6\u53d1',
    '\u804c\u8d23\u8bf4\u660e',
    '\u9000\u51fa\u8bed\u4e49\u4e0e\u8bbe\u8ba1\u4f9d\u636e',
]);

const THRESHOLD_RE = /[<>]=?\s*\d{2,}|\d{2,}\s*[<>]=?/;
const HARDCODED_PATH_RE =
    /(['"`])(?:[a-zA-Z0-9_-]+\.(?:ts|tsx|js|jsx|py|rs|go|gd|sh|ps1|md)|(?:\/|\\)(?:src|scripts|tests|test|dist|build|testdata|fixtures?)\b[^'"`]*)\1/;
const DIAGNOSTIC_ZH_RE = /(?:message|suggestion)\s*:\s*['"`][^'"`\n]*[\u4e00-\u9fa5]/;
const ZH_CHAR_RE = /[\u4e00-\u9fa5]/;
const STRING_LITERAL_RE = /(['"`])((?:\\.|(?!\1).)*)\1/g;

function walkTsFiles(dirPath: string): string[] {
    if (!fs.existsSync(dirPath)) return [];
    const collected: string[] = [];
    for (const entry of fs.readdirSync(dirPath, { withFileTypes: true })) {
        const fullPath = path.join(dirPath, entry.name);
        if (entry.isDirectory()) {
            collected.push(...walkTsFiles(fullPath));
        } else if (entry.name.endsWith('.ts') && !entry.name.endsWith('.d.ts')) {
            collected.push(fullPath);
        }
    }
    return collected.sort();
}

function scanNonAsciiLines(filePath: string): string[] {
    const content = fs.readFileSync(filePath, 'utf8');
    const maskedLines = maskSourceText(content, SOURCE_MASK_PRESETS.typescript).masked;
    const hits: string[] = [];
    for (let lineIdx = 0; lineIdx < maskedLines.length; lineIdx++) {
        if (/[^\x00-\x7f]/.test(maskedLines[lineIdx])) {
            hits.push(`${path.relative(PROJECT_ROOT, filePath)}:${lineIdx + 1}`);
        }
    }
    return hits;
}

function findRuleLines(filePath: string, predicate: (trimmed: string) => boolean): string[] {
    const rawLines = fs.readFileSync(filePath, 'utf8').split(/\r?\n/);
    const hits: string[] = [];
    for (let lineIdx = 0; lineIdx < rawLines.length; lineIdx++) {
        const trimmed = rawLines[lineIdx].trim();
        if (!trimmed || trimmed.startsWith('//') || trimmed.startsWith('*')) continue;
        if (/^const\s+[A-Z0-9_]+\s*[:=]/.test(trimmed)) continue;
        if (predicate(trimmed)) {
            hits.push(`${path.relative(PROJECT_ROOT, filePath)}:${lineIdx + 1}`);
        }
    }
    return hits;
}

function scanNonEnglishLiterals(filePath: string): string[] {
    const isCommentMessages = filePath.endsWith(path.join('core', 'messages', 'comments.ts'));
    const content = fs.readFileSync(filePath, 'utf8');
    const hits: string[] = [];
    for (const match of content.matchAll(STRING_LITERAL_RE)) {
        const literalBody = match[2];
        if (!ZH_CHAR_RE.test(literalBody)) continue;
        if (isCommentMessages && ALLOWED_ZH_LITERALS_IN_MESSAGES.has(literalBody)) continue;
        hits.push(`${path.relative(PROJECT_ROOT, filePath)}:${literalBody}`);
    }
    return hits;
}

describe('Engine Self-Norms — ASCII Code & Rule Threshold Governance', () => {
    it('contains zero non-ASCII code points at unmasked TypeScript positions in src/', () => {
        const offending = walkTsFiles(SRC_ROOT).flatMap(scanNonAsciiLines);
        expect(offending).toEqual([]);
    });

    it('forbids inline multi-digit numeric thresholds in core governance rules', () => {
        const rulesDir = path.join(SRC_ROOT, 'core/governance/rules');
        const offending = walkTsFiles(rulesDir).flatMap((filePath) =>
            findRuleLines(filePath, (trimmed) => THRESHOLD_RE.test(trimmed)),
        );
        expect(offending).toEqual([]);
    });

    it('contains no untracked hardcoded path fragments in core governance rules', () => {
        const rulesDir = path.join(SRC_ROOT, 'core/governance/rules');
        const offending = walkTsFiles(rulesDir)
            .filter((filePath) => !HARDCODED_PATH_DEBT.has(path.basename(filePath)))
            .flatMap((filePath) =>
                findRuleLines(
                    filePath,
                    (trimmed) =>
                        !trimmed.startsWith('import ') &&
                        !trimmed.includes('rule-catalog') &&
                        HARDCODED_PATH_RE.test(trimmed),
                ),
            );
        expect(offending).toEqual([]);
    });
});

describe('Engine Self-Norms — Core English & Analyzer Diagnostic Purity', () => {
    it('enforces English-only string literals across core/messages and core/guidance', () => {
        const targets = [
            ...walkTsFiles(path.join(SRC_ROOT, 'core/messages')),
            ...walkTsFiles(path.join(SRC_ROOT, 'core/guidance')),
        ];
        const offending = targets.flatMap(scanNonEnglishLiterals);
        expect(offending).toEqual([]);
    });

    it('keeps analyzer message and suggestion payloads free of Chinese text', () => {
        const analyzersDir = path.join(SRC_ROOT, 'analyzers');
        const offending: string[] = [];
        for (const filePath of walkTsFiles(analyzersDir)) {
            const rawLines = fs.readFileSync(filePath, 'utf8').split(/\r?\n/);
            for (let lineIdx = 0; lineIdx < rawLines.length; lineIdx++) {
                if (DIAGNOSTIC_ZH_RE.test(rawLines[lineIdx])) {
                    offending.push(`${path.relative(PROJECT_ROOT, filePath)}:${lineIdx + 1}`);
                }
            }
        }
        expect(offending).toEqual([]);
    });
});
