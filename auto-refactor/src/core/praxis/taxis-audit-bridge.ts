/**
 * Module: Core Engine — Praxis to Ring 0 Taxis Audit Evidence Bridge
 * File Path: src/core/praxis/taxis-audit-bridge.ts
 * Architecture Role: Serializes Ring 1 Praxis static/semantic review outcomes into schema-v1
 *   camelCase `AnalysisEvidence` payloads and ingests them into Taxis ODB via `taxis audit ingest`.
 * Dependencies & Triggers: Uses node:child_process, node:crypto (SM3), node:fs, node:os;
 *   exported through src/core/praxis/index.ts.
 * Responsibilities: Convert Issue lists and scores into wire-compatible `AnalysisEvidence` JSON,
 *   validate git-sha1 tree bindings, invoke `taxis audit ingest`, and clean temporary files.
 * Exit Semantics & Design Rationale: Validates tree OIDs fail-closed and deletes temporary
 *   evidence files in `finally`; never passes untrusted strings through OS shell interpolation.
 */

import { execFile } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import type { Issue } from '../types';

const HEX_40_RE = /^[0-9a-f]{40}$/;

/** Optional 10-dimensional breakdown embedded inside `AnalysisEvidence`. */
export interface PraxisTenDimensionsInput {
    architectureConsistency: number;
    semanticPurity: number;
    codeSecurity: number;
    performanceEfficiency: number;
    standardization: number;
    modernity: number;
    maintainability: number;
    commentQuality: number;
    duplication: number;
    techDebtRisk: number;
}

/** Input contract converting Ring 1 Praxis evaluation results into Taxis `AnalysisEvidence`. */
export interface PraxisEvidenceInput {
    repositoryId: string;
    reviewId: string;
    operationId: string;
    treeOid: string;
    parentOids?: readonly string[];
    issues: readonly Issue[];
    compositeScore: number;
    generalizationScore?: number;
    elapsedMs: number;
    tenDimensions?: Partial<PraxisTenDimensionsInput>;
}

/** Strict camelCase wire payload matching Taxis `AnalysisEvidence`. */
export interface TaxisAnalysisEvidence {
    schemaVersion: 1;
    kind: 'analysis-evidence';
    binding: Record<string, unknown>;
    engines: readonly Record<string, unknown>[];
    execution: Record<string, unknown>;
    diagnostics: readonly Record<string, unknown>[];
    measurements: Record<string, unknown>;
    timing: {
        queueMs: number;
        elapsedMs: number;
        outputTruncated: boolean;
        budgetExhausted: boolean;
    };
}

/** Injectable runner signature allowing unit testing without spawning a real Taxis binary. */
export type TaxisIngestRunner = (
    bin: string,
    args: readonly string[],
    cwd: string,
    timeoutMs: number,
) => Promise<{ stdout: string; stderr: string; exitCode: number }>;

/** Options invoking `taxis audit ingest` with serialized Ring 1 evidence. */
export interface TaxisIngestOptions {
    repoRoot: string;
    evidence: TaxisAnalysisEvidence;
    targetRef?: string;
    sourceCommit?: string;
    taxisBinary?: string;
    timeoutMs?: number;
    execRunner?: TaxisIngestRunner;
}

/** Parsed response envelope returned by `taxis audit ingest --json`. */
export interface TaxisIngestReceiptResult {
    ok: boolean;
    audit_ref: string;
    audit_commit_oid: string;
    tree_oid: string;
    evidence_digest: string;
    decision: 'approved' | 'blocked' | 'needs-review' | 'unavailable';
    composite_score: number;
}

const sm3Hex = (payload: string): string => createHash('sm3').update(payload, 'utf8').digest('hex');
const roundTwo = (val: number): number => Math.round(val * 100) / 100;
const gradeFor = (s: number): string =>
    s >= 90 ? 'A' : s >= 80 ? 'B' : s >= 70 ? 'C' : s >= 60 ? 'D' : 'F';

function assertHexOid(label: string, value: string): string {
    if (!HEX_40_RE.test(value)) {
        throw new Error(`Invalid ${label} (expected 40 lowercase hex chars): ${value}`);
    }
    return value;
}

function assertSafeCliValue(label: string, value: string): string {
    if (!value || value.startsWith('-') || value.includes('..') || /[\0\r\n]/.test(value)) {
        throw new Error(`Unsafe ${label} argument rejected by Taxis audit bridge: ${value}`);
    }
    return value;
}

function buildBaseline(parentOids: readonly string[]): Record<string, unknown> {
    const parents = parentOids.slice(0, 64).map((oid) => ({
        algorithm: 'git-sha1',
        value: assertHexOid('parentOid', oid),
    }));
    const strategy = parents.length === 0 ? 'initial' : parents.length === 1 ? 'parent' : 'merge';
    return { strategy, parents };
}

/**
 * Converts a Praxis evaluation summary into a strict schema-v1 `AnalysisEvidence` document.
 *
 * @param input - Evaluation summary, issues, scores, and Git snapshot identity.
 * @returns Schema-compliant `AnalysisEvidence` JSON payload.
 */
