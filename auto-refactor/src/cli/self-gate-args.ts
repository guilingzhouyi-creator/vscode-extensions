/**
 * Module: CLI — Self-Gate Argument Parsing, Shared Constants & Baseline/Docblock Utilities
 * File Path: src/cli/self-gate-args.ts
 * Architecture Role: Shared argument parser, constants, exit-code evaluator, and diagnostic
 *   helpers consumed by `self-gate-cmd`, `self-gate-comments`, and slice helpers.
 * Dependencies & Triggers: Consumes `node:fs`, `node:path`, and core severity types; consumed by
 *   all `self-gate-*` modules and unit tests.
 * Responsibilities:
 *   1. Parse `self-gate` subcommand and CLI flags into `ParsedSelfGateArgs`.
 *   2. Provide shared exit codes, severity weight maps, baseline counting, and `checkPathExists`.
 *   3. Detect exported function JSDoc blocks exceeding the 8-line prose analyzer window.
 * Exit Semantics & Design Rationale: Pure parsing/helpers plus async `checkPathExists`.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import { SEVERITY_ERROR, SEVERITY_INFO, SEVERITY_WARNING, type ScanReport } from '../core/types';

/** Valid subcommands accepted by `auto-refactor self-gate`. */
export type SelfGateSubcommand = 'self' | 'comments' | 'slice';

/** Parsed argument payload for `runSelfGateCommand`. */
export interface ParsedSelfGateArgs {
    readonly subcommand: string;
    readonly severity: string;
    readonly update: boolean;
    readonly forceExpand: boolean;
    readonly smoke: boolean;
    readonly noTurnoverCheck: boolean;
    readonly explicitFiles: string[] | null;
    readonly root: string;
    readonly errorMessage?: string;
}

/** Shape accepted by `countBaselineIssues`. */
export interface BaselineCountShape {
    readonly groups?: ReadonlyArray<{ readonly count?: number }>;
    readonly issues?: readonly unknown[];
}

/** Exit code returned when a gate passes or cleanly bypasses. */
export const EXIT_PASS = 0;

/** Exit code returned when a gate blocks on findings or admission violation. */
export const EXIT_BLOCK = 1;

/** Exit code returned on invalid CLI usage or missing preconditions. */
export const EXIT_USAGE_ERROR = 2;

/** Directory name holding frozen ratchet baseline JSON files. */
export const DIR_BASELINES = 'baselines';

/** Grouped baseline granularity mode used by self-hosted ratchet gates. */
export const BASELINE_GROUPED = 'grouped';

/** Default scanner log level for in-process self-gate invocations. */
export const LOG_LEVEL_WARN = 'warn';

/** UTF-8 encoding identifier for async filesystem and git I/O. */
export const ENCODING_UTF8 = 'utf8';

/** Maximum new blocking findings printed per gate summary. */
export const MAX_PREVIEW_ISSUES = 10;

/** Default numeric severity weight when severity lookup falls back. */
export const DEFAULT_SEVERITY_WEIGHT = 2;

/** Maximum prose lines visible to CMT-CON-001 inside a function JSDoc block. */
export const DOC_PROSE_WINDOW_LIMIT = 8;

/** Cross-platform newline splitter for source text and git stdout. */
export const LINE_SPLIT_RE = /\r?\n/;

const EXPORTED_FUNCTION_RE = /^\s*export (async )?function/;

/** Ordered numeric weight table mapping severity names to blocking thresholds. */
export const SEVERITY_WEIGHT_MAP: Readonly<Record<string, number>> = Object.freeze({
    [SEVERITY_INFO]: 0,
    [SEVERITY_WARNING]: 1,
    [SEVERITY_ERROR]: 2,
});

type MutableSelfGateState = { -readonly [K in keyof ParsedSelfGateArgs]: ParsedSelfGateArgs[K] };
type BoolFlagKey = 'update' | 'forceExpand' | 'smoke' | 'noTurnoverCheck';

const BOOLEAN_FLAGS: Readonly<Record<string, BoolFlagKey>> = {
    '--update': 'update',
    '--force-expand': 'forceExpand',
    '--smoke': 'smoke',
    '--no-turnover-check': 'noTurnoverCheck',
};

const VALUE_FLAG_HANDLERS: Readonly<
    Record<string, (state: MutableSelfGateState, flagValue: string | undefined) => void>
> = {
    '--severity': (state, flagValue) => {
        state.severity = flagValue ?? '';
    },
    '--root': (state, flagValue) => {
        if (!flagValue) {
            state.errorMessage = 'missing value for --root';
            return;
        }
        state.root = path.resolve(flagValue);
    },
    '--files': (state, flagValue) => {
        if (!flagValue) {
            state.errorMessage = 'missing value for --files';
            return;
        }
        const parsed = flagValue.split(',').filter(Boolean);
        state.explicitFiles = state.explicitFiles ? [...state.explicitFiles, ...parsed] : parsed;
    },
};

