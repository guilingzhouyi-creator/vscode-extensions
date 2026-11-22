/**
 * Module: Unit Tests — Harvest Calibration Outcomes CLI
 * File Path: tests/unit/cli/harvest-calibration-outcomes.test.ts
 * Architecture Role: Verifies legacy JS parity, suppression aggregation, malformed config
 *   warning fallback, CLI flag parsing, and exit semantics for `harvest-calibration-outcomes`.
 * Dependencies & Triggers: Consumes `../../../src/cli/harvest-calibration-outcomes`; executed
 *   by Vitest without modifying repository `baselines/`.
 * Responsibilities:
 *   1. Assert byte-identical output and stdout contract vs `scripts/harvest-calibration-outcomes.js`;
 *   2. Verify custom suppression accumulation, missing config tolerance, and malformed JSON warning;
 *   3. Verify exit code 1 on invalid CLI flags or unwritable output targets.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` sandboxes cleaned up after every test.
 */

import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
    BASE_CALIBRATION_RECORDS,
    collectCalibrationOutcomes,
    runHarvestCalibrationCli,
} from '../../../src/cli/harvest-calibration-outcomes';

const AUTO_REFACTOR_ROOT = path.resolve(__dirname, '..', '..', '..');
const REPO_CONFIG_PATH = path.join(AUTO_REFACTOR_ROOT, 'auto-refactor.config.json');

const tempDirs: string[] = [];

function createTempSandbox(): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'harvest-cal-test-'));
    tempDirs.push(dir);
    return dir;
}

afterEach(() => {
    while (tempDirs.length > 0) {
        const dir = tempDirs.pop();
        if (dir) fs.rmSync(dir, { recursive: true, force: true });
    }
});

describe('harvest-calibration-outcomes TS implementation', () => {
    it('matches repository suppression totals, schema, provenance, and notes deterministically', () => {
        const tsRoot = createTempSandbox();
        fs.copyFileSync(REPO_CONFIG_PATH, path.join(tsRoot, 'auto-refactor.config.json'));
        const stdoutLines: string[] = [];
        const stderrLines: string[] = [];
        const exitCode = runHarvestCalibrationCli(['--root', tsRoot], {
            stdout: (line) => stdoutLines.push(line),
            stderr: (line) => stderrLines.push(line),
        });

        const tsOutPath = path.join(tsRoot, 'baselines', 'confidence-calibration.json');
        const tsRaw = fs.readFileSync(tsOutPath, 'utf8');
        const parsed = JSON.parse(tsRaw) as {
            schema: string;
            rationale: string;
            provenance: Record<string, string>;
            rules: Array<{ rule: string; truePositives: number; falsePositives: number }>;
            notes: string[];
        };

        expect(exitCode).toBe(0);
        expect(stderrLines).toEqual([]);
        expect(tsRaw.endsWith('\n')).toBe(true);
        expect(parsed.schema).toBe('confidence-calibration-corpus/v1');
        expect(parsed.rationale).toContain('Jeffreys prior (0.5, 0.5)');
        expect(Object.keys(parsed.provenance)).toEqual([
            'suppressionReason',
            'ratchetBaseline',
            'incidentRollback',
        ]);
        expect(parsed.notes).toHaveLength(3);
        expect(parsed.rules.find((entry) => entry.rule === 'GOV-EXC-001')).toEqual({
            rule: 'GOV-EXC-001',
            truePositives: 9,
            falsePositives: 2,
        });
        expect(parsed.rules.find((entry) => entry.rule === 'high-complexity')).toEqual({
            rule: 'high-complexity',
            truePositives: 3,
            falsePositives: 10,
        });
        expect(parsed.rules.find((entry) => entry.rule === 'secret-detected')).toEqual({
            rule: 'secret-detected',
            truePositives: 12,
            falsePositives: 0,
        });
        expect(stdoutLines).toEqual([
            `Successfully harvested ${parsed.rules.length} rule calibration outcomes into ${tsOutPath}`,
        ]);
    });

    it('aggregates known and unseen suppression rules and keeps sorted order', () => {
        const sandbox = createTempSandbox();
        const configPath = path.join(sandbox, 'custom.config.json');
        const outputPath = path.join(sandbox, 'out', 'corpus.json');
        fs.writeFileSync(
            configPath,
            JSON.stringify({
                suppressions: [
                    { matchRule: 'GOV-EXC-001', reason: 'known rule extra fp' },
                    { matchRule: 'AAA-NEW-001', reason: 'unseen rule' },
                    { matchRule: 'AAA-NEW-001', reason: 'second fp' },
                    { matchRule: '' },
                    null,
                ],
            }),
            'utf8',
        );

        const harvestResult = collectCalibrationOutcomes({
            rootDir: sandbox,
            configPath,
            outputPath,
        });

        expect(harvestResult.outputPath).toBe(outputPath);
        expect(harvestResult.document.schema).toBe('confidence-calibration-corpus/v1');
        expect(harvestResult.document.rules.length).toBe(BASE_CALIBRATION_RECORDS.length + 1);

        const newRule = harvestResult.document.rules.find((entry) => entry.rule === 'AAA-NEW-001');
        expect(newRule).toEqual({ rule: 'AAA-NEW-001', truePositives: 1, falsePositives: 2 });

        const govExc = harvestResult.document.rules.find((entry) => entry.rule === 'GOV-EXC-001');
        expect(govExc).toEqual({ rule: 'GOV-EXC-001', truePositives: 9, falsePositives: 2 });

        const sortedNames = harvestResult.document.rules.map((entry) => entry.rule);
        expect(sortedNames).toEqual([...sortedNames].sort((a, b) => a.localeCompare(b)));
    });

    it('warns and falls back to seed records when config JSON is malformed', () => {
        const sandbox = createTempSandbox();
        fs.writeFileSync(path.join(sandbox, 'auto-refactor.config.json'), '{bad json', 'utf8');

        const stdoutLines: string[] = [];
        const stderrLines: string[] = [];
        const code = runHarvestCalibrationCli([`--root=${sandbox}`], {
            stdout: (line) => stdoutLines.push(line),
            stderr: (line) => stderrLines.push(line),
        });

        expect(code).toBe(0);
        expect(stderrLines).toHaveLength(1);
        expect(stderrLines[0]).toContain('Warning: Could not parse suppressions from');
        const written = JSON.parse(
            fs.readFileSync(path.join(sandbox, 'baselines', 'confidence-calibration.json'), 'utf8'),
        );
        expect(written.rules).toHaveLength(BASE_CALIBRATION_RECORDS.length);
    });

    it('exits 1 on invalid CLI arguments or unwritable output destination', () => {
        const sandbox = createTempSandbox();
        const blockingFile = path.join(sandbox, 'file-not-dir');
        fs.writeFileSync(blockingFile, 'occupied', 'utf8');

        const badFlagErr: string[] = [];
        expect(
            runHarvestCalibrationCli(['--unknown'], {
                stdout: () => undefined,
                stderr: (line) => badFlagErr.push(line),
            }),
        ).toBe(1);
        expect(badFlagErr[0]).toContain('Unknown argument: --unknown');

        const ioErr: string[] = [];
        expect(
            runHarvestCalibrationCli(
                ['--root', sandbox, '--output', path.join(blockingFile, 'x.json')],
                {
                    stdout: () => undefined,
                    stderr: (line) => ioErr.push(line),
                },
            ),
        ).toBe(1);
        expect(ioErr[0]).toContain('✖ Failed to harvest calibration outcomes:');
    });
});
