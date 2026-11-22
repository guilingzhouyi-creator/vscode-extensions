#!/usr/bin/env node
/**
 * Module: Sample — Programmatic Scan
 * File Path: samples/run-from-script.ts
 * Architecture Role: Demonstrates invoking the built library from an independent script.
 * Dependencies & Triggers: Node.js, compiled Auto API, and sample configuration.
 * Responsibilities: Scan the sample files and print the structured report summary.
 * Exit Semantics & Design Rationale: Exit 1 for findings at error severity and 2 on failure.
 */
import { join } from 'node:path';
import type { scan as Scan } from '../dist/api.js';

const sampleRoot = join(__dirname, '..');
const { scan } = require(join(sampleRoot, '..', 'dist', 'api.js')) as { scan: typeof Scan };

async function main(): Promise<number> {
    const report = await scan({
        root: sampleRoot,
        configFile: join(sampleRoot, 'auto-refactor.config.json'),
        format: 'json',
        concurrency: 4,
        logLevel: 'warn',
    });

    console.log('tool            :', report.tool, report.version);
    console.log('files scanned   :', report.summary.filesScanned);
    console.log('issues total    :', report.summary.issuesTotal);
    console.log('by severity     :', JSON.stringify(report.summary.bySeverity));
    console.log('by analyzer     :', JSON.stringify(report.summary.byAnalyzer));
    console.log('duration (ms)   :', report.summary.durationMs);
    if (report.summary.bySeverity.error > 0) {
        console.error('CI GATE: error-severity issues found -> non-zero exit');
        return 1;
    }
    console.log('CI GATE: passed');
    return 0;
}

void main()
    .then((code) => {
        process.exitCode = code;
    })
    .catch((error: unknown) => {
        console.error('script failed:', error);
        process.exitCode = 2;
    });
