/**
 * Module: Unit Tests — Project Neutrality of the Shared Engine
 * File Path: tests/unit/quality/project-neutrality.test.ts
 * Architecture Role: Repo-hygiene guard asserting the engine stays project-agnostic — rules may
 *     bind to a language and to declared options, never to a consuming project
 * Dependencies & Triggers: `npm run validate-project-neutrality` (part of `npm test`); node's
 *     assert/fs/path only
 * Responsibilities: Assert that no consumer identifier appears in src/scripts/presets/docs;
 *     assert shipped presets are language-scoped (no suppressions, include globs anchored with
 *     the double-star prefix, no file-scoped policy); assert project conventions exist as
 *     declared options rather than hardcoded engine literals
 * Exit Semantics & Design Rationale: Rejects on the first failed assertion and exits 1 so CI
 *     fails loudly. This harness names the currently known consumer identifiers on purpose — it
 *     is the single place allowed to, and it excludes itself from its own scan, the same
 *     self-reference avoidance the mojibake rule applies.
 */
import assert from 'node:assert';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { it } from 'vitest';

type PatternResolver = (dir: string, file: string) => RegExp;

const ROOT = fileURLToPath(new URL('../../../', import.meta.url));
/** Core consumer identifiers the shared engine core (src/presets/templates) must never mention. */
const CORE_CONSUMER_IDENTIFIERS = ['nomos', 'portal', 'workspace-timing', 'webgames', 'kalar'];
/** Legacy forbidden identifiers that must never appear anywhere in the repository. */
const LEGACY_FORBIDDEN_IDENTIFIERS = ['nomos', 'portal'];

const CORE_DIRS = ['src', 'presets', 'templates'];
const INTEGRATION_HARNESSES = new Set<string>();

const INTEGRATION_DOCS = new Set(['05-consumer-integration.md', 'README.md']);

/**
 * Collect every non-ignored file under a directory, excluding temporary files.
 *
 * @param dir - Absolute directory to walk.
 * @param out - Accumulator for absolute file paths.
 * @returns The accumulated file paths.
 */
function walk(dir: string, out: string[] = []): string[] {
    if (!fs.existsSync(dir)) return out;
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            if (
                entry.name === 'node_modules' ||
                entry.name === '.git' ||
                entry.name.startsWith('.')
            )
                continue;
            walk(full, out);
        } else if (!entry.name.endsWith('.tmp')) {
            out.push(full);
        }
    }
    return out;
}

/**
 * Read a file as UTF-8, treating a vanished file as absent rather than fatal.
 *
 * @param file - Absolute path to read.
 * @returns File contents, or null when the file disappeared between walk and read.
 */
function readTextOrNull(file: string): string | null {
    try {
        return fs.readFileSync(file, 'utf8');
    } catch (err) {
        if (err instanceof Error && 'code' in err && err.code === 'ENOENT') return null;
        throw err;
    }
}

/**
 * Append every line of one file that matches the resolved pattern.
 *
 * @param file - Absolute path of the file to scan.
 * @param dir - Directory name the file was discovered under.
 * @param resolvePattern - Callback returning the pattern to apply for the file.
 * @param offenders - Accumulator for `relative/path:line` locations.
 */
function collectFileOffenders(
    file: string,
    dir: string,
    resolvePattern: PatternResolver,
    offenders: string[],
): void {
    const content = readTextOrNull(file);
    if (content === null) return;

    const pattern = resolvePattern(dir, file);
    const lines = content.split('\n');
    const relative = path.relative(ROOT, file);
    for (let index = 0; index < lines.length; index++) {
        if (pattern.test(lines[index])) {
            offenders.push(`${relative}:${index + 1}`);
        }
    }
}

/**
 * Collect line-level matches of one pattern across every file in the given directories.
 *
 * Contract: files are read once and scanned line by line, so the reported locations stay
 * stable regardless of how many patterns a caller runs. A missing file is skipped silently
 * because the walk and the read are not atomic on a live working tree.
 *
 * @param dirs - Directory names relative to the engine root.
 * @param resolvePattern - Callback returning the pattern to apply for a file.
 * @returns Offending `relative/path:line` locations in walk order.
 */
