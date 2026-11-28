#!/usr/bin/env node
/**
 * Module: Validation — Test Suite Manifest Integrity
 * File Path: scripts/validate-suite-manifest.ts
 * Architecture Role: Guards the test suite registry in both directions without circular imports
 *   by reading pure data from `common/suite-registry` and `common/suite-filters` and checking
 *   them independently against `scripts/`, `scripts/dist/`, `dist/`, and `tests/unit/`.
 * Dependencies & Triggers: Executed by `test-parallel`; imports `common/suite-registry`,
 *   `common/suite-filters`, and `common/runner-process` (`resolvePackageRoot`).
 * Responsibilities:
 *   1. Assert every registered target script (and its exact owning TS/MTS/CTS source) exists.
 *   2. Assert every `VITEST_SUITE_FILTERS` entry points to existing Vitest test files.
 *   3. Assert every top-level script under `scripts/` is registered, exempt, or a benchmark.
 *   4. Assert exemption and benchmark declarations stay free of stale entries.
 * Exit Semantics & Design Rationale: Read-only verification; exits 0 on full closure, 1 on drift.
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { resolvePackageRoot, type SuiteEntry } from './common/runner-process';
import { VITEST_SUITE_FILTERS } from './common/suite-filters';
import { PARALLEL_SUITES, SEQUENTIAL_SUITES } from './common/suite-registry';

/**
 * Stems of top-level `scripts/` files intentionally excluded from `npm test` suite execution.
 *
 * Each entry requires an explicit reason (e.g. the runner itself, shared helper, or offline tool).
 */
const EXEMPT_STEMS = new Map<string, string>([
    ['test-parallel', 'the parallel engine itself; invoked by npm test, not by itself'],
]);

/** Benchmark stems: measured by `npm run benchmark`, not by correctness assertions. */
const BENCHMARK_STEMS: ReadonlySet<string> = new Set([
    'benchmark',
    'bench-asymmetric',
    'bench-baselines',
    'bench-deep-stress',
    'bench-diff',
    'bench-fastpath',
    'bench-hot-paths',
    'bench-operators',
    'bench-oxc-modea',
    'bench-performance-matrix',
    'bench-quant',
    'bench-warm',
]);

const SCRIPTS_PREFIX = 'scripts/';
const SCRIPTS_DIST_PREFIX = 'scripts/dist/';
const DIST_PREFIX = 'dist/';
const TOP_SCRIPT_EXT_RE = /\.(js|ts|mjs|cjs|mts|cts)$/;
const TS_SOURCE_EXT_RE = /\.(ts|mts|cts)$/;

function stripScriptExt(fileName: string): string {
    return fileName.replace(TOP_SCRIPT_EXT_RE, '');
}

function resolveStemSource(scriptsDir: string, stem: string): string | null {
    for (const ext of ['.ts', '.mts', '.cts', '.js', '.mjs', '.cjs']) {
        if (fs.existsSync(path.join(scriptsDir, `${stem}${ext}`))) {
            return `${stem}${ext}`;
        }
    }
    return null;
}

function collectRegisteredTargets(suites: readonly SuiteEntry[]): Set<string> {
    const targets = new Set<string>();
    for (const suite of suites) {
        if (suite.script) {
            targets.add(suite.script);
        }
        for (const member of suite.composite ?? []) {
            targets.add(member);
        }
    }
    return targets;
}

function resolveExpectedSourceExts(compiledExt: string): readonly string[] {
    if (compiledExt === '.mjs') {
        return ['.mts', '.mjs'];
    }
    if (compiledExt === '.cjs') {
        return ['.cts', '.cjs'];
    }
    return ['.ts', '.tsx', '.js'];
}

function resolveOwningSourceForArtifact(rootDir: string, relTarget: string): string | null {
    const ext = path.extname(relTarget);
    if (relTarget.startsWith(SCRIPTS_DIST_PREFIX)) {
        const stem = relTarget.slice(SCRIPTS_DIST_PREFIX.length, -ext.length);
        const candidates = resolveExpectedSourceExts(ext).map((s) => `scripts/${stem}${s}`);
        return candidates.find((candidate) => fs.existsSync(path.join(rootDir, candidate))) ?? null;
    }
    if (relTarget.startsWith(DIST_PREFIX)) {
        const stem = relTarget.slice(DIST_PREFIX.length, -ext.length);
        const candidates = resolveExpectedSourceExts(ext).map((s) => `src/${stem}${s}`);
        return candidates.find((candidate) => fs.existsSync(path.join(rootDir, candidate))) ?? null;
    }
    return relTarget;
}

function checkRegisteredTargetsExist(rootDir: string, registered: ReadonlySet<string>): void {
    const missingArtifacts = [...registered]
        .filter((rel) => !fs.existsSync(path.join(rootDir, rel)))
        .sort();
    assert.deepStrictEqual(
        missingArtifacts,
        [],
        `suite-registry registers ${missingArtifacts.length} target(s) that do not exist:\n` +
            `  ${missingArtifacts.join('\n  ')}\n` +
            'Drop the stale entry, build scripts/dist, or fix the path.',
    );

    const missingSources = [...registered]
        .filter((rel) => resolveOwningSourceForArtifact(rootDir, rel) === null)
        .sort();
    assert.deepStrictEqual(
        missingSources,
        [],
        `suite-registry registers ${missingSources.length} compiled target(s) with no owning source:\n` +
            `  ${missingSources.join('\n  ')}`,
    );
    console.log(`  ✔ all ${registered.size} registered suite target(s) and owning sources exist`);
}

