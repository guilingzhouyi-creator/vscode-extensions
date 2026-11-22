/**
 * Module: Verification Helper — Warm-Scan Cache Equivalence Scenarios
 * File Path: scripts/lib/warm-scenarios.ts
 * Architecture Role: Drives all 9 fresh-vs-warm equivalence regression scenarios (cold start,
 *   rescan, partial edits, touch, config change, oxc parser switch, custom analyzer L2 bypass,
 *   daemon crash degrade, and Rust corpus) for `scripts/validate-warm.ts`.
 * Dependencies & Triggers: Uses Node `fs`, `path`, `./warm-corpus-templates`, and
 *   `./warm-scenario-harness`.
 * Responsibilities:
 *   1. Assert byte-identical normalized JSON between fresh scans and warm/daemon scans.
 *   2. Require `stats.daemonUsed` (true for active daemon paths, false for degrade recovery).
 * Exit Semantics & Design Rationale: Reports each verdict through `ctx.checkReporter` so all
 *   scenarios run cleanly without leaving partial state.
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import type { ScanReport } from '../../dist/core/types';
import { OVERRIDDEN_WARM_THRESHOLDS, WARM_PARTIAL_MUTATIONS } from './warm-corpus-templates';
import {
    normalizeScanReport,
    stopDaemonSafely,
    writeTsConfigFile,
    writeTsCorpus,
    type WarmScenarioContext,
} from './warm-scenario-harness';

const DAEMON_HANDSHAKE_RETRY_DELAY_MS = 100;

function reportsMatch(freshReport: ScanReport, warmReport: ScanReport): boolean {
    return (
        JSON.stringify(normalizeScanReport(freshReport)) ===
        JSON.stringify(normalizeScanReport(warmReport))
    );
}

/**
 * Verifies warm-vs-fresh report parity on the synthetic Rust corpus and stops its daemon.
 *
 * Concurrency: Async corpus check; uses a dedicated daemon/cache dir and needs synchronization.
 *
 * @param ctx - Warm scenario execution context.
 */
