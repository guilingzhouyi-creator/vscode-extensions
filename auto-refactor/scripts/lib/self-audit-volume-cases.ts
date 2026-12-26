/**
 * Module: Verification Helper — Multidimensional Self-Audit Volume & Entropy Cases
 * File Path: scripts/lib/self-audit-volume-cases.ts
 * Architecture Role: Implements CASE-01 (dual-scale ELOC/LOC volume envelope) and CASE-02
 *   (Shannon information entropy guard) for `scripts/validate-self-multidimensional-audit.ts`.
 * Dependencies & Triggers: Uses Node `fs` and `path`; imported by the multidimensional self-audit
 *   entrypoint and helper syntax cases (`countEffectiveLoc`).
 * Responsibilities:
 *   1. Discover all non-declaration `.ts` source files under `src/`.
 *   2. Compute effective code line counts while excluding blank lines and comments.
 *   3. Verify volume budgets (`<= 900` ELOC, `<= 1400` LOC) and Shannon entropy bounds.
 * Exit Semantics & Design Rationale: Pure audit helper functions returning booleans; never
 *   terminates the process so all 6 self-audit gates report together.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

interface FileVolumeStat {
    readonly relPath: string;
    readonly eloc: number;
    readonly loc: number;
    readonly ratio: string;
    readonly dilution: number;
}

interface OverBudgetEntry {
    readonly relPath: string;
    readonly reason: string;
}

interface LowEntropyEntry {
    readonly relPath: string;
    readonly entropy: number;
}

const MAX_ELOC_BUDGET = 900;
const MAX_PHYSICAL_LOC_BUDGET = 1400;
const TARGET_DENSITY_RATIO = 3.0;
const MIN_ENTROPY_CHARS = 50;
const MIN_FILE_ENTROPY = 3.0;
const MIN_MEAN_ENTROPY = 3.5;
const MAX_MEAN_ENTROPY = 6.5;
const TOP_LARGE_FILE_LIMIT = 5;
const BLOCK_COMMENT_CLOSE_RE = /\*\//;
const COMMENT_LINE_RE = /^(?:\/\/|\*)/;

/**
 * Recursively collects all non-declaration `.ts` source files under `dirPath`.
 *
 * @param dirPath - Directory to walk.
 * @returns Absolute paths of discovered TypeScript source files.
 */
export function collectTsSourceFiles(dirPath: string): string[] {
    const files: string[] = [];
    for (const entry of fs.readdirSync(dirPath, { withFileTypes: true })) {
        const fullPath = path.join(dirPath, entry.name);
        if (entry.isDirectory()) {
            files.push(...collectTsSourceFiles(fullPath));
        } else if (entry.isFile() && entry.name.endsWith('.ts') && !entry.name.endsWith('.d.ts')) {
            files.push(fullPath);
        }
    }
    return files;
}

/**
 * Counts effective code lines excluding whitespace and single/multi-line comments.
 *
 * @param content - UTF-8 source text.
 * @returns Count of effective lines.
 */
export function countEffectiveLoc(content: string): number {
    const lines = content.split('\n');
    let effectiveLoc = 0;
    let inBlockComment = false;
    for (const rawLine of lines) {
        const line = rawLine.trim();
        if (!line) continue;
        if (inBlockComment) {
            if (BLOCK_COMMENT_CLOSE_RE.test(line)) inBlockComment = false;
            continue;
        }
        if (line.startsWith('/*')) {
            if (!BLOCK_COMMENT_CLOSE_RE.test(line)) inBlockComment = true;
            continue;
        }
        if (COMMENT_LINE_RE.test(line)) continue;
        effectiveLoc += 1;
    }
    return effectiveLoc;
}

function calculateShannonEntropy(text: string): number {
    if (!text || text.length === 0) return 0;
    const freq = new Map<string, number>();
    for (const ch of text) {
        freq.set(ch, (freq.get(ch) ?? 0) + 1);
    }
    let entropy = 0;
    const len = text.length;
    for (const count of freq.values()) {
        const probability = count / len;
        entropy -= probability * Math.log2(probability);
    }
    return entropy;
}

function measureFileVolume(rootDir: string, filePath: string): FileVolumeStat {
    const content = fs.readFileSync(filePath, 'utf8');
    const loc = content.split('\n').length;
    const eloc = countEffectiveLoc(content);
    const relPath = path.relative(rootDir, filePath).replace(/\\/g, '/');
    const ratio = loc > 0 ? `${((eloc / loc) * 100).toFixed(1)}%` : '0.0%';
    const dilution = eloc > 0 ? Number((loc / eloc).toFixed(2)) : 1.0;
    return { relPath, eloc, loc, ratio, dilution };
}

/**
 * Audits all `src/` files against the dual-scale ELOC/LOC volume budget (CASE-01).
 *
 * @param rootDir - Package root directory.
 * @param allFiles - Absolute paths of `.ts` files to inspect.
 * @returns True when every file stays within ELOC and LOC bounds.
 */