function checkVitestFiltersExist(rootDir: string): void {
    const seenNames = new Set<string>();
    const missingFiles: string[] = [];

    for (const [name, files] of VITEST_SUITE_FILTERS) {
        assert.ok(!seenNames.has(name), `Duplicate Vitest filter name: ${name}`);
        seenNames.add(name);
        assert.ok(files.length > 0, `Vitest filter '${name}' must list at least one test file`);
        for (const rel of files) {
            if (!fs.existsSync(path.join(rootDir, rel))) {
                missingFiles.push(`${name} -> ${rel}`);
            }
        }
    }

    assert.deepStrictEqual(
        missingFiles,
        [],
        `VITEST_SUITE_FILTERS references missing test file(s):\n  ${missingFiles.join('\n  ')}`,
    );
    console.log(`  ✔ all ${VITEST_SUITE_FILTERS.length} Vitest suite filter(s) exist on disk`);
}

function resolveCompiledRel(fileName: string): string {
    const stem = stripScriptExt(fileName);
    if (fileName.endsWith('.mts')) {
        return `${SCRIPTS_DIST_PREFIX}${stem}.mjs`;
    }
    if (fileName.endsWith('.cts')) {
        return `${SCRIPTS_DIST_PREFIX}${stem}.cjs`;
    }
    return `${SCRIPTS_DIST_PREFIX}${stem}.js`;
}

function isRegisteredSourceFile(registered: ReadonlySet<string>, fileName: string): boolean {
    if (!TS_SOURCE_EXT_RE.test(fileName)) {
        return registered.has(`${SCRIPTS_PREFIX}${fileName}`);
    }
    const stem = stripScriptExt(fileName);
    return (
        registered.has(resolveCompiledRel(fileName)) ||
        registered.has(`${SCRIPTS_PREFIX}${stem}.js`)
    );
}

function checkNoOrphanSuites(scriptsDir: string, registered: ReadonlySet<string>): void {
    const onDisk = fs
        .readdirSync(scriptsDir, { withFileTypes: true })
        .filter((entry) => entry.isFile() && TOP_SCRIPT_EXT_RE.test(entry.name))
        .map((entry) => entry.name)
        .sort();

    const orphans: string[] = [];
    for (const fileName of onDisk) {
        const stem = stripScriptExt(fileName);
        if (EXEMPT_STEMS.has(stem) || BENCHMARK_STEMS.has(stem)) {
            continue;
        }
        if (isRegisteredSourceFile(registered, fileName)) {
            continue;
        }
        orphans.push(`${SCRIPTS_PREFIX}${fileName}`);
    }

    assert.deepStrictEqual(
        orphans,
        [],
        `${orphans.length} validation script(s) exist on disk but never run in the gate:\n` +
            `  ${orphans.join('\n  ')}\n` +
            'Register them in scripts/common/suite-registry.ts, or add them to EXEMPT_STEMS with a reason.',
    );
    console.log(
        `  ✔ every script under scripts/ is accounted for (${onDisk.length} files, ` +
            `${registered.size} registered, ${EXEMPT_STEMS.size} exempt, ${BENCHMARK_STEMS.size} benchmarks)`,
    );
}

function checkExemptionsAreCurrent(scriptsDir: string): void {
    const stale = [...EXEMPT_STEMS.keys()]
        .filter((stem) => resolveStemSource(scriptsDir, stem) === null)
        .sort();
    assert.deepStrictEqual(
        stale,
        [],
        `EXEMPT_STEMS lists script(s) that no longer exist: ${stale.join(', ')}`,
    );
    console.log(`  ✔ all ${EXEMPT_STEMS.size} exemption(s) refer to existing scripts`);
}

const HANDWRITTEN_JS_EXT_RE = /\.(js|mjs|cjs)$/;
const IGNORED_JS_GUARD_SUBDIRS: ReadonlySet<string> = new Set([
    'dist',
    '.corpus',
    '.equivalence-corpus',
    'node_modules',
]);

function collectHandwrittenJs(dir: string, relPrefix: string, out: string[]): void {
    const entries = fs.readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
        if (entry.isDirectory()) {
            if (!IGNORED_JS_GUARD_SUBDIRS.has(entry.name)) {
                collectHandwrittenJs(path.join(dir, entry.name), `${relPrefix}${entry.name}/`, out);
            }
            continue;
        }
        if (entry.isFile() && HANDWRITTEN_JS_EXT_RE.test(entry.name)) {
            out.push(`${relPrefix}${entry.name}`);
        }
    }
}

function checkNoHandwrittenJs(scriptsDir: string): void {
    const survivors: string[] = [];
    collectHandwrittenJs(scriptsDir, SCRIPTS_PREFIX, survivors);
    survivors.sort();
    assert.deepStrictEqual(
        survivors,
        [],
        `handwritten JS/CJS/MJS file(s) must not remain under scripts/:\n  ${survivors.join('\n  ')}`,
    );
    console.log('  ✔ zero handwritten .js/.cjs/.mjs files remain under scripts/');
}

function main(): void {
    const rootDir = resolvePackageRoot(__dirname);
    const scriptsDir = path.join(rootDir, 'scripts');
    const registered = collectRegisteredTargets([...PARALLEL_SUITES, ...SEQUENTIAL_SUITES]);

    checkRegisteredTargetsExist(rootDir, registered);
    checkVitestFiltersExist(rootDir);
    checkNoOrphanSuites(scriptsDir, registered);
    checkExemptionsAreCurrent(scriptsDir);
    checkNoHandwrittenJs(scriptsDir);
    console.log('\nALL SUITE MANIFEST CHECKS PASSED SUCCESSFULLY!');
}

main();
