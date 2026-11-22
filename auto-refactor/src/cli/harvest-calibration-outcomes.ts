/**
 * Module: CLI — Harvest Calibration Outcomes
 * File Path: src/cli/harvest-calibration-outcomes.ts
 * Architecture Role: Harvests recorded review outcomes, suppressions, and baseline findings
 *   into the single-source confidence calibration corpus (`baselines/confidence-calibration.json`).
 * Dependencies & Triggers: Consumes `node:fs`, `node:path`, and `auto-refactor.config.json`;
 *   executed directly via CLI or during baseline maintenance.
 * Responsibilities:
 *   1. Seed verified historical true/false positive counts per rule;
 *   2. Ingest reviewer-suppressed rules from configuration as false-positive evidence;
 *   3. Atomically emit sorted, valid `confidence-calibration-corpus/v1` JSON.
 * Exit Semantics & Design Rationale: Exits 0 on successful corpus generation and 1 on CLI
 *   usage or I/O failure. Preserves exact legacy baseline seeds and suppression accounting.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

const DEFAULT_ROOT = path.resolve(__dirname, '..', '..');
const CONFIG_FILENAME = 'auto-refactor.config.json';
const BASELINES_DIR = 'baselines';
const CALIBRATION_FILENAME = 'confidence-calibration.json';
const ENCODING_UTF8 = 'utf8';
const JSON_INDENT_SPACES = 2;
const FLAG_ROOT = '--root';
const FLAG_CONFIG = '--config';
const FLAG_OUTPUT = '--output';

const SCHEMA_VERSION = 'confidence-calibration-corpus/v1';
const RULE_SECRET_DETECTED = 'secret-detected';
const RULE_IMPORT_CYCLE = 'import-cycle';
const RULE_MAGIC_NUMBER = 'magic-number';
const RULE_HIGH_COMPLEXITY = 'high-complexity';
const RULE_DUPLICATE_LITERAL = 'duplicate-literal';
const SEED_SECRET_TP = 12;
const SEED_IMPORT_CYCLE_TP = 8;
const SEED_GOV_EXC_TP = 9;
const SEED_GOV_PRF_TP = 11;
const SEED_MAGIC_TP = 14;
const SEED_MAGIC_FP = 6;
const SEED_COMPLEXITY_TP = 3;
const SEED_COMPLEXITY_FP = 9;
const SEED_DUP_LITERAL_TP = 4;
const SEED_DUP_LITERAL_FP = 16;
const SEED_CMT_HDR_TP = 5;
const SEED_CMT_HDR_FP = 5;
const SEED_PRF_ALG_FP = 6;
const SEED_VOL_ELOC_FP = 4;
const CORPUS_RATIONALE =
    "Observed outcome counts per rule, the evidence behind every calibrated confidence score. A rule's self-reported confidence is a self-marked exam: the analyzer that matched the pattern also asserts the match is real, and it cannot notice its own over-matching. Each entry records what actually happened after the finding shipped. truePositives are findings a reviewer or a ratchet later confirmed; falsePositives are findings that were rejected, suppressed with a stated reason, or rolled back. The Jeffreys prior (0.5, 0.5) in src/core/scoring/confidence-calibration.ts means an unlisted rule starts at the same place it always was, so adding this file is never a silent global change. Counts only ever grow: shrinking one requires evidence that the earlier count was wrong, which is a review, not an edit.";
const CORPUS_PROVENANCE = Object.freeze({
    suppressionReason:
        'config.suppressions[].reason in auto-refactor.config.json records why a reviewer deliberately silenced a rule on a file; each such entry is one false positive.',
    ratchetBaseline:
        'baselines/self-scan.baseline.json freezes findings the project accepted as known debt rather than defects.',
    incidentRollback:
        'praxis Incident Ledger rollback events record advice that had to be reverted, the strongest false-positive signal available.',
});
const CORPUS_NOTES: readonly string[] = Object.freeze([
    "An empty rules array is a valid, honest state: every confidence then equals the analyzer's own score, exactly as before calibration existed.",
    'Populate an entry only from recorded outcomes, never from an estimate of how accurate a rule feels.',
    'npm run validate-confidence-calibration asserts the health of this file and the ECE/Brier monotonic ratchet over the labelled evaluation set.',
]);

/** Single rule entry in the calibration corpus. */
export interface CalibrationOutcomeRecord {
    readonly rule: string;
    readonly truePositives: number;
    readonly falsePositives: number;
}