export function auditFileVolumeBudget(rootDir: string, allFiles: readonly string[]): boolean {
    console.log(
        `[CASE-01] Dual-Scale Volume & Bidirectional Dynamic Envelope Guard (Max <= ${MAX_ELOC_BUDGET} ELOC, <= ${MAX_PHYSICAL_LOC_BUDGET} LOC, Ratio ~ 1:${TARGET_DENSITY_RATIO})`,
    );
    const fileStats: FileVolumeStat[] = [];
    const overBudgetFiles: OverBudgetEntry[] = [];
    let totalDilution = 0;

    for (const filePath of allFiles) {
        const stat = measureFileVolume(rootDir, filePath);
        totalDilution += stat.dilution;
        fileStats.push(stat);

        if (stat.eloc > MAX_ELOC_BUDGET) {
            overBudgetFiles.push({
                relPath: stat.relPath,
                reason: `${stat.eloc} ELOC > ${MAX_ELOC_BUDGET} ELOC (LOC: ${stat.loc})`,
            });
        } else if (stat.loc > MAX_PHYSICAL_LOC_BUDGET) {
            overBudgetFiles.push({
                relPath: stat.relPath,
                reason: `${stat.loc} LOC > ${MAX_PHYSICAL_LOC_BUDGET} LOC (ELOC: ${stat.eloc})`,
            });
        }
    }

    fileStats.sort((a, b) => b.eloc - a.eloc);
    console.log('  Top 5 largest files by semantic ELOC:');
    for (let idx = 0; idx < Math.min(TOP_LARGE_FILE_LIMIT, fileStats.length); idx += 1) {
        const entry = fileStats[idx];
        console.log(
            `    ${idx + 1}. ${entry.relPath} (${entry.eloc} ELOC / ${entry.loc} LOC, effective: ${entry.ratio}, dilution: 1:${entry.dilution})`,
        );
    }

    const avgDilution = (totalDilution / (fileStats.length || 1)).toFixed(2);
    console.log(
        `  Average dilution ratio across ${fileStats.length} files: 1:${avgDilution} (healthy golden range [1:1.0, 1:3.0])`,
    );

    if (overBudgetFiles.length > 0) {
        console.error(`  ✖ BLOCK  ${overBudgetFiles.length} file(s) exceeded volume budget:`);
        for (const item of overBudgetFiles) {
            console.error(`     - ${item.relPath}: ${item.reason}`);
        }
        return false;
    }

    const maxEloc = fileStats[0]?.eloc ?? 0;
    const maxLoc = Math.max(0, ...fileStats.map((entry) => entry.loc));
    console.log(
        `  ✔  100% files conform to dual-scale volume & bidirectional envelope (Max: ${maxEloc} ELOC < ${MAX_ELOC_BUDGET}, ${maxLoc} LOC < ${MAX_PHYSICAL_LOC_BUDGET})\n`,
    );
    return true;
}

/**
 * Audits character Shannon entropy bounds across all `src/` TypeScript files (CASE-02).
 *
 * @param rootDir - Package root directory.
 * @param allFiles - Absolute paths of `.ts` files to inspect.
 * @returns True when per-file and mean entropy bounds hold.
 */
export function auditShannonEntropy(rootDir: string, allFiles: readonly string[]): boolean {
    console.log('[CASE-02] Shannon Information Entropy Guard');
    let totalEntropy = 0;
    let auditedCount = 0;
    const lowEntropyFiles: LowEntropyEntry[] = [];

    for (const filePath of allFiles) {
        const content = fs.readFileSync(filePath, 'utf8');
        if (content.length < MIN_ENTROPY_CHARS) continue;
        const entropy = calculateShannonEntropy(content);
        totalEntropy += entropy;
        auditedCount += 1;
        if (entropy < MIN_FILE_ENTROPY) {
            lowEntropyFiles.push({
                relPath: path.relative(rootDir, filePath).replace(/\\/g, '/'),
                entropy,
            });
        }
    }

    const meanEntropy = auditedCount > 0 ? totalEntropy / auditedCount : 0;
    console.log(
        `  Mean Shannon entropy: ${meanEntropy.toFixed(3)} bits/char across ${auditedCount} files`,
    );

    if (
        lowEntropyFiles.length > 0 ||
        meanEntropy < MIN_MEAN_ENTROPY ||
        meanEntropy > MAX_MEAN_ENTROPY
    ) {
        console.error(
            `  ✖ BLOCK  Entropy bounds violated: low count: ${lowEntropyFiles.length}, mean: ${meanEntropy}`,
        );
        return false;
    }
    console.log(
        `  ✔  Shannon entropy healthy (mean ${meanEntropy.toFixed(2)} in [${MIN_MEAN_ENTROPY}, ${MAX_MEAN_ENTROPY}], 0 files < ${MIN_FILE_ENTROPY.toFixed(1)})\n`,
    );
    return true;
}
