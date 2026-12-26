// @wt-script build/compile
// @purpose L0 门禁：tsc 全量编译零错误，诊断结构化为 Finding（含文件/行号/证据）
// @origin native
// @usage node dist/build/compile.js [--json] [--root <dir>]
// @exit 0=PASS 1=编译错误 2=配置/环境错误

import path from 'node:path';
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { parseArgs, helpFromHeader } from '../common/cli.js';
import { createLogger } from '../common/logger.js';
import { ROOT, toRel } from '../common/paths.js';
import { run } from '../common/proc.js';
import { finding, envelope, printEnvelope, STATUS } from '../common/result.js';

const args = parseArgs(process.argv.slice(2));
if (args.help) { await helpFromHeader(import.meta.url); process.exit(0); }
const log = createLogger({ quiet: args.json });
const root = args.root ? path.resolve(args.root) : ROOT;

const started = Date.now();
let tscBin: string;
try {
    const require = createRequire(import.meta.url);
    tscBin = require.resolve('typescript/bin/tsc');
} catch (err) {
    printEnvelope(envelope({
        checker: 'L0-COMPILE', status: STATUS.CONFIG_ERROR, durationMs: Date.now() - started,
        notes: [`找不到 typescript：${(err as Error).message}`],
    }));
    process.exit(2);
}

const projects = ['tsconfig.json'];
const testTsConfig = path.join(root, 'test', 'tsconfig.json');
if (existsSync(testTsConfig)) projects.push('test/tsconfig.json');

const results = [];
for (const proj of projects) {
    const res = await run([process.execPath, tscBin, '-p', path.join(root, proj)], {
        cwd: root,
        timeoutMs: 180000,
    });
    results.push(res);
}

const findings = [];
// 解析 tsc 诊断：`src/foo.ts(12,3): error TS2304: Cannot find name 'x'.`
for (const res of results) {
    for (const m of res.stdout.matchAll(/^(.+?)\((\d+),(\d+)\):\s+(error|warning)\s+(TS\d+):\s+(.+)$/gm)) {
        findings.push(finding({
            ruleId: 'L0-COMPILE',
            severity: m[4] === 'error' ? 'error' : 'warning',
            file: toRel(path.resolve(root, m[1])),
            line: Number(m[2]),
            column: Number(m[3]),
            message: `${m[5]}: ${m[6]}`,
            evidence: m[0],
            source: 'build',
        }));
    }
}

const timedOut = results.some((r) => r.timedOut);
const configError = results.some((r) => !r.timedOut && r.code === null);
const failedExit = results.find((r) => !r.timedOut && r.code !== 0)?.code;
const status = timedOut
    ? STATUS.TIMEOUT
    : (configError ? STATUS.CONFIG_ERROR : (failedExit !== undefined ? STATUS.FAIL : STATUS.PASS));

if (status !== STATUS.PASS) {
    log.error(`tsc 退出码=${failedExit ?? 'null'}${timedOut ? '(超时)' : ''}，诊断 ${findings.length} 条`);
}

printEnvelope(envelope({
    checker: 'L0-COMPILE',
    status,
    findings,
    durationMs: Date.now() - started,
    notes: status === STATUS.PASS ? ['tsc 全量编译通过'] : [`tsc exit=${failedExit ?? 'null'}`],
}));
process.exit(status === STATUS.PASS ? 0 : (status === STATUS.CONFIG_ERROR ? 2 : 1));
