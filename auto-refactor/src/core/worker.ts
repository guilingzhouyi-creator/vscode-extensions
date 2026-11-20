/**
 * Module: Core Engine — Parallel Parse/Analyze Worker Isolate
 * File Path: src/core/worker.ts
 * Architecture Role: worker_threads isolate delegating per-file parse+analyze execution to the
 *   shared `runFileAnalyzers` pipeline.
 * Dependencies & Triggers: Spawned one per requested thread with workerData { config,
 *   analyzerDescs } by WorkerPoolManager / worker-scheduler; parentPort messages carry batches.
 * Responsibilities: Decode transferred Buffers, resolve and cache `ResolvedAnalyzer[]` per
 *   config fingerprint, read missing file contents, delegate per-file execution to
 *   `runFileAnalyzers`, and encode/post worker batch results.
 * Exit Semantics & Design Rationale: No per-file throw: unreadable files return empty
 *   issues/metric null; all streaming, batch, preflight, projector fallback, and fail-closed
 *   language diagnostics share the single-source `analyzer-runner.ts` implementation.
 */
import { parentPort, workerData } from 'worker_threads';
import * as fs from 'fs';
import { instantiateAnalyzer } from './load-analyzer';
import type { ResolvedAnalyzer } from './analyzer-registry';
import type { Issue, FileMetric, ScanConfig } from './types';
import { unsupportedLanguageDiagnostic } from './ast/language-support';
import { encodeResults, BINARY_RESULT_ENABLED } from './result-codec';
import type { SymbolDefinition, SymbolReference } from './intelligence/symbol-index';
import type { LiteralOccurrence } from './intelligence/literal-index';
import type { LoopSite } from './intelligence/semantic-complexity';
import type { ModuleGraphFileSummary } from './dependency-graph';
import { Logger, type LogLevel } from './logger';
import { runFileAnalyzers, type RunnerLogger } from './scanner/analyzer-runner';

/** Serialized analyzer descriptor transferred across the worker boundary. */
interface Desc {
    name: string;
    modulePath: string;
    options: Record<string, unknown>;
}

import type * as ts from 'typescript';
import type { AnalyzerContext } from './types';
interface LoadedAnalyzer {
    /** Analyzer identifier name. */
    name: string;
    /** Executable analyzer contract object. */
    analyzer: {
        name?: string;
        analyze?(sourceFile: ts.SourceFile, ctx: AnalyzerContext): Issue[];
        visit?(...args: unknown[]): void;
        finalize?(ctx: AnalyzerContext): Issue[];
    };
    /** Configured analyzer options. */
    options: Record<string, unknown>;
    /** Loaded module export object. */
    mod: unknown;
}

interface WorkerPerf {
    started: number;
    loadMs: number;
    lastMsgEnd: number;
    msgCount: number;
    msgWall: number;
    msgDurs: number[];
    decodeTotal: number;
    runOneTotal: number;
    idleTotal: number;
    files: number;
}

const workerDataConfig: ScanConfig = (workerData && workerData.config) || ({} as ScanConfig);
const workerDataDescs: Desc[] = (workerData && workerData.analyzerDescs) || [];

const AR_TIMING: boolean =
    process.env.AR_TIMING === '1' || process.env.AUTO_REFACTOR_TIMING === '1';

const MS_PER_SECOND = 1000;
const NANOS_PER_MS = 1_000_000;
const PERCENT_SCALE = 100;
const TIMING_DECIMALS = 2;
const MSG_DURATION_FULL_LIST_LIMIT = 6;
const MSG_DURATION_HEAD_COUNT = 4;
const MSG_DURATION_TAIL_COUNT = 2;
const LABEL_MSG_LAST_PREV = 'mLast-1';
const LABEL_MSG_LAST = 'mLast';
const EVENT_MESSAGE = 'message';
const PROP_REQUIRE = 'require' as const;

const EXIT_KEY = 'exit' as const;
const nowMs = (): number => {
    const [seconds, nanoseconds] = process.hrtime();
    return seconds * MS_PER_SECOND + nanoseconds / NANOS_PER_MS;
};

const formatMs = (value: number): string => value.toFixed(TIMING_DECIMALS);

const loadedByFp = new Map<string, LoadedAnalyzer[]>();

function loadDynamicModule<T = any>(modulePath: string): T {
    const importFn = Reflect.get(globalThis, PROP_REQUIRE) ?? require;
    return importFn(modulePath) as T;
}