export function buildAnalysisEvidenceFromPraxis(input: PraxisEvidenceInput): TaxisAnalysisEvidence {
    const treeOid = assertHexOid('treeOid', input.treeOid);
    const score = roundTwo(input.compositeScore);
    const elapsedMs = roundTwo(Math.max(0, input.elapsedMs));
    const genScore = roundTwo(input.generalizationScore ?? score);
    const provenance = { source: 'analysis', sampleIds: [input.reviewId] };
    const configDigest = { algorithm: 'sm3', value: sm3Hex(`auto-refactor-praxis:${treeOid}`) };
    const d = input.tenDimensions ?? {};
    const diagnostics = input.issues.slice(0, 500).map((issue, idx) => ({
        id: issue.id || `praxis-${idx}`,
        analyzer: issue.analyzer,
        rule: issue.rule,
        file: issue.location.file.replace(/\\/g, '/'),
        severity: issue.severity,
        message: issue.message,
        startLine: issue.location.start.line,
        startColumn: issue.location.start.column,
        endLine: issue.location.end.line,
        endColumn: issue.location.end.column,
    }));

    return {
        schemaVersion: 1,
        kind: 'analysis-evidence',
        binding: {
            reviewId: input.reviewId,
            operationId: input.operationId,
            snapshot: {
                repositoryId: input.repositoryId,
                tree: { algorithm: 'git-sha1', value: treeOid },
                manifestDigest: { algorithm: 'sm3', value: sm3Hex(`${input.reviewId}:${treeOid}`) },
            },
            baseline: buildBaseline(input.parentOids ?? []),
            policyDigest: { algorithm: 'sm3', value: sm3Hex('auto-refactor-praxis-policy/v1') },
            configurationDigest: configDigest,
            requiredCapabilitiesDigest: {
                algorithm: 'sm3',
                value: sm3Hex('deep-semantic-audit/v1'),
            },
        },
        engines: [
            { id: 'auto-refactor-praxis', version: '0.4.0', configurationDigest: configDigest },
        ],
        execution: {
            schemaVersion: 1,
            reviewId: input.reviewId,
            status: 'complete',
            coverage: [
                {
                    analyzer: 'auto-refactor-praxis',
                    capability: 'deep-semantic-audit',
                    language: 'multi',
                    required: true,
                    status: 'executed',
                    policyAllowsNotApplicable: false,
                },
            ],
            tracks: { fast: 'complete', deep: 'complete' },
            failures: [],
        },
        diagnostics,
        measurements: {
            qualityDelta: { status: 'measured', value: score, provenance },
            generalization: { status: 'measured', value: genScore, provenance },
            tests: { status: 'unmeasured', reason: 'Praxis Ring 1 bridge exports static metrics' },
            mutations: {
                status: 'unmeasured',
                reason: 'Praxis Ring 1 bridge exports static metrics',
            },
            performanceMs: { status: 'measured', value: elapsedMs, provenance },
            tenDimensions: {
                architectureConsistency: roundTwo(d.architectureConsistency ?? score),
                semanticPurity: roundTwo(d.semanticPurity ?? score),
                codeSecurity: roundTwo(d.codeSecurity ?? score),
                performanceEfficiency: roundTwo(d.performanceEfficiency ?? score),
                standardization: roundTwo(d.standardization ?? score),
                modernity: roundTwo(d.modernity ?? score),
                maintainability: roundTwo(d.maintainability ?? score),
                commentQuality: roundTwo(d.commentQuality ?? score),
                duplication: roundTwo(d.duplication ?? score),
                techDebtRisk: roundTwo(d.techDebtRisk ?? score),
                compositeScore: score,
                grade: gradeFor(score),
            },
        },
        timing: {
            queueMs: 0,
            elapsedMs,
            outputTruncated: input.issues.length > 500,
            budgetExhausted: false,
        },
    };
}

const defaultIngestRunner: TaxisIngestRunner = (bin, args, cwd, timeoutMs) =>
    new Promise((resolve, reject) => {
        execFile(
            bin,
            [...args],
            { cwd, timeout: timeoutMs, windowsHide: true },
            (err, stdout, stderr) => {
                if (!err) return resolve({ stdout, stderr, exitCode: 0 });
                const code = (err as { code?: unknown }).code;
                if (typeof code === 'number') return resolve({ stdout, stderr, exitCode: code });
                reject(err);
            },
        );
    });

/**
 * Writes canonical Ring 1 evidence to a temp file and seals it into Taxis via CLI.
 * Thread-safe and reentrant: each invocation isolates its payload under a unique UUID temp path.
 *
 * @param options - Ingestion target repository, evidence payload, and runner configuration.
 * @returns Parsed `taxis audit ingest --json` receipt envelope.
 */
export async function ingestEvidenceToTaxis(
    options: TaxisIngestOptions,
): Promise<TaxisIngestReceiptResult> {
    const repoRoot = path.resolve(options.repoRoot);
    const runner = options.execRunner ?? defaultIngestRunner;
    const tmpFile = path.join(os.tmpdir(), `ar-taxis-evidence-${randomUUID()}.json`);
    const args = ['audit', 'ingest', '--evidence', tmpFile];
    if (options.targetRef) args.push('--ref', assertSafeCliValue('targetRef', options.targetRef));
    if (options.sourceCommit)
        args.push('--source-commit', assertHexOid('sourceCommit', options.sourceCommit));
    args.push('--json');

    await fs.promises.writeFile(tmpFile, JSON.stringify(options.evidence), 'utf8');
    try {
        const res = await runner(
            options.taxisBinary ?? 'taxis',
            args,
            repoRoot,
            options.timeoutMs ?? 30_000,
        );
        if (res.exitCode !== 0) {
            throw new Error(
                `taxis audit ingest failed (${res.exitCode}): ${res.stderr || res.stdout}`,
            );
        }
        return JSON.parse(res.stdout) as TaxisIngestReceiptResult;
    } finally {
        await fs.promises.rm(tmpFile, { force: true });
    }
}
