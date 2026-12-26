/**
 * Module: CLI — Redundancy Gate Filesystem & Compiled Constants Loader
 * File Path: src/cli/self-gate-redundancy-loader.ts
 * Architecture Role: Async source collector and compiled `dist/core/constants/*` module loader
 *   supporting `self-gate-redundancy.ts` without mixing traversal plumbing with gate verdicts.
 * Dependencies & Triggers: Consumes `node:fs`, `node:module`, `node:path`, and
 *   `RedundancySourceFile`; invoked by `src/cli/self-gate-redundancy.ts`.
 * Responsibilities:
 *   1. Probe directory/file existence asynchronously via `fs.promises.access`;
 *   2. Collect deterministic sorted `src/**\/*.ts` and `src/analyzers/*.ts` files;
 *   3. Load fresh `dist/core/constants/{rule-codes,analyzer-bitmask}.js` via `createRequire`;
 *   4. Read `src/core/router/prefix-triage-index.ts` source text asynchronously.
 * Exit Semantics & Design Rationale: Strictly async FS I/O; returns null on missing/invalid
 *   dist exports so callers emit exact gate BLOCK diagnostics.
 */

import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as path from 'node:path';
import type { RedundancySourceFile } from '../core/governance/redundancy/redundancy-auditor';

const DIR_DIST = 'dist';
const DIR_NODE_MODULES = 'node_modules';
const EXT_TS = '.ts';
const EXT_DTS = '.d.ts';
const ENCODING_UTF8 = 'utf8';
const REL_RULE_CODES_JS = 'dist/core/constants/rule-codes.js';
const REL_BITMASK_JS = 'dist/core/constants/analyzer-bitmask.js';
const REL_PREFIX_TRIAGE = 'core/router/prefix-triage-index.ts';

const dynamicRequire = createRequire(__filename);

/** Compiled constant exports loaded from `dist/core/constants/*`. */
export interface LoadedDistConstants {
    readonly builtinAnalyzers: readonly string[];
    readonly allAnalyzersMask: number;
    readonly analyzerNameToBit: Readonly<Record<string, number | undefined>>;
    readonly analyzerMaskToNames: (mask: number) => string[];
}

/**
 * Checks asynchronously whether a filesystem path is accessible.
 *
 * @param targetPath - Filesystem path to probe.
 * @returns True when accessible, false otherwise.
 */
export async function checkPathExists(targetPath: string): Promise<boolean> {
    try {
        await fs.promises.access(targetPath);
        return true;
    } catch {
        return false;
    }
}

/**
 * Recursively collects deterministic sorted `.ts` files under `dir`, skipping `node_modules`,
 * `dist`, and `.d.ts` declaration files. Concurrency: reentrant across separate accumulators.
 *
 * @param dir - Directory to traverse.
 * @param root - Repository root used to compute normalized relative paths.
 * @param acc - Mutable accumulator array receiving discovered source records.
 */
export async function walkTypeScriptSources(
    dir: string,
    root: string,
    acc: RedundancySourceFile[],
): Promise<void> {
    const entries = await fs.promises.readdir(dir, { withFileTypes: true });
    entries.sort((first, second) => first.name.localeCompare(second.name));

    for (const entry of entries) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            if (entry.name !== DIR_NODE_MODULES && entry.name !== DIR_DIST) {
                await walkTypeScriptSources(fullPath, root, acc);
            }
            continue;
        }
        if (entry.isFile() && entry.name.endsWith(EXT_TS) && !entry.name.endsWith(EXT_DTS)) {
            const content = await fs.promises.readFile(fullPath, ENCODING_UTF8);
            acc.push({
                relativePath: path.relative(root, fullPath).replace(/\\/g, '/'),
                content,
            });
        }
    }
}

/**
 * Reads direct `.ts` module children (excluding `.d.ts`) under `analyzersDir`.
 * Concurrency: stateless and reentrant across concurrent read-only invocations.
 *
 * @param analyzersDir - Absolute path to `src/analyzers`.
 * @param root - Repository root for normalized relative paths.
 * @returns Sorted list of analyzer source file records.
 */
export async function readAnalyzerModuleFiles(
    analyzersDir: string,
    root: string,
): Promise<RedundancySourceFile[]> {
    const entries = await fs.promises.readdir(analyzersDir, { withFileTypes: true });
    entries.sort((first, second) => first.name.localeCompare(second.name));
    const files: RedundancySourceFile[] = [];

    for (const entry of entries) {
        if (!entry.isFile() || !entry.name.endsWith(EXT_TS) || entry.name.endsWith(EXT_DTS)) {
            continue;
        }
        const fullPath = path.join(analyzersDir, entry.name);
        const content = await fs.promises.readFile(fullPath, ENCODING_UTF8);
        files.push({
            relativePath: path.relative(root, fullPath).replace(/\\/g, '/'),
            content,
        });
    }
    return files;
}

/**
 * Reads `src/core/router/prefix-triage-index.ts` asynchronously.
 *
 * @param srcDir - Absolute `src` directory path.
 * @returns Source text, or null when unreadable.
 */
export async function readPrefixTriageSource(srcDir: string): Promise<string | null> {
    try {
        return await fs.promises.readFile(path.join(srcDir, REL_PREFIX_TRIAGE), ENCODING_UTF8);
    } catch {
        return null;
    }
}

/**
 * Loads compiled `rule-codes.js` and `analyzer-bitmask.js` from `root/dist`, bypassing stale
 * require cache entries so isolated workspaces are evaluated cleanly.
 *
 * @param root - Target repository root containing `dist/`.
 * @returns Loaded constant exports, or null if `dist` constants are missing or malformed.
 */
export function loadDistConstants(root: string): LoadedDistConstants | null {
    try {
        const ruleCodesResolved = dynamicRequire.resolve(path.join(root, REL_RULE_CODES_JS));
        const bitmaskResolved = dynamicRequire.resolve(path.join(root, REL_BITMASK_JS));
        delete dynamicRequire.cache[ruleCodesResolved];
        delete dynamicRequire.cache[bitmaskResolved];

        const ruleCodes = dynamicRequire(ruleCodesResolved) as Record<string, unknown>;
        const bitmask = dynamicRequire(bitmaskResolved) as Record<string, unknown>;
        const builtinAnalyzers = ruleCodes.BUILTIN_ANALYZERS;
        const allAnalyzersMask = bitmask.ALL_ANALYZERS_MASK;
        const analyzerNameToBit = bitmask.ANALYZER_NAME_TO_BIT;
        const analyzerMaskToNames = bitmask.analyzerMaskToNames;

        if (
            !Array.isArray(builtinAnalyzers) ||
            typeof allAnalyzersMask !== 'number' ||
            typeof analyzerNameToBit !== 'object' ||
            analyzerNameToBit === null ||
            typeof analyzerMaskToNames !== 'function'
        ) {
            return null;
        }
        return {
            builtinAnalyzers: builtinAnalyzers as readonly string[],
            allAnalyzersMask,
            analyzerNameToBit: analyzerNameToBit as Readonly<Record<string, number | undefined>>,
            analyzerMaskToNames: analyzerMaskToNames as (mask: number) => string[],
        };
    } catch {
        return null;
    }
}
