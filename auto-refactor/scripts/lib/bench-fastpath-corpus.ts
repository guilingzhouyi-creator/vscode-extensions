/**
 * Module: Verification Helper — Deterministic Fastpath Benchmark Corpus Generator
 * File Path: scripts/lib/bench-fastpath-corpus.ts
 * Architecture Role: Shared deterministic fixture-corpus generator used by
 *     `scripts/bench-fastpath.ts` to build isolated light and heavy TS corpora.
 * Dependencies & Triggers: Consumes Node fs/os/path; loaded by
 *     `scripts/bench-fastpath.ts` (and `scripts/dist/bench-fastpath.js`).
 * Responsibilities: Write `auto-refactor.config.json` and 1001 deterministic light or
 *     heavy TS source files into temporary benchmark directories; report mean file bytes.
 * Exit Semantics & Design Rationale: Pure filesystem setup with Windows transient-lock
 *     rename fallback; throws on fatal disk errors.
 */

import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';

function writeBenchConfig(targetDir: string): void {
    const benchmarkConfig = {
        format: 'json',
        failOnIssue: false,
        include: ['**/*.ts'],
        exclude: ['node_modules', '.git', 'dist'],
        thresholds: {
            magicNumberMin: 2,
            duplicateLiteralThreshold: 3,
            hardcodedStringMinLength: 3,
            fileLinesWarn: 400,
            fileLinesFail: 800,
            fileFunctionsWarn: 15,
            complexityWarn: 8,
            complexityFail: 12,
        },
        analyzers: {
            constants: {
                enabled: true,
                options: {
                    magicNumberMin: 2,
                    duplicateLiteralThreshold: 3,
                    hardcodedStringMinLength: 3,
                },
            },
            'large-file': {
                enabled: true,
                options: { fileLinesWarn: 50, fileLinesFail: 100, fileFunctionsWarn: 5 },
            },
            complexity: { enabled: true, options: { complexityWarn: 5, complexityFail: 10 } },
        },
        customAnalyzers: [],
        logLevel: 'silent',
        workers: 4,
        respectGitignore: false,
        failOnAnalyzerError: false,
    };
    fs.writeFileSync(
        path.join(targetDir, 'auto-refactor.config.json'),
        JSON.stringify(benchmarkConfig, null, 2),
    );
}

/**
 * Generate a deterministic light TS file for fastpath A/B benchmarking.
 *
 * @param fileIndex - Zero-based deterministic file seed index.
 * @returns Generated TypeScript source text.
 */
export function generateLightFileContent(fileIndex: number): string {
    const seedValue = fileIndex % 7;
    const parts = [
        `import { foo } from './dep${fileIndex % 13}';`,
        `export interface Opts${fileIndex} { mode: string; limit: number; flag?: boolean }`,
    ];
    for (let step = 0; step < 8; step++) {
        parts.push(
            `export function fn${fileIndex}_${step}(paramX: number, paramY: string): number {`,
            `  let accumulator = ${seedValue};`,
            `  if (paramX > ${step}) { for (let loopIdx = 0; loopIdx < 4; loopIdx++) { accumulator += paramX * loopIdx ? 0 : 0; } }`,
            `  switch (paramX) { case 1: accumulator++; break; case 2: accumulator--; break; default: accumulator += 2; }`,
            `  const tokenMessage = "token ${seedValue}"; if (paramY === tokenMessage) accumulator += 1;`,
            `  return accumulator > 0 ? accumulator : -accumulator;`,
            `}`,
        );
    }
    return parts.join('\n') + '\n';
}

/**
 * Generate a deterministic heavy TS file for fastpath A/B benchmarking.
 *
 * @param fileIndex - Zero-based deterministic file seed index.
 * @returns Generated TypeScript source text.
 */
export function generateHeavyFileContent(fileIndex: number): string {
    const parts = [`import { helper } from './dep${fileIndex % 17}';`];
    const seed = fileIndex * 31 + 7;
    for (let step = 0; step < 14; step++) {
        const coeffA = (step * 7 + seed) % 1000;
        const coeffB = (step * 13 + seed * 3) % 1000;
        const coeffC = (step * 17 + seed * 5) % 1000;
        const strLit = `"str token ${step} of ${fileIndex}"`;
        parts.push(
            `export function fn${fileIndex}_${step}(paramX: number, paramY: string): number {`,
            `  let accumulator = ${seed % 1000};`,
            `  if (paramX > ${coeffA}) {`,
            `    accumulator += ${coeffA};`,
            `    if (paramX > ${coeffB}) { accumulator -= ${coeffB}; } else { accumulator += ${coeffB}; }`,
            `  }`,
            `  for (let loopIdx = 0; loopIdx < ${(step % 5) + 2}; loopIdx++) {`,
            `    accumulator += loopIdx * ${coeffC};`,
            `    if (loopIdx > 2 && paramY === ${strLit}) { accumulator -= ${coeffC}; }`,
            `  }`,
            `  while (accumulator > 100000) { accumulator -= 1000; }`,
            `  const tokenMessage = ${strLit};`,
            `  switch (accumulator % 4) { case 0: accumulator += ${coeffA}; break; case 1: accumulator -= ${coeffB}; break; default: accumulator += 1; }`,
            `  return accumulator > 0 ? accumulator : -accumulator;`,
            `}`,
        );
    }
    return parts.join('\n') + '\n';
}

/**
 * Recreate a deterministic corpus directory with `targetCount` TS files and config.
 *
 * @param targetDir - Directory to populate with generated fixture files.
 * @param fileGenerator - Generator callback mapping file index to source string.
 * @param targetCount - Number of generated `.ts` files.
 * @returns Rounded average file byte size across sampled corpus entries.
 */
export function buildFastpathCorpus(
    targetDir: string,
    fileGenerator: (idx: number) => string,
    targetCount: number,
): number {
    try {
        fs.rmSync(targetDir, { recursive: true, force: true });
    } catch {
        try {
            fs.renameSync(
                targetDir,
                path.join(os.tmpdir(), `ar-stale-${path.basename(targetDir)}-${Date.now()}`),
            );
        } catch {
            /* ignore transient rename failure on Windows lock */
        }
    }
    fs.mkdirSync(targetDir, { recursive: true });
    for (let i = 0; i < targetCount; i++) {
        fs.writeFileSync(path.join(targetDir, `f${i}.ts`), fileGenerator(i));
    }
    writeBenchConfig(targetDir);
    let totalBytes = 0;
    let sampleCount = 0;
    for (let i = 0; i < targetCount; i += 25) {
        totalBytes += fs.statSync(path.join(targetDir, `f${i}.ts`)).size;
        sampleCount++;
    }
    return Math.round(totalBytes / sampleCount);
}