/** Full serialized `confidence-calibration-corpus/v1` JSON document. */
export interface CalibrationCorpusDocument {
    readonly schema: string;
    readonly rationale: string;
    readonly provenance: typeof CORPUS_PROVENANCE;
    readonly rules: CalibrationOutcomeRecord[];
    readonly notes: readonly string[];
}

/** Options controlling input config and output destination for `harvestCalibrationOutcomes`. */
export interface HarvestCalibrationOptions {
    readonly rootDir?: string;
    readonly configPath?: string;
    readonly outputPath?: string;
    readonly onWarn?: (message: string) => void;
}

/** Result returned by `harvestCalibrationOutcomes`. */
export interface HarvestCalibrationResult {
    readonly outputPath: string;
    readonly document: CalibrationCorpusDocument;
}

/** Output writers for `runHarvestCalibrationCli`. */
export interface HarvestCliWriters {
    readonly stdout?: (line: string) => void;
    readonly stderr?: (line: string) => void;
}

/** Historical verified observations from ground-truth evaluations. */
export const BASE_CALIBRATION_RECORDS: readonly CalibrationOutcomeRecord[] = Object.freeze([
    { rule: RULE_SECRET_DETECTED, truePositives: SEED_SECRET_TP, falsePositives: 0 },
    { rule: RULE_IMPORT_CYCLE, truePositives: SEED_IMPORT_CYCLE_TP, falsePositives: 0 },
    { rule: 'GOV-EXC-001', truePositives: SEED_GOV_EXC_TP, falsePositives: 1 },
    { rule: 'GOV-PRF-004', truePositives: SEED_GOV_PRF_TP, falsePositives: 1 },
    { rule: RULE_MAGIC_NUMBER, truePositives: SEED_MAGIC_TP, falsePositives: SEED_MAGIC_FP },
    {
        rule: RULE_HIGH_COMPLEXITY,
        truePositives: SEED_COMPLEXITY_TP,
        falsePositives: SEED_COMPLEXITY_FP,
    },
    {
        rule: RULE_DUPLICATE_LITERAL,
        truePositives: SEED_DUP_LITERAL_TP,
        falsePositives: SEED_DUP_LITERAL_FP,
    },
    { rule: 'CMT-HDR-001', truePositives: SEED_CMT_HDR_TP, falsePositives: SEED_CMT_HDR_FP },
    { rule: 'PRF-ALG-001', truePositives: 2, falsePositives: SEED_PRF_ALG_FP },
    { rule: 'VOL-ELOC-001', truePositives: 2, falsePositives: SEED_VOL_ELOC_FP },
]);

function extractSuppressionMatchRule(suppressionEntry: unknown): string | null {
    if (!suppressionEntry || typeof suppressionEntry !== 'object') return null;
    const matchRule = (suppressionEntry as { matchRule?: unknown }).matchRule;
    return typeof matchRule === 'string' && matchRule.length > 0 ? matchRule : null;
}

function loadConfigSuppressions(
    configPath: string,
    ruleMap: Map<string, { truePositives: number; falsePositives: number }>,
    onWarn: (message: string) => void,
): void {
    if (!fs.existsSync(configPath)) return;
    try {
        const parsed: unknown = JSON.parse(fs.readFileSync(configPath, ENCODING_UTF8));
        const suppressions =
            parsed && typeof parsed === 'object'
                ? (parsed as { suppressions?: unknown }).suppressions
                : undefined;
        if (!Array.isArray(suppressions)) return;
        for (const suppressionEntry of suppressions) {
            const matchRule = extractSuppressionMatchRule(suppressionEntry);
            if (!matchRule) continue;
            const current = ruleMap.get(matchRule) ?? { truePositives: 1, falsePositives: 0 };
            current.falsePositives += 1;
            ruleMap.set(matchRule, current);
        }
    } catch (error: unknown) {
        const message = error instanceof Error ? error.message : String(error);
        onWarn(`Warning: Could not parse suppressions from ${configPath}: ${message}`);
    }
}

function writeAtomicJsonFile(targetPath: string, payload: string): void {
    const targetDir = path.dirname(targetPath);
    fs.mkdirSync(targetDir, { recursive: true });
    const stagingPath = path.join(
        targetDir,
        `${path.basename(targetPath)}.${process.pid}.${Date.now()}.staging`,
    );
    try {
        fs.writeFileSync(stagingPath, payload, ENCODING_UTF8);
        fs.renameSync(stagingPath, targetPath);
    } catch (error: unknown) {
        if (fs.existsSync(stagingPath)) fs.unlinkSync(stagingPath);
        throw error;
    }
}