function applySelfGateToken(
    state: MutableSelfGateState,
    args: readonly string[],
    index: number,
): number {
    const rawToken = args[index];
    if (!rawToken.startsWith('--')) {
        if (!state.subcommand) {
            state.subcommand = rawToken;
        } else if (state.subcommand === 'slice') {
            state.explicitFiles ??= [];
            state.explicitFiles.push(rawToken);
        }
        return index;
    }

    const eqIndex = rawToken.indexOf('=');
    const flagName = eqIndex === -1 ? rawToken : rawToken.slice(0, eqIndex);
    const boolKey = BOOLEAN_FLAGS[flagName];
    if (boolKey) {
        state[boolKey] = true;
        return index;
    }

    const valueHandler = VALUE_FLAG_HANDLERS[flagName];
    if (!valueHandler) return index;
    if (eqIndex !== -1) {
        valueHandler(state, rawToken.slice(eqIndex + 1));
        return index;
    }
    const nextToken = args[index + 1];
    if (!nextToken || nextToken.startsWith('--')) {
        valueHandler(state, undefined);
        return index;
    }
    valueHandler(state, nextToken);
    return index + 1;
}

/**
 * Parses CLI argument tokens for `auto-refactor self-gate`.
 *
 * @param args - Argument tokens after `self-gate`.
 * @returns Structured options and validation status.
 */
export function parseSelfGateArgs(args: readonly string[]): ParsedSelfGateArgs {
    const state: MutableSelfGateState = {
        subcommand: '',
        severity: SEVERITY_ERROR,
        update: false,
        forceExpand: false,
        smoke: false,
        noTurnoverCheck: false,
        explicitFiles: null,
        root: process.cwd(),
    };
    for (let index = 0; index < args.length; index++) {
        index = applySelfGateToken(state, args, index);
    }
    return state;
}

/**
 * Counts total recorded issues from a baseline JSON string or parsed baseline payload.
 *
 * @param rawJsonOrPayload - Raw baseline JSON text or parsed object.
 * @returns Total issue count across groups or flat issue list (0 if unreadable/empty).
 */
export function countBaselineIssues(rawJsonOrPayload: string | BaselineCountShape): number {
    try {
        const payload =
            typeof rawJsonOrPayload === 'string'
                ? (JSON.parse(rawJsonOrPayload) as BaselineCountShape)
                : rawJsonOrPayload;
        if (!payload || typeof payload !== 'object') return 0;
        if (Array.isArray(payload.groups)) {
            return payload.groups.reduce((acc, group) => acc + (group.count || 0), 0);
        }
        if (Array.isArray(payload.issues)) return payload.issues.length;
    } catch {
        return 0;
    }
    return 0;
}

/**
 * Checks asynchronously whether `targetPath` is accessible on disk.
 *
 * Concurrency: Reentrant async probe with no shared mutable state.
 *
 * @param targetPath - Filesystem path to probe.
 * @returns True if accessible, false otherwise.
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
 * Evaluates scan report findings against target severity to determine ratchet gate exit code.
 *
 * @param report - Completed scan report.
 * @param severity - Minimum blocking severity name.
 * @returns Exit code 0 (pass) or 1 (block).
 */
export function computeRatchetExitCode(report: ScanReport, severity: string): number {
    const targetWeight = SEVERITY_WEIGHT_MAP[severity] ?? DEFAULT_SEVERITY_WEIGHT;
    const ratchetUsed = report.summary.ratchetBaselineUsed === true;
    for (const issue of report.issues) {
        if (issue.suppression || (ratchetUsed && issue.isNew !== true)) continue;
        if ((SEVERITY_WEIGHT_MAP[issue.severity] ?? 1) >= targetWeight) return EXIT_BLOCK;
    }
    return EXIT_PASS;
}

function countProseLines(lines: readonly string[], open: number, close: number): number {
    let prose = 0;
    for (let cursor = open; cursor < close; cursor += 1) {
        const body = lines[cursor].trim();
        if (!body.startsWith('@') && body !== '/**' && body !== '*') prose += 1;
    }
    return prose;
}

/**
 * Finds docblocks preceding exported functions in `content` that overflow the analyzer window.
 *
 * @param content - TypeScript file source text.
 * @param displayPath - Relative or display path used in output diagnostics.
 * @returns Finding strings for blocks exceeding the prose line window limit.
 */
export function findOversizedBlocksInContent(content: string, displayPath: string): string[] {
    const findings: string[] = [];
    const lines = content.split(LINE_SPLIT_RE);
    for (let index = 0; index < lines.length; index += 1) {
        if (!EXPORTED_FUNCTION_RE.test(lines[index])) continue;
        let close = index - 1;
        while (close >= 0 && lines[close].trim() !== '*/') close -= 1;
        if (close < 0) continue;
        let open = close;
        while (open >= 0 && !lines[open].trim().startsWith('/**')) open -= 1;
        if (open < 0) continue;
        const prose = countProseLines(lines, open, close);
        if (prose > DOC_PROSE_WINDOW_LIMIT) {
            findings.push(`${displayPath}:${open + 1} (${prose} prose lines)`);
        }
    }
    return findings;
}
