/**
 * Module: CLI — Self-Hosted Strict Comments Ratchet Gate
 * File Path: src/cli/self-gate-comments.ts
 * Architecture Role: Executes `auto-refactor self-gate comments` against the strict comments
 *   baseline and surfaces oversized exported-function JSDoc blocks when the ratchet blocks.
 * Dependencies & Triggers: Triggered by `self-gate-cmd` on `comments`; consumes `scanAndRender`
 *   from `../api` and shared utilities from `./self-gate-args`.
 * Responsibilities:
 *   1. Validate strict comment baseline presence or prepare directory on `--update`.
 *   2. Run strict `comments` analyzer via `scanAndRender`.
 *   3. Walk `src/` asynchronously to report docblocks exceeding `DOC_PROSE_WINDOW_LIMIT`.
 * Exit Semantics & Design Rationale: Strictly async I/O; returns 0 on pass, 1 on block, or 2
 *   when the baseline file is missing without `--update`.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { scanAndRender } from '../api';
import { SEVERITY_WARNING } from '../core/types';
import {
    BASELINE_GROUPED,
    DIR_BASELINES,
    DOC_PROSE_WINDOW_LIMIT,
    ENCODING_UTF8,
    EXIT_PASS,
    EXIT_USAGE_ERROR,
    findOversizedBlocksInContent,
    LOG_LEVEL_WARN,
    MAX_PREVIEW_ISSUES,
    checkPathExists,
    type ParsedSelfGateArgs,
} from './self-gate-args';

const COMMENTS_BASELINE_FILENAME = 'comments.strict.baseline.json';
const COMMENTS_INCLUDE_GLOBS = ['src/**/*.ts', 'scripts/**/*.ts'];
const IGNORED_SRC_DIRS_RE = /node_modules|dist|\.auto-refactor-cache|reports/;

async function collectTsFiles(dir: string, acc: string[] = []): Promise<string[]> {
    let entries: fs.Dirent[];
    try {
        entries = await fs.promises.readdir(dir, { withFileTypes: true });
    } catch {
        return acc;
    }
    for (const entry of entries) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            if (!IGNORED_SRC_DIRS_RE.test(full)) {
                await collectTsFiles(full, acc);
            }
            continue;
        }
        if (full.endsWith('.ts')) acc.push(full);
    }
    return acc;
}

async function collectOversizedBlockDiagnostics(root: string): Promise<string[]> {
    const files = await collectTsFiles(path.join(root, 'src'));
    const findings: string[] = [];
    for (const full of files) {
        try {
            const content = await fs.promises.readFile(full, ENCODING_UTF8);
            findings.push(...findOversizedBlocksInContent(content, path.relative(root, full)));
        } catch {
            /* ignored: unreadable file */
        }
    }
    return findings;
}

async function reportOversizedDiagnostics(root: string): Promise<void> {
    const oversized = await collectOversizedBlockDiagnostics(root);
    if (oversized.length === 0) return;
    process.stdout.write(
        `[gate:comments] ${oversized.length} doc block(s) exceed the ` +
            `${DOC_PROSE_WINDOW_LIMIT}-line window the analyzer reads:\n`,
    );
    for (const finding of oversized.slice(0, MAX_PREVIEW_ISSUES)) {
        process.stdout.write(`  ${finding}\n`);
    }
}

/**
 * Executes the strict comments ratchet gate in-process and reports oversized docblock hints.
 *
 * Concurrency: Reentrant async gate runner; isolated per invocation root and baseline path.
 *
 * @param options - Parsed CLI arguments for `self-gate comments`.
 * @returns Exit code 0 (pass), 1 (block), or 2 (missing baseline).
 */
export async function runCommentsRatchetGate(options: ParsedSelfGateArgs): Promise<number> {
    const { update, forceExpand, root } = options;
    const baselinePath = path.join(root, DIR_BASELINES, COMMENTS_BASELINE_FILENAME);

    if (!update && !(await checkPathExists(baselinePath))) {
        process.stderr.write(
            `[gate:comments] baseline missing: ${path.relative(root, baselinePath)}\n` +
                '[gate:comments] run "auto-refactor self-gate comments --update" ' +
                'to freeze the current state first\n',
        );
        return EXIT_USAGE_ERROR;
    }

    if (update) {
        await fs.promises.mkdir(path.dirname(baselinePath), { recursive: true });
    }

    const code = await scanAndRender({
        root,
        include: COMMENTS_INCLUDE_GLOBS,
        analyzers: ['comments'],
        commentLevel: 'strict',
        format: 'text',
        baseline: baselinePath,
        baselineGranularity: BASELINE_GROUPED,
        failOnSeverity: SEVERITY_WARNING,
        cache: false,
        daemon: 'off',
        logLevel: LOG_LEVEL_WARN,
        ...(update
            ? {
                  updateBaseline: baselinePath,
                  forceBaselineExpand: forceExpand,
              }
            : {}),
    });

    if (code !== EXIT_PASS && !update) {
        await reportOversizedDiagnostics(root);
    }

    process.stdout.write(
        `[gate:comments] ${update ? 'baseline updated' : 'strict ratchet'} → ` +
            `${code === EXIT_PASS ? '✔ PASS' : '✖ BLOCK'}\n`,
    );
    return code;
}