function loadDescs(descs: Desc[]): LoadedAnalyzer[] {
    return descs.map((descItem) => {
        const mod = loadDynamicModule(descItem.modulePath);
        const analyzerInstance = instantiateAnalyzer(mod, descItem.name);
        return {
            name: descItem.name,
            analyzer: analyzerInstance,
            options: descItem.options,
            mod,
        };
    });
}

const initialInstances: LoadedAnalyzer[] = loadDescs(workerDataDescs);

const perf: WorkerPerf = {
    started: nowMs(),
    loadMs: 0,
    lastMsgEnd: 0,
    msgCount: 0,
    msgWall: 0,
    msgDurs: [],
    decodeTotal: 0,
    runOneTotal: 0,
    idleTotal: 0,
    files: 0,
};

function printWorkerTable(): void {
    if (!AR_TIMING) return;
    const wall = nowMs() - perf.started;
    const busy = perf.msgWall;
    const idle = perf.idleTotal;
    const pct = (valMs: number): string =>
        ((valMs / Math.max(1, wall)) * PERCENT_SCALE).toFixed(TIMING_DECIMALS);
    console.error(
        `[AR-TIMING worker] wall=${formatMs(wall)}ms busy=${formatMs(busy)}ms(${pct(busy)}%) ` +
            `idle=${formatMs(idle)}ms(${pct(idle)}%) msgs=${perf.msgCount} files=${perf.files} load=${formatMs(perf.loadMs)}ms`,
    );
    const durs = perf.msgDurs;
    const show =
        durs.length <= MSG_DURATION_FULL_LIST_LIMIT
            ? durs
            : [...durs.slice(0, MSG_DURATION_HEAD_COUNT), ...durs.slice(-MSG_DURATION_TAIL_COUNT)];
    const labels =
        durs.length <= MSG_DURATION_FULL_LIST_LIMIT
            ? show.map((_, i) => `m${i + 1}`)
            : [
                  ...show.slice(0, MSG_DURATION_HEAD_COUNT).map((_, i) => `m${i + 1}`),
                  LABEL_MSG_LAST_PREV,
                  LABEL_MSG_LAST,
              ];
    console.error(
        `[AR-TIMING worker] msgDurs: ${show.map((duration, i) => `${labels[i]}=${formatMs(duration)}ms`).join(' ')}`,
    );
}

async function loadFileContent(
    absPath: string | undefined,
    content: string | undefined,
): Promise<string | null> {
    if (content !== undefined) return content;
    if (!absPath) return null;
    try {
        return await fs.promises.readFile(absPath, 'utf8');
    } catch {
        return null;
    }
}

interface WorkerResultItem {
    file: string;
    issues: Issue[];
    metric: FileMetric | null;
    symbols?: { definitions: SymbolDefinition[]; references: SymbolReference[] };
    literals?: LiteralOccurrence[];
    loopSites?: LoopSite[];
    graphEdges?: ModuleGraphFileSummary;
}


const loggerCache = new Map<LogLevel, RunnerLogger>();
function getWorkerLogger(cfg: ScanConfig): RunnerLogger {
    const level: LogLevel = cfg.logLevel ?? 'error';
    const existing = loggerCache.get(level);
    if (existing) return existing;
    const created: RunnerLogger = new Logger(level);
    loggerCache.set(level, created);
    return created;
}
function toResolved(instances: LoadedAnalyzer[]): ResolvedAnalyzer[] {
    return instances.map((item) => ({
        name: item.name,
        instance: item.analyzer as ResolvedAnalyzer['instance'],
        options: item.options,
        modulePath: '',
        factory: () => item.analyzer as ResolvedAnalyzer['instance'],
    }));
}
async function executeScanPipeline(
    rel: string,
    content: string,
    cfg: ScanConfig,
    instances: LoadedAnalyzer[],
): Promise<WorkerResultItem> {
    const result = await runFileAnalyzers(
        {
            config: cfg,
            plan: toResolved(instances),
            logger: getWorkerLogger(cfg),
            graph: null,
            symbolIndex: null,
            literalIndex: null,
            unsupportedLanguageGuard: unsupportedLanguageDiagnostic,
        },
        rel,
        content,
    );
    return {
        file: rel,
        issues: result.issues,
        metric: result.metric,
        ...(result.symbols ? { symbols: result.symbols } : {}),
        ...(result.literals ? { literals: result.literals } : {}),
        ...(result.loopSites ? { loopSites: result.loopSites } : {}),
        ...(result.graphEdges ? { graphEdges: result.graphEdges } : {}),
    };
}
interface RunOneContext {
    file: string;
    absPath: string | undefined;
    content: string | undefined;
    cfg: ScanConfig;
    instances: LoadedAnalyzer[];
}

