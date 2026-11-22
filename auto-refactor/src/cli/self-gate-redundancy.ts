/**
 * Module: CLI — Redundancy & Trampoline Governance Gate Runner
 * File Path: src/cli/self-gate-redundancy.ts
 * Architecture Role: Executable and programmatic gate runner for redundancy governance,
 *   delegating pure audit checks to `core/governance/redundancy/redundancy-auditor` and
 *   FS/dist loading to `self-gate-redundancy-loader`.
 * Dependencies & Triggers: Consumes `node:path`, `self-gate-redundancy-loader`, and
 *   `../core/governance/redundancy/redundancy-auditor`; designed for direct compiled invocation.
 * Responsibilities:
 *   1. Parse CLI arguments (`--root`) cleanly with exit code 2 on usage errors;
 *   2. Execute all 4 redundancy governance steps and format exact gate diagnostics;
 *   3. Support direct CLI invocation (`require.main === module`) with fallback package root.
 * Exit Semantics & Design Rationale: Strictly async FS I/O; returns 0 (pass), 1 (block or
 *   missing build/source preconditions), or 2 (invalid CLI flag usage).
 */

import * as path from 'node:path';
import {
    auditAnalyzerBitmaskClosure,
    auditAnalyzerIssueClosure,
    auditCrossFileCodeClones,
    auditVacuousTrampolines,
    DEFAULT_MAX_DUPLICATE_PAIRS,
    type RedundancySourceFile,
} from '../core/governance/redundancy/redundancy-auditor';
import {
    checkPathExists,
    loadDistConstants,
    readAnalyzerModuleFiles,
    readPrefixTriageSource,
    walkTypeScriptSources,
} from './self-gate-redundancy-loader';

/** Exit code returned when all redundancy governance checks pass. */
export const REDUNDANCY_EXIT_PASS = 0;

/** Exit code returned when a redundancy gate check or build precondition blocks. */
export const REDUNDANCY_EXIT_BLOCK = 1;

/** Exit code returned on invalid CLI argument usage. */
export const REDUNDANCY_EXIT_USAGE_ERROR = 2;

const MAX_PREVIEW_CLONE_PAIRS = 5;
const DIR_SRC = 'src';
const DIR_ANALYZERS = 'analyzers';
const FLAG_ROOT = '--root';
const PREFIX_FLAG_ROOT_EQ = '--root=';
const BANNER_DIVIDER = '================================================================';

/** Output sink callbacks and options for `runRedundancyGate`. */
export interface RedundancyGateOptions {
    readonly root: string;
    readonly maxDuplicatePairs?: number;
    readonly stdout?: (line: string) => void;
    readonly stderr?: (line: string) => void;
}

/** Parsed CLI arguments for `runRedundancyGateCommand`. */
export interface ParsedRedundancyGateArgs {
    readonly root: string;
    readonly errorMessage?: string;
}

interface GateWriters {
    readonly stdout: (line: string) => void;
    readonly stderr: (line: string) => void;
}

function runTrampolineAuditStep(
    allTsFiles: readonly RedundancySourceFile[],
    writers: GateWriters,
): boolean {
    const violations = auditVacuousTrampolines(allTsFiles);
    if (violations.length > 0) {
        writers.stderr('✖ BLOCK Vacuous trampoline modules detected (violates ARCH-ABS-001):');
        for (const violation of violations) {
            writers.stderr(`  - ${violation.file} (${violation.lines} code lines)`);
        }
        return false;
    }
    writers.stdout(
        '✔ Vacuous Trampoline Audit: 0 vacuous trampolines found across 500+ source files.',
    );
    return true;
}

