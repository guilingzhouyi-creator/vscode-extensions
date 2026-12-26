/**
 * Module: Verification Helper — Fastpath Fixture Equivalence Checker
 * File Path: scripts/lib/bench-fastpath-check.ts
 * Architecture Role: Implements the `--check` equivalence gate used by
 *     `scripts/bench-fastpath.ts` to compare `AR_FASTPATH=0` vs `AR_FASTPATH=1` scans.
 * Dependencies & Triggers: Loads `<root>/dist/api` via Node `createRequire`; invoked when
 *     `bench-fastpath` runs with `--check`.
 * Responsibilities: Execute `scan()` under ModeA and ModeB fixture configs for both
 *     `AR_FASTPATH=0` and `AR_FASTPATH=1`, normalize issues/fileMetrics, and report parity.
 * Exit Semantics & Design Rationale: Returns `true` when all fixture classes are
 *     byte-identical across fastpath modes and `false` on any divergence.
 */

import { createRequire } from 'module';
import * as path from 'path';
import type * as ApiModule from '../../dist/api';
import type * as TypesModule from '../../dist/core/types';

const loadDistModule = createRequire(__filename);

function normalizeScanReport(rawReport: ApiModule.ScanReport): string {
    const issues = rawReport.issues
        .map((item) => ({
            id: item.id,
            analyzer: item.analyzer,
            rule: item.rule,
            severity: item.severity,
            message: item.message,
            location: item.location,
            detail: item.detail,
        }))
        .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
    const fileMetrics = rawReport.fileMetrics
        .map((item) => ({ ...item }))
        .sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : 0));
    return JSON.stringify(
        {
            filesScanned: rawReport.summary.filesScanned,
            issuesTotal: rawReport.summary.issuesTotal,
            byAnalyzer: rawReport.summary.byAnalyzer,
            bySeverity: rawReport.summary.bySeverity,
            issues,
            fileMetrics,
        },
        null,
        2,
    );
}

interface ScanOnceOptions {
    scanFn: typeof ApiModule.scan;
    targetRoot: string;
    configFilePath: string;
    fastpathFlag: '0' | '1';
    parserName: TypesModule.ParserKind;
}

async function scanOnce(opts: ScanOnceOptions): Promise<string> {
    process.env.AR_FASTPATH = opts.fastpathFlag;
    const scanReport = await opts.scanFn({
        root: opts.targetRoot,
        configFile: opts.configFilePath,
        workers: 1,
        format: 'json',
        logLevel: 'silent',
        parser: opts.parserName,
    });
    return normalizeScanReport(scanReport);
}

/**
 * Compare AR_FASTPATH=0 vs AR_FASTPATH=1 outputs across ModeA and ModeB fixtures.
 *
 * Concurrency: Sequential async fixture check; mutates env flags so callers must synchronize.
 *
 * @param projectRoot - Canonical auto-refactor root with `dist/api` and `testdata/fixtures`.
 * @param useOxcLabel - Whether `--oxc` was supplied on CLI to suffix fixture labels.
 * @param parserName - Parser identifier passed to `scan()`.
 * @returns `true` when every fixture mode produces byte-identical normalized JSON.
 */
export async function checkFastpathFixtures(
    projectRoot: string,
    useOxcLabel: boolean,
    parserName: TypesModule.ParserKind,
): Promise<boolean> {
    const { scan } = loadDistModule(path.join(projectRoot, 'dist', 'api')) as typeof ApiModule;
    const fixturesDir = path.join(projectRoot, 'testdata', 'fixtures');
    const configs: ReadonlyArray<readonly [string, string]> = [
        ['ModeA', path.join(fixturesDir, 'config-mode-a.json')],
        ['ModeB', path.join(fixturesDir, 'config-mode-b.json')],
    ];
    let failedCount = 0;
    for (const [label, configPath] of configs) {
        const fullLabel = `${label}${useOxcLabel ? '-oxc' : ''}`;
        const outputOff = await scanOnce({
            scanFn: scan,
            targetRoot: fixturesDir,
            configFilePath: configPath,
            fastpathFlag: '0',
            parserName,
        });
        const outputOn = await scanOnce({
            scanFn: scan,
            targetRoot: fixturesDir,
            configFilePath: configPath,
            fastpathFlag: '1',
            parserName,
        });
        const isEquivalent = outputOff === outputOn;
        if (!isEquivalent) failedCount++;
        const issuesOff = (JSON.parse(outputOff) as { issuesTotal: number }).issuesTotal;
        const issuesOn = (JSON.parse(outputOn) as { issuesTotal: number }).issuesTotal;
        console.log(
            `${isEquivalent ? '✔ PASS' : '✖ BLOCK'}  fixtures ${fullLabel}: fast=0 issues=${issuesOff}  fast=1 issues=${issuesOn}  byteIdentical=${isEquivalent}`,
        );
    }
    console.log(
        failedCount === 0
            ? `\nfastpath-check (${parserName}): ALL FIXTURE CLASSES EQUIVALENT`
            : `\nfastpath-check (${parserName}): ${failedCount} FAILED`,
    );
    return failedCount === 0;
}