async function runOne(context: RunOneContext): Promise<WorkerResultItem> {
    const fileContent = await loadFileContent(context.absPath, context.content);
    if (fileContent === null) {
        return { file: context.file, issues: [] as Issue[], metric: null as FileMetric | null };
    }
    return executeScanPipeline(context.file, fileContent, context.cfg, context.instances);
}

interface WorkerTaskMessage {
    tasks?: { file: string; absPath?: string; buf?: Uint8Array }[];
    flush?: boolean;
    [EXIT_KEY]?: boolean;
    fp?: string;
    config?: ScanConfig;
    descs?: Desc[];
}

function resolveMessageInstances(msg: WorkerTaskMessage): {
    cfg: ScanConfig;
    instances: LoadedAnalyzer[];
} {
    const cfg: ScanConfig = (msg && msg.config) || workerDataConfig || ({} as ScanConfig);
    if (!msg || !msg.fp) {
        return { cfg, instances: initialInstances };
    }
    let arr = loadedByFp.get(msg.fp);
    if (!arr) {
        arr = loadDescs((msg && msg.descs) || workerDataDescs);
        loadedByFp.set(msg.fp, arr);
    }
    return { cfg, instances: arr };
}

/** Decodes optional UTF-8 byte buffers attached to worker batch tasks. */
export function decodeTaskContents(
    tasks: { file: string; absPath?: string; buf?: Uint8Array }[],
): (string | undefined)[] {
    return tasks.map((taskItem) => {
        if (taskItem.buf !== undefined) {
            return Buffer.from(
                taskItem.buf.buffer,
                taskItem.buf.byteOffset,
                taskItem.buf.byteLength,
            ).toString('utf8');
        }
        return undefined;
    });
}

function recordBatchTiming(tMsg: number, tDecode0: number, tDecode1: number, tRun1: number): void {
    if (!AR_TIMING) return;
    perf.msgCount++;
    perf.decodeTotal += tDecode1 - tDecode0;
    perf.runOneTotal += tRun1 - tDecode1;
    perf.msgWall += tRun1 - tMsg;
    perf.msgDurs.push(tRun1 - tMsg);
    const idle = perf.lastMsgEnd ? tMsg - perf.lastMsgEnd : tMsg - perf.started;
    perf.idleTotal += idle;
    perf.lastMsgEnd = tRun1;
}

function sendWorkerResults(
    port: import('worker_threads').MessagePort,
    results: WorkerResultItem[],
): void {
    if (BINARY_RESULT_ENABLED) {
        const buf = encodeResults(results);
        const symbolsMap = results.map((resultItem) => ({
            file: resultItem.file,
            symbols: resultItem.symbols,
            literals: resultItem.literals,
            loopSites: resultItem.loopSites,
            graphEdges: resultItem.graphEdges,
        }));
        port.postMessage({ results: buf, symbolsMap }, [buf.buffer as ArrayBuffer]);
    } else {
        port.postMessage({ results });
    }
}

if (parentPort) {
    const handleWorkerMessage = async (msg: WorkerTaskMessage): Promise<void> => {
        if (msg && msg.exit) {
            parentPort!.off(EVENT_MESSAGE, handleWorkerMessage);
            parentPort!.close();
            return;
        }
        if (AR_TIMING && msg && msg.flush) {
            printWorkerTable();
            parentPort!.postMessage({ flushed: true });
            return;
        }
        const tMsg = AR_TIMING ? nowMs() : 0;
        const { cfg, instances } = resolveMessageInstances(msg);
        const tasks = msg.tasks || [];
        const tDecode0 = AR_TIMING ? nowMs() : 0;
        const contents = decodeTaskContents(tasks);
        const tDecode1 = AR_TIMING ? nowMs() : 0;
        const results = await Promise.all(
            tasks.map((taskItem, i) =>
                runOne({
                    file: taskItem.file,
                    absPath: taskItem.absPath,
                    content: contents[i],
                    cfg,
                    instances,
                }),
            ),
        );
        const tRun1 = AR_TIMING ? nowMs() : 0;
        recordBatchTiming(tMsg, tDecode0, tDecode1, tRun1);
        sendWorkerResults(parentPort!, results);
    };
    parentPort.on(EVENT_MESSAGE, handleWorkerMessage);
}