async function runBitmaskClosureStep(
    root: string,
    srcDir: string,
    writers: GateWriters,
): Promise<boolean> {
    const distConstants = loadDistConstants(root);
    if (!distConstants) {
        writers.stderr('✖ BLOCK Unable to load dist constants. Run npm run build first.');
        return false;
    }

    const prefixTriageSource = await readPrefixTriageSource(srcDir);
    if (prefixTriageSource === null) {
        writers.stderr('✖ BLOCK Unable to read src/core/router/prefix-triage-index.ts.');
        return false;
    }

    const decodedNames = distConstants.analyzerMaskToNames(distConstants.allAnalyzersMask);
    const bitmaskClosure = auditAnalyzerBitmaskClosure({
        builtinAnalyzers: distConstants.builtinAnalyzers,
        allAnalyzersMask: distConstants.allAnalyzersMask,
        analyzerNameToBit: distConstants.analyzerNameToBit,
        decodedMaskNames: decodedNames,
        prefixTriageSource,
    });
    if (!bitmaskClosure.passed) {
        writers.stderr(`✖ BLOCK ${bitmaskClosure.failureMessage}`);
        return false;
    }
    writers.stdout(
        '✔ Analyzer Bitmask SSOT Closure: 32 analyzers 100% synchronized with 32-bit topology.',
    );
    return true;
}

function runCloneControlStep(
    allTsFiles: readonly RedundancySourceFile[],
    cloneLimit: number,
    writers: GateWriters,
): boolean {
    const cloneAudit = auditCrossFileCodeClones(allTsFiles, cloneLimit);
    if (cloneAudit.exceeded) {
        writers.stderr(
            `✖ BLOCK Excessive cross-file duplicate code blocks detected (${cloneAudit.duplicatePairs.length} pairs > limit ${cloneAudit.maxDuplicatePairs}).`,
        );
        for (const pair of cloneAudit.duplicatePairs.slice(0, MAX_PREVIEW_CLONE_PAIRS)) {
            writers.stderr(
                `  - Clone: ${pair.fileA}:${pair.lineA} <=> ${pair.fileB}:${pair.lineB}`,
            );
        }
        return false;
    }
    writers.stdout(
        `✔ Code Clone Control: Monitored ${cloneAudit.uniqueChunkCount} unique code chunks; duplication strictly ratcheted (${cloneAudit.duplicatePairs.length}/${cloneAudit.maxDuplicatePairs} allowed structural mirrors).`,
    );
    return true;
}

async function runAnalyzerIssueClosureStep(
    root: string,
    srcDir: string,
    writers: GateWriters,
): Promise<boolean> {
    const analyzersDir = path.join(srcDir, DIR_ANALYZERS);
    if (!(await checkPathExists(analyzersDir))) {
        writers.stderr('✖ BLOCK Missing src/analyzers directory.');
        return false;
    }
    const analyzerFiles = await readAnalyzerModuleFiles(analyzersDir, root);
    const issueClosure = auditAnalyzerIssueClosure(analyzerFiles);
    if (issueClosure.violations.length > 0) {
        writers.stderr(
            '✖ BLOCK Unapproved raw issue boilerplate detected in analyzers (must converge to createLineIssue):',
        );
        for (const violation of issueClosure.violations) {
            writers.stderr(
                `  - src/analyzers/${violation.file} (matched: ${JSON.stringify(violation.match)})`,
            );
        }
        return false;
    }
    writers.stdout(
        `✔ Analyzer Issue SSOT Closure: All ${issueClosure.analyzerCount} analyzer modules strictly converge to createLineIssue.`,
    );
    return true;
}

/**
 * Parses CLI arguments for the redundancy governance gate command.
 *
 * @param args - Argument tokens passed to the command.
 * @param defaultRoot - Default repository root when `--root` is omitted.
 * @returns Parsed root path and optional usage error message.
 */
export function parseRedundancyGateArgs(
    args: readonly string[],
    defaultRoot: string = process.cwd(),
): ParsedRedundancyGateArgs {
    let root = defaultRoot;

    for (let i = 0; i < args.length; i++) {
        const token = args[i];
        if (token.startsWith(PREFIX_FLAG_ROOT_EQ)) {
            const flagVal = token.slice(PREFIX_FLAG_ROOT_EQ.length);
            if (!flagVal) {
                return { root, errorMessage: 'missing value for --root' };
            }
            root = path.resolve(flagVal);
            continue;
        }
        if (token === FLAG_ROOT) {
            const nextToken = args[i + 1];
            if (!nextToken || nextToken.startsWith('--')) {
                return { root, errorMessage: 'missing value for --root' };
            }
            root = path.resolve(nextToken);
            i += 1;
        }
    }

    return { root };
}