function collectOffenders(dirs: readonly string[], resolvePattern: PatternResolver): string[] {
    const offenders: string[] = [];
    for (const dir of dirs) {
        for (const file of walk(path.join(ROOT, dir))) {
            collectFileOffenders(file, dir, resolvePattern, offenders);
        }
    }
    return offenders;
}

/**
 * Assert every shipped preset is language-scoped: no suppressions, no file-scoped policy, and
 * include globs anchored with the double-star prefix.
 */
function verifyPresetsLanguageScoped() {
    const presetDir = path.join(ROOT, 'presets');
    const presets = fs.readdirSync(presetDir).filter((name) => name.endsWith('.json'));
    assert.ok(presets.length > 0, 'at least one language-scoped preset must ship');
    for (const name of presets) {
        const raw = fs.readFileSync(path.join(presetDir, name), 'utf8');
        const preset = JSON.parse(raw) as { include?: unknown[] };
        assert.ok(
            !('suppressions' in preset),
            `${name}: project policy (suppressions) must not ship in a language preset`,
        );
        assert.ok(
            !raw.includes('matchFile'),
            `${name}: file-scoped policy belongs to the consumer config, not a preset`,
        );
        for (const glob of preset.include || []) {
            assert.ok(
                String(glob).startsWith('**/'),
                `${name}: include glob '${glob}' must be language-scoped (**/ prefix)`,
            );
        }
    }
}

/**
 * Assert project conventions are declared options rather than engine literals.
 */
function verifyConventionsAreOptions() {
    const commentsSrc = fs.readFileSync(path.join(ROOT, 'src/analyzers/comments.ts'), 'utf8');
    const hygieneSrc = fs.readFileSync(path.join(ROOT, 'src/analyzers/hygiene.ts'), 'utf8');
    assert.ok(
        commentsSrc.includes('directiveTokens'),
        'project directive vocabulary must be inflowed via comments.options.directiveTokens',
    );
    assert.ok(
        hygieneSrc.includes('jargonPatterns'),
        'project jargon vocabulary must be inflowed via hygiene.options.jargonPatterns',
    );
}

/**
 * Assert the engine repository carries no consumer-project coupling.
 *
 * @returns Nothing; throws on the first violation.
 */
it('preserves project neutrality across source, presets, templates, scripts and docs', () => {
    const coreRe = new RegExp(`\\b(?:${CORE_CONSUMER_IDENTIFIERS.join('|')})\\b`, 'i');
    const legacyRe = new RegExp(`\\b(?:${LEGACY_FORBIDDEN_IDENTIFIERS.join('|')})\\b`, 'i');

    // 1. Verify engine core (src, presets, templates) strictly carries ZERO consumer identifiers
    const coreOffenders = collectOffenders(CORE_DIRS, () => coreRe);
    assert.deepStrictEqual(
        coreOffenders,
        [],
        `engine core (src/presets/templates) must stay strictly project-agnostic; consumer identifier found at: ${coreOffenders.join(', ')}`,
    );

    // 2. Verify scripts and documentation: zero legacy forbidden tokens, and active consumer names
    // allowed only inside explicit integration test harnesses and consumer specs.
    const scriptAndDocOffenders = collectOffenders(['scripts', 'docs'], (dir, file) => {
        const base = path.basename(file);
        const isIntegration =
            (dir === 'scripts' && INTEGRATION_HARNESSES.has(base)) ||
            (dir === 'docs' && INTEGRATION_DOCS.has(base));
        return isIntegration ? legacyRe : coreRe;
    });
    assert.deepStrictEqual(
        scriptAndDocOffenders,
        [],
        `scripts and docs carry unauthorized consumer coupling at: ${scriptAndDocOffenders.join(', ')}`,
    );

    verifyPresetsLanguageScoped();
    verifyConventionsAreOptions();
});