export async function runRustCorpusScenario(ctx: WarmScenarioContext): Promise<void> {
    const [freshReport, warmReport] = await Promise.all([
        ctx.freshScan({ root: ctx.paths.rustCorpusDir, configFile: ctx.paths.rustConfigPath }),
        ctx.scanWarmRaw({
            root: ctx.paths.rustCorpusDir,
            configFile: ctx.paths.rustConfigPath,
            format: 'json',
            logLevel: 'silent',
            daemon: 'on',
            cache: true,
            cacheDir: ctx.paths.cacheDirRust,
        }),
    ]);
    ctx.checkReporter(
        'scenario-rust-corpus',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
    stopDaemonSafely(ctx.paths.rootDir, ctx.paths.rustCorpusDir);
}

async function runColdStartScenario(ctx: WarmScenarioContext): Promise<void> {
    const freshReport = await ctx.freshScan();
    let warmReport = await ctx.warmScan();
    if (!warmReport.stats.daemonUsed) {
        await new Promise((resolve) => setTimeout(resolve, DAEMON_HANDSHAKE_RETRY_DELAY_MS));
        warmReport = await ctx.warmScan();
    }
    ctx.checkReporter(
        'scenario-cold-start-empty-cache',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `warm analyzed=${warmReport.stats.analyzed} daemonUsed=${warmReport.stats.daemonUsed}`,
    );
}

async function runImmediateRescanScenario(ctx: WarmScenarioContext): Promise<void> {
    const freshReport = await ctx.freshScan();
    const warmReport = await ctx.warmScan();
    ctx.checkReporter(
        'scenario-immediate-rescan',
        reportsMatch(freshReport, warmReport.report) &&
            warmReport.stats.daemonUsed === true &&
            warmReport.stats.cacheHit > 0,
        `cacheHit=${warmReport.stats.cacheHit}/${warmReport.stats.cacheTotal} analyzed=${warmReport.stats.analyzed}`,
    );
}

async function runPartialChangeScenario(ctx: WarmScenarioContext): Promise<void> {
    for (const [relPath, content] of WARM_PARTIAL_MUTATIONS) {
        fs.writeFileSync(path.join(ctx.paths.corpusDir, relPath), content);
    }
    const [freshReport, warmReport] = await Promise.all([ctx.freshScan(), ctx.warmScan()]);
    ctx.checkReporter(
        'scenario-partial-change',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
    writeTsCorpus(ctx.paths);
}

async function runTouchScenario(ctx: WarmScenarioContext): Promise<void> {
    const srcDir = path.join(ctx.paths.corpusDir, 'src');
    const currentTime = new Date();
    for (const fileName of fs.readdirSync(srcDir)) {
        fs.utimesSync(path.join(srcDir, fileName), currentTime, currentTime);
    }
    const [freshReport, warmReport] = await Promise.all([ctx.freshScan(), ctx.warmScan()]);
    ctx.checkReporter(
        'scenario-touch-no-content-change',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
}

async function runConfigChangeScenario(ctx: WarmScenarioContext): Promise<void> {
    writeTsConfigFile(ctx.paths, { thresholds: OVERRIDDEN_WARM_THRESHOLDS });
    const [freshReport, warmReport] = await Promise.all([ctx.freshScan(), ctx.warmScan()]);
    ctx.checkReporter(
        'scenario-config-change',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
    writeTsConfigFile(ctx.paths);
}

async function runParserSwitchScenario(ctx: WarmScenarioContext): Promise<void> {
    const [freshReport, warmReport] = await Promise.all([
        ctx.freshScan({ parser: 'oxc' }),
        ctx.warmScan({ parser: 'oxc' }),
    ]);
    ctx.checkReporter(
        'scenario-parser-switch-oxc',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
}

async function runCustomAnalyzerScenario(ctx: WarmScenarioContext): Promise<void> {
    writeTsConfigFile(ctx.paths, {
        analyzers: {
            constants: { enabled: true },
            'large-file': { enabled: true },
            complexity: { enabled: true },
            'no-console': { enabled: true },
        },
        customAnalyzers: [
            {
                name: 'no-console',
                module: path.join(ctx.paths.samplesDir, 'dist', 'analyzers', 'no-console.js'),
                enabled: true,
                signals: ['LITERAL'],
                track: 'fast',
                options: { severity: 'warning', allowed: ['error'] },
            },
        ],
    });
    const [freshReport, warmReport] = await Promise.all([ctx.freshScan(), ctx.warmScan()]);
    ctx.checkReporter(
        'scenario-custom-analyzer-l2-disabled',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === true,
        `cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
    writeTsConfigFile(ctx.paths);
}

async function runDaemonCrashDegradeScenario(ctx: WarmScenarioContext): Promise<void> {
    stopDaemonSafely(ctx.paths.rootDir, ctx.paths.corpusDir);
    const [freshReport, warmReport] = await Promise.all([
        ctx.freshScan(),
        ctx.scanWarmRaw({
            root: ctx.paths.corpusDir,
            configFile: ctx.paths.corpusConfigPath,
            format: 'json',
            logLevel: 'silent',
            daemon: 'auto',
            cache: true,
            cacheDir: ctx.paths.cacheDir,
        }),
    ]);
    ctx.checkReporter(
        'scenario-daemon-crash-degrade',
        reportsMatch(freshReport, warmReport.report) && warmReport.stats.daemonUsed === false,
        `daemonUsed=${warmReport.stats.daemonUsed} cacheHit=${warmReport.stats.cacheHit} analyzed=${warmReport.stats.analyzed}`,
    );
}

/**
 * Runs the sequential TS/JS corpus warm-equivalence scenarios in canonical order.
 *
 * Concurrency: Sequential async driver; mutates corpus fixtures and requires synchronization.
 *
 * @param ctx - Warm scenario execution context.
 */
export async function runWarmCorpusScenarios(ctx: WarmScenarioContext): Promise<void> {
    await runColdStartScenario(ctx);
    await runImmediateRescanScenario(ctx);
    await runPartialChangeScenario(ctx);
    await runTouchScenario(ctx);
    await runConfigChangeScenario(ctx);
    await runParserSwitchScenario(ctx);
    await runCustomAnalyzerScenario(ctx);
    await runDaemonCrashDegradeScenario(ctx);
}