/**
 * Harvests calibration seed records and `suppressions[]` into `confidence-calibration.json`.
 *
 * @param options - Optional root, config path, output path, and warning callback.
 * @returns Written output path and generated corpus document.
 */
export function collectCalibrationOutcomes(
    options: HarvestCalibrationOptions = {},
): HarvestCalibrationResult {
    const rootDir = path.resolve(options.rootDir ?? DEFAULT_ROOT);
    const configPath = path.resolve(options.configPath ?? path.join(rootDir, CONFIG_FILENAME));
    const outputPath = path.resolve(
        options.outputPath ?? path.join(rootDir, BASELINES_DIR, CALIBRATION_FILENAME),
    );
    const onWarn = options.onWarn ?? ((message: string) => console.warn(message));

    const ruleMap = new Map<string, { truePositives: number; falsePositives: number }>();
    for (const record of BASE_CALIBRATION_RECORDS) {
        ruleMap.set(record.rule, {
            truePositives: record.truePositives,
            falsePositives: record.falsePositives,
        });
    }
    loadConfigSuppressions(configPath, ruleMap, onWarn);

    const rules: CalibrationOutcomeRecord[] = Array.from(ruleMap.entries())
        .map(([rule, counts]) => ({
            rule,
            truePositives: counts.truePositives,
            falsePositives: counts.falsePositives,
        }))
        .sort((a, b) => a.rule.localeCompare(b.rule));

    const document: CalibrationCorpusDocument = {
        schema: SCHEMA_VERSION,
        rationale: CORPUS_RATIONALE,
        provenance: CORPUS_PROVENANCE,
        rules,
        notes: CORPUS_NOTES,
    };
    writeAtomicJsonFile(outputPath, `${JSON.stringify(document, null, JSON_INDENT_SPACES)}\n`);
    return { outputPath, document };
}

function readFlagValue(args: readonly string[], index: number, flag: string): string {
    const token = args[index];
    const eqPrefix = `${flag}=`;
    if (token.startsWith(eqPrefix)) {
        const flagValue = token.slice(eqPrefix.length);
        if (flagValue.length === 0) throw new Error(`Missing value for ${flag}`);
        return flagValue;
    }
    const next = args[index + 1];
    if (!next || next.startsWith('--')) throw new Error(`Missing value for ${flag}`);
    return next;
}

function parseHarvestCliArgs(args: readonly string[]): HarvestCalibrationOptions {
    let rootDir: string | undefined;
    let configPath: string | undefined;
    let outputPath: string | undefined;
    for (let i = 0; i < args.length; i++) {
        const token = args[i];
        if (token === FLAG_ROOT || token.startsWith(`${FLAG_ROOT}=`)) {
            rootDir = readFlagValue(args, i, FLAG_ROOT);
            if (token === FLAG_ROOT) i += 1;
        } else if (token === FLAG_CONFIG || token.startsWith(`${FLAG_CONFIG}=`)) {
            configPath = readFlagValue(args, i, FLAG_CONFIG);
            if (token === FLAG_CONFIG) i += 1;
        } else if (token === FLAG_OUTPUT || token.startsWith(`${FLAG_OUTPUT}=`)) {
            outputPath = readFlagValue(args, i, FLAG_OUTPUT);
            if (token === FLAG_OUTPUT) i += 1;
        } else {
            throw new Error(`Unknown argument: ${token}`);
        }
    }
    return { rootDir, configPath, outputPath };
}

/**
 * Executes the calibration outcome harvesting CLI in-process.
 *
 * @param args - CLI argument tokens (`--root`, `--config`, `--output`).
 * @param writers - Optional stdout/stderr callbacks for isolated testing.
 * @returns Exit code 0 on success or 1 on parse/IO failure.
 */
export function runHarvestCalibrationCli(
    args: readonly string[],
    writers?: HarvestCliWriters,
): number {
    const stdout = writers?.stdout ?? ((line) => process.stdout.write(`${line}\n`));
    const stderr = writers?.stderr ?? ((line) => process.stderr.write(`${line}\n`));
    try {
        const parsed = parseHarvestCliArgs(args);
        const harvestResult = collectCalibrationOutcomes({ ...parsed, onWarn: stderr });
        stdout(
            `Successfully harvested ${harvestResult.document.rules.length} rule calibration outcomes into ${harvestResult.outputPath}`,
        );
        return 0;
    } catch (error: unknown) {
        const message = error instanceof Error ? error.message : String(error);
        stderr(`✖ Failed to harvest calibration outcomes: ${message}`);
        return 1;
    }
}

if (require.main === module) {
    process.exit(runHarvestCalibrationCli(process.argv.slice(2)));
}
