#!/usr/bin/env node
/**
 * Module: Verification Harness — Stale Build Artifact Guard
 * File Path: scripts/validate-stale-dist.ts
 * Architecture Role: Guards incremental `tsc` outputs across both published `src/ -> dist/`
 *   and script tooling `scripts/ -> scripts/dist/`, verifying exact `.ts`/`.mts`/`.cts` parity.
 * Dependencies & Triggers: Executed via `npm run validate-stale-dist` and `test-parallel`;
 *   uses Node built-ins (`assert`, `fs`, `path`) compatible with Node >= 20.
 * Responsibilities:
 *   1. Map every emitted `.js`/`.cjs`/`.mjs` under `dist/` and `scripts/dist/` to its source
 *      extension (`.ts`/`.tsx`/`.js` -> `.js`, `.mts` -> `.mjs`, `.cts` -> `.cjs`).
 *   2. Reject unexpected non-source subtrees leaked into published `dist/`
 *      (for example `scripts/` or `tests/`).
 *   3. Report exact stale artifact paths so incremental builds never mask renames or deletions.
 *   4. Verify `crates/auto-refactor-core/index.node` exists and is no older than Rust sources.
 * Exit Semantics & Design Rationale: Exits 0 when every build output root is absent or a faithful
 *   projection of its owning source root; exits 1 when any stale artifact or published leak exists.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import * as path from 'node:path';

interface BuildProjectionPair {
    readonly label: string;
    readonly sourceRel: string;
    readonly outRel: string;
    readonly sourcePattern: RegExp;
    readonly allowedSubdirs?: ReadonlySet<string>;
    readonly forbiddenOutTopDirs?: ReadonlySet<string>;
}

const DERIVED_SUFFIXES = [
    '.d.ts',
    '.d.cts',
    '.d.mts',
    '.js.map',
    '.cjs.map',
    '.mjs.map',
    '.d.ts.map',
    '.d.cts.map',
    '.d.mts.map',
] as const;
const COMPILED_EXT_RE = /\.(js|cjs|mjs)$/;
const IGNORED_SOURCE_DIRS = new Set(['dist', 'node_modules']);
const FORBIDDEN_PUBLISHED_TOP_DIRS = new Set(['scripts', 'tests', 'samples']);
const MAX_ORPHAN_PREVIEW = 20;
const MAX_ROOT_ASCENT_STEPS = 5;
const PACKAGE_JSON_NAME = 'package.json';
const NATIVE_ADDON_REL = 'crates/auto-refactor-core/index.node';
const CRATES_DIR_REL = 'crates';
const NATIVE_SKIP_DIRS = new Set(['target', '.git', 'node_modules']);

const BUILD_PROJECTIONS: readonly BuildProjectionPair[] = [
    {
        label: 'dist',
        sourceRel: 'src',
        outRel: 'dist',
        sourcePattern: /\.(ts|tsx|js|mts|cts)$/,
        forbiddenOutTopDirs: FORBIDDEN_PUBLISHED_TOP_DIRS,
    },
    {
        label: 'scripts/dist',
        sourceRel: 'scripts',
        outRel: 'scripts/dist',
        sourcePattern: /\.(ts|mts|cts)$/,
        allowedSubdirs: new Set(['common', 'lib']),
    },
];

function resolvePackageRoot(startDir: string): string {
    let cursor = path.resolve(startDir);
    for (let step = 0; step < MAX_ROOT_ASCENT_STEPS; step += 1) {
        if (fs.existsSync(path.join(cursor, PACKAGE_JSON_NAME))) {
            return cursor;
        }
        const parent = path.dirname(cursor);
        if (parent === cursor) {
            break;
        }
        cursor = parent;
    }
    throw new Error(`Unable to locate ${PACKAGE_JSON_NAME} above ${startDir}`);
}

function isCompiledModule(fileName: string): boolean {
    if (!COMPILED_EXT_RE.test(fileName)) {
        return false;
    }
    return !DERIVED_SUFFIXES.some((suffix) => fileName.endsWith(suffix));
}

function mapSourceToExpectedOutput(relativeSource: string): string {
    if (relativeSource.endsWith('.mts')) {
        return `${relativeSource.slice(0, -'.mts'.length)}.mjs`;
    }
    if (relativeSource.endsWith('.cts')) {
        return `${relativeSource.slice(0, -'.cts'.length)}.cjs`;
    }
    return relativeSource.replace(/\.(tsx?|js)$/, '.js');
}

function listFiles(dir: string, skipDotAndBuildDirs: boolean): string[] {
    const found: string[] = [];
    const walk = (current: string): void => {
        for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
            if (
                skipDotAndBuildDirs &&
                entry.isDirectory() &&
                (entry.name.startsWith('.') || IGNORED_SOURCE_DIRS.has(entry.name))
            ) {
                continue;
            }
            const full = path.join(current, entry.name);
            if (entry.isDirectory()) {
                walk(full);
                continue;
            }
            found.push(path.relative(dir, full).replace(/\\/g, '/'));
        }
    };
    walk(dir);
    return found;
}

function collectEmittedModules(outDir: string): string[] {
    return listFiles(outDir, false).filter((relative) => isCompiledModule(path.basename(relative)));
}

function collectExpectedOutputs(sourceDir: string, pair: BuildProjectionPair): Set<string> {
    const expected = new Set<string>();
    for (const relative of listFiles(sourceDir, true)) {
        if (!pair.sourcePattern.test(relative) || /\.d\.(ts|mts|cts)$/.test(relative)) {
            continue;
        }
        if (pair.allowedSubdirs && relative.includes('/')) {
            const topSegment = relative.split('/')[0];
            if (!pair.allowedSubdirs.has(topSegment)) {
                continue;
            }
        }
        expected.add(mapSourceToExpectedOutput(relative));
    }
    return expected;
}

function findOrphanArtifacts(
    emitted: readonly string[],
    expectedOutputs: ReadonlySet<string>,
    pair: BuildProjectionPair,
): string[] {
    const orphans: string[] = [];
    for (const relative of emitted) {
        if (pair.forbiddenOutTopDirs) {
            const topDir = relative.split('/')[0];
            if (pair.forbiddenOutTopDirs.has(topDir)) {
                orphans.push(relative);
                continue;
            }
        }
        if (!expectedOutputs.has(relative)) {
            orphans.push(relative);
        }
    }
    return orphans.sort();
}

function auditBuildProjection(rootDir: string, pair: BuildProjectionPair): string[] {
    const outDir = path.join(rootDir, pair.outRel);
    const sourceDir = path.join(rootDir, pair.sourceRel);
    if (!fs.existsSync(outDir)) {
        console.log(`\n  ✔ no ${pair.outRel}/ present; nothing can be stale.`);
        return [];
    }
    assert.ok(fs.existsSync(sourceDir), `${pair.sourceRel}/ must exist when ${pair.outRel}/ does`);

    const emitted = collectEmittedModules(outDir);
    const expectedOutputs = collectExpectedOutputs(sourceDir, pair);
    const orphans = findOrphanArtifacts(emitted, expectedOutputs, pair);

    console.log(
        `\n  [${pair.label}] scanned ${emitted.length} emitted module(s) against ` +
            `${expectedOutputs.size} expected source output(s).`,
    );
    if (orphans.length === 0) {
        console.log(`  ✔ every module in ${pair.outRel}/ maps back to ${pair.sourceRel}/.`);
    }
    return orphans.map((rel) => `${pair.outRel}/${rel}`);
}

function findNewestRustSource(cratesDir: string): { relativePath: string; mtimeMs: number } | null {
    let newest: { relativePath: string; mtimeMs: number } | null = null;
    const walk = (current: string): void => {
        for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
            if (entry.isDirectory()) {
                if (!NATIVE_SKIP_DIRS.has(entry.name)) {
                    walk(path.join(current, entry.name));
                }
                continue;
            }
            if (entry.name !== 'Cargo.toml' && !entry.name.endsWith('.rs')) {
                continue;
            }
            const full = path.join(current, entry.name);
            const mtimeMs = fs.statSync(full).mtimeMs;
            if (!newest || mtimeMs > newest.mtimeMs) {
                newest = {
                    relativePath: path.relative(cratesDir, full).replace(/\\/g, '/'),
                    mtimeMs,
                };
            }
        }
    };
    walk(cratesDir);
    return newest;
}

function auditNativeAddonFreshness(rootDir: string): string | null {
    const addonPath = path.join(rootDir, NATIVE_ADDON_REL);
    if (!fs.existsSync(addonPath)) {
        return `Missing compiled native addon (${NATIVE_ADDON_REL}). Run 'npm run build:native'.`;
    }
    const addonMtimeMs = fs.statSync(addonPath).mtimeMs;
    const cratesDir = path.join(rootDir, CRATES_DIR_REL);
    if (!fs.existsSync(cratesDir)) {
        console.log(`\n  [native] ✔ ${NATIVE_ADDON_REL} present.`);
        return null;
    }
    const newestSource = findNewestRustSource(cratesDir);
    if (newestSource && addonMtimeMs < newestSource.mtimeMs) {
        const addonTime = new Date(addonMtimeMs).toISOString();
        const srcTime = new Date(newestSource.mtimeMs).toISOString();
        return (
            `Stale native addon (${NATIVE_ADDON_REL}, mtime=${addonTime}) ` +
            `is older than ${CRATES_DIR_REL}/${newestSource.relativePath} ` +
            `(${srcTime}). Run 'npm run build:native'.`
        );
    }
    console.log(
        `\n  [native] ✔ ${NATIVE_ADDON_REL} is fresh against ${CRATES_DIR_REL}/ Rust sources.`,
    );
    return null;
}

function main(): void {
    console.log('=== Stale Build Artifact Guard ===');
    const rootDir = resolvePackageRoot(__dirname);
    const allOrphans = BUILD_PROJECTIONS.flatMap((pair) => auditBuildProjection(rootDir, pair));
    const nativeError = auditNativeAddonFreshness(rootDir);

    if (allOrphans.length > 0 || nativeError !== null) {
        if (allOrphans.length > 0) {
            console.error(
                `\n✖ ${allOrphans.length} build artifact(s) have no owning source — ` +
                    'validators would load stale code:',
            );
            for (const orphan of allOrphans.slice(0, MAX_ORPHAN_PREVIEW)) {
                console.error(`    ${orphan}`);
            }
            if (allOrphans.length > MAX_ORPHAN_PREVIEW) {
                console.error(`    ... and ${allOrphans.length - MAX_ORPHAN_PREVIEW} more`);
            }
            console.error(
                '\nFix: delete the listed files (or run a clean build). A rename without a clean',
            );
            console.error('build leaves the previous output behind because tsc never deletes.');
        }
        if (nativeError !== null) {
            console.error(`\n✖ ${nativeError}`);
        }
        process.exit(1);
    }

    console.log('\nConclusion: all build outputs and native addon are fresh ✔');
}

try {
    main();
} catch (error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    console.error(`\n✖ Stale artifact guard failed: ${message}`);
    process.exit(1);
}