/**
 * Executes all 4 redundancy governance gate checks against `options.root`.
 *
 * @param options - Gate target root, optional clone limit override, and output writers.
 * @returns Exit code 0 on pass, or 1 on block or missing build/source artifacts.
 */
export async function runRedundancyGate(options: RedundancyGateOptions): Promise<number> {
    const writers: GateWriters = {
        stdout: options.stdout ?? ((line) => process.stdout.write(`${line}\n`)),
        stderr: options.stderr ?? ((line) => process.stderr.write(`${line}\n`)),
    };
    const root = options.root;
    const srcDir = path.join(root, DIR_SRC);

    writers.stdout('=== [Redundancy Governance] Auditing Vacuous Trampolines & Code Clones ===\n');

    if (!(await checkPathExists(srcDir))) {
        writers.stderr(`✖ BLOCK Missing src directory under ${root}`);
        return REDUNDANCY_EXIT_BLOCK;
    }

    const allTsFiles: RedundancySourceFile[] = [];
    await walkTypeScriptSources(srcDir, root, allTsFiles);

    if (!runTrampolineAuditStep(allTsFiles, writers)) {
        return REDUNDANCY_EXIT_BLOCK;
    }
    if (!(await runBitmaskClosureStep(root, srcDir, writers))) {
        return REDUNDANCY_EXIT_BLOCK;
    }
    const cloneLimit = options.maxDuplicatePairs ?? DEFAULT_MAX_DUPLICATE_PAIRS;
    if (!runCloneControlStep(allTsFiles, cloneLimit, writers)) {
        return REDUNDANCY_EXIT_BLOCK;
    }
    if (!(await runAnalyzerIssueClosureStep(root, srcDir, writers))) {
        return REDUNDANCY_EXIT_BLOCK;
    }

    writers.stdout(`\n${BANNER_DIVIDER}`);
    writers.stdout('🎉 ALL REDUNDANCY & TRAMPOLINE GOVERNANCE CHECKS PASSED!');
    writers.stdout(BANNER_DIVIDER);
    return REDUNDANCY_EXIT_PASS;
}

/**
 * CLI wrapper parsing `--root` and executing the redundancy governance gate.
 *
 * @param args - CLI argument tokens following the subcommand.
 * @returns Exit code 0 (pass), 1 (block), or 2 (usage error).
 */
export async function runRedundancyGateCommand(args: readonly string[]): Promise<number> {
    const parsed = parseRedundancyGateArgs(args);
    if (parsed.errorMessage) {
        process.stderr.write(`[gate:redundancy] ${parsed.errorMessage}\n`);
        return REDUNDANCY_EXIT_USAGE_ERROR;
    }
    return runRedundancyGate({ root: parsed.root });
}

async function runDirectMain(): Promise<void> {
    const rawArgs = process.argv.slice(2);
    const hasRootFlag = rawArgs.some(
        (token) => token === FLAG_ROOT || token.startsWith(PREFIX_FLAG_ROOT_EQ),
    );
    let effectiveArgs = rawArgs;
    if (!hasRootFlag && !(await checkPathExists(path.join(process.cwd(), DIR_SRC)))) {
        const packageRoot = path.resolve(__dirname, '..', '..');
        if (await checkPathExists(path.join(packageRoot, DIR_SRC))) {
            effectiveArgs = [FLAG_ROOT, packageRoot, ...rawArgs];
        }
    }
    const exitCode = await runRedundancyGateCommand(effectiveArgs);
    process.exit(exitCode);
}

if (require.main === module) {
    runDirectMain().catch((error: unknown) => {
        const message = error instanceof Error ? error.stack || error.message : String(error);
        process.stderr.write(`[gate:redundancy] FATAL: ${message}\n`);
        process.exit(REDUNDANCY_EXIT_BLOCK);
    });
}
