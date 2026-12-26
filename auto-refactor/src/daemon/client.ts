/**
 * Module: Daemon — Warm-Scan IPC Client (docs/01-architecture/02-pipeline-and-caching.md §A2.4)
 * File Path: src/daemon/client.ts
 * Architecture Role: Client-side adapter over the daemon NDJSON protocol; owns registry
 *   discovery, socket connect, hello handshake and per-request reply correlation.
 * Dependencies & Triggers: Node `net`, ../core/types, ./protocol (versions, codecs) and
 *   ./registry (readRegistry, projectHashFor); invoked by src/api.ts warm scans and by daemon
 *   start/status/stop in src/cli/daemonCmd.ts when a registry entry already exists.
 * Responsibilities: Resolve the project registry and reject on protocol drift, negotiate
 *   hello/hello_ack while capturing capabilities, run scan / scan_diff / ping with per-request
 *   timers, buffer and decode NDJSON lines, and reject every in-flight request when the socket
 *   errors or closes before its reply.
 * Exit Semantics & Design Rationale: Never auto-starts a daemon and never masks failures:
 *   connect/scan/ping reject with NO_DAEMON, VERSION_DRIFT, *_TIMEOUT or DAEMON_DISCONNECT so
 *   callers degrade to a cold scan; the one-shot tryWarmScan/tryWarmScanDiff wrappers convert
 *   any such failure to null because warm-scan is an accelerator, not a correctness guarantee.
 */

import * as net from 'net';
import type { ScanConfig, ScanReport, WarmStats } from '../core/types';
import type { Logger } from '../core/logger';
import type { RegistryInfo } from './registry';
import { readRegistry, projectHashFor } from './registry';
import type {
    DaemonMessage,
    HelloAckMessage,
    ScanDoneMessage,
    ErrorMessage,
    PongMessage,
} from './protocol';
import { PROTOCOL_VERSION, PROTOCOL_SOFTWARE_VERSION, encodeMessage, decodeLine } from './protocol';

const CONNECT_TIMEOUT_MS = 500;
const HANDSHAKE_TIMEOUT_MS = 500;
const SCAN_TIMEOUT_MS = 120_000;

/** Default ping timeout in milliseconds when the caller does not pass an explicit one. */
const DEFAULT_PING_TIMEOUT_MS = 1000;

/** Rejection message used when the socket is missing or already destroyed. */
const NOT_CONNECTED_ERROR = 'NOT_CONNECTED';

/** Message and event type string literals for wire protocol messages. */
const MSG_TYPE_CONNECT = 'connect';
const MSG_TYPE_HELLO = 'hello';
const MSG_TYPE_SCAN = 'scan';
const MSG_TYPE_SCAN_DIFF = 'scan_diff';
const MSG_TYPE_SCAN_ASYMMETRIC = 'scan_asymmetric';
const MSG_TYPE_PING = 'ping';
const MSG_TYPE_SHUTDOWN = 'shutdown';
const MSG_TYPE_CLIENT_REQUEST = 'client-request';

function formatDaemonOptions(options: DaemonScanOptions): DaemonScanOptions {
    return {
        cache: options.cache,
        cacheDir: options.cacheDir,
        cacheCustom: options.cacheCustom,
        workers: options.workers,
        parser: options.parser,
    };
}

function formatDaemonDiffOptions(options: DaemonScanDiffOptions): DaemonScanDiffOptions {
    return {
        ...formatDaemonOptions(options),
        verifyDiskContent: options.verifyDiskContent,
        delta: options.delta,
    };
}

/**
 * Result of a successful warm scan: the report bytes a cold scan would produce plus the daemon
 * cache/incremental statistics kept outside ScanReport.
 */
export interface WarmScanResult {
    report: ScanReport;
    stats: WarmStats;
}

/** Configuration options for single-run warm scans sent to daemon */
export interface DaemonScanOptions {
    cache: boolean;
    cacheDir?: string;
    cacheCustom?: boolean;
    workers?: number;
    parser?: string;
}

/** Configuration options for incremental diff scans sent to daemon */
export interface DaemonScanDiffOptions extends DaemonScanOptions {
    verifyDiskContent: boolean;
    delta: boolean;
}

type DaemonScanReply = Pick<ScanDoneMessage, 'report' | 'stats'>;

interface PendingScan {
    requestId: string;
    resolve: (reply: DaemonScanReply) => void;
    reject: (error: Error) => void;
}

/** Connect to one warm-scan daemon and dispatch scan replies to their originating requests. */
export class DaemonClient {
    private socket: net.Socket | null = null;
    private registry: RegistryInfo | null = null;
    private buffer = '';
    private nextId = 0;
    private pendingHello: {
        id: number;
        resolve: (ack: HelloAckMessage) => void;
        reject: (error: Error) => void;
    } | null = null;
    private readonly pendingScans = new Map<number, PendingScan>();
    private pendingPong: { resolve: () => void; reject: (error: Error) => void } | null = null;
    private caps: HelloAckMessage['caps'] | null = null;
    private dataListener: ((chunk: Buffer) => void) | null = null;

    constructor(
        readonly root: string,
        readonly projectHash: string = projectHashFor(root),
    ) {}

    private handleInFlightRejections(error: Error): void {
        for (const pending of this.pendingScans.values()) {
            pending.reject(error);
        }
        if (this.pendingPong) {
            this.pendingPong.reject(error);
            this.pendingPong = null;
        }
    }

    private attachSocketHandlers(
        socket: net.Socket,
        timer: NodeJS.Timeout,
        resolve: () => void,
        reject: (error: Error) => void,
    ): void {
        let settled = false;
        let handshakeTimer: NodeJS.Timeout | null = null;
        const fail = (error: Error) => {
            if (settled) return;
            settled = true;
            if (handshakeTimer) clearTimeout(handshakeTimer);
            try {
                socket.destroy();
            } catch {
                /* ignore */
            }
            reject(error);
        };

        socket.on(MSG_TYPE_CONNECT, () => {
            const id = ++this.nextId;
            this.pendingHello = {
                id,
                resolve: (_ack) => {
                    if (settled) return;
                    settled = true;
                    clearTimeout(timer);
                    if (handshakeTimer) clearTimeout(handshakeTimer);
                    resolve();
                },
                reject: fail,
            };
            this.sendDaemonMessage({
                v: 1,
                id,
                type: MSG_TYPE_HELLO,
                version: PROTOCOL_SOFTWARE_VERSION,
                protocol: PROTOCOL_VERSION,
                projectHash: this.projectHash,
            });
            handshakeTimer = setTimeout(() => {
                if (!settled) fail(new Error('HANDSHAKE_TIMEOUT'));
            }, HANDSHAKE_TIMEOUT_MS);
        });

        this.dataListener = (chunk: Buffer) => this.onData(chunk.toString('utf8'));
        socket.on('data', this.dataListener);
        socket.on('error', (err) => {
            if (!settled) fail(new Error(`CONNECT_ERROR: ${err.message}`));
            this.handleInFlightRejections(new Error(`DAEMON_DISCONNECT: ${err.message}`));
        });
        socket.on('close', () => {
            if (!settled) fail(new Error('CONNECTION_CLOSED'));
            this.handleInFlightRejections(new Error('DAEMON_DISCONNECT: connection closed'));
        });
    }

    /** Look up the registry + connect + handshake. Rejects on ANY failure (→ caller degrades). */
    connect(timeoutMs: number = CONNECT_TIMEOUT_MS): Promise<void> {
        return new Promise((resolve, reject) => {
            const registry = readRegistry(this.projectHash);
            if (!registry) {
                reject(new Error('NO_DAEMON: no daemon registry for project'));
                return;
            }
            if (registry.protocol !== PROTOCOL_VERSION) {
                reject(
                    new Error(
                        `VERSION_DRIFT: daemon protocol ${registry.protocol} != client ${PROTOCOL_VERSION}`,
                    ),
                );
                return;
            }
            this.registry = registry;

            const socket = net.connect(registry.pipe);
            this.socket = socket;
            const timer = setTimeout(() => {
                try {
                    socket.destroy();
                } catch {
                    /* ignore */
                }
                reject(new Error(`CONNECT_TIMEOUT after ${timeoutMs}ms`));
            }, timeoutMs);

            this.attachSocketHandlers(socket, timer, resolve, reject);
        });
    }

    private executeTimedRequest(
        dispatchSend: (messageId: number, requestId: string) => void,
    ): Promise<DaemonScanReply> {
        return new Promise((resolve, reject) => {
            if (!this.socket || this.socket.destroyed) {
                reject(new Error(NOT_CONNECTED_ERROR));
                return;
            }
            const messageId = ++this.nextId;
            const requestId = `r${messageId}`;
            const release = (): void => {
                clearTimeout(timer);
                this.pendingScans.delete(messageId);
            };
            const rejectScan = (error: Error): void => {
                release();
                reject(error);
            };
            const timer = setTimeout(() => rejectScan(new Error('SCAN_TIMEOUT')), SCAN_TIMEOUT_MS);
            this.pendingScans.set(messageId, {
                requestId,
                resolve: (reply) => {
                    release();
                    resolve(reply);
                },
                reject: rejectScan,
            });
            try {
                dispatchSend(messageId, requestId);
            } catch (error) {
                rejectScan(error instanceof Error ? error : new Error(String(error)));
            }
        });
    }

    /** Run one warm scan. Must be connected first. Rejects on daemon error/timeout/close. */
    async scan(config: ScanConfig, options: DaemonScanOptions): Promise<WarmScanResult> {
        const reply = await this.executeTimedRequest((messageId, requestId) => {
            this.sendDaemonMessage({
                v: 1,
                id: messageId,
                type: MSG_TYPE_SCAN,
                params: {
                    requestId,
                    config: config as unknown as Record<string, unknown>,
                    options: formatDaemonOptions(options),
                },
            });
        });
        return {
            report: reply.report as unknown as ScanReport,
            stats: reply.stats as unknown as WarmStats,
        };
    }

    /** Whether the connected daemon advertised the `diff` capability (old daemons don't). */
    hasDiffCap(): boolean {
        return !!(this.caps && this.caps.diff === true);
    }

    /** Whether the connected daemon advertised immutable `snapshot` scan support. */
    hasSnapshotCap(): boolean {
        return !!(this.caps && this.caps.snapshot === true);
    }

    /** Whether the connected daemon advertised AST `slice` audit support. */
    hasSliceCap(): boolean {
        return !!(this.caps && this.caps.slice === true);
    }

    /** Whether the daemon advertised the double-pass scan capability. */
    hasAsymmetricCap(): boolean {
        return this.caps?.asymmetric === true;
    }

    /** Run one diff scan (scanDiff / scanDiffDelta). Must be connected first. */
    scanDiff(
        config: ScanConfig,
        diffs: Array<Record<string, unknown>>,
        options: DaemonScanDiffOptions,
    ): Promise<{ report: unknown; stats: unknown }> {
        return this.executeTimedRequest((messageId, requestId) => {
            this.sendDaemonMessage({
                v: 1,
                id: messageId,
                type: MSG_TYPE_SCAN_DIFF,
                params: {
                    requestId,
                    config: config as unknown as Record<string, unknown>,
                    diffs,
                    options: formatDaemonDiffOptions(options),
                },
            });
        });
    }

    /**
     * Send a `scan_asymmetric`, `scan_snapshot`, or `slice_audit` request on the connected daemon.
     */
    requestExtended(
        buildFrame: (messageId: number, requestId: string) => DaemonMessage,
    ): Promise<{ report: unknown; stats: unknown }> {
        return this.executeTimedRequest((messageId, requestId) => {
            this.sendDaemonMessage(buildFrame(messageId, requestId));
        });
    }

    /** Run an asymmetric prefill/decode scan on changed inputs. */
    asymmetricScan(
        config: ScanConfig,
        inputs: Array<{
            filePath: string;
            oldContent: string;
            newContent: string;
            lineBounds?: readonly [number, number];
        }>,
        options: { author?: string; forceFull?: boolean; prefillOnly?: boolean } = {},
    ): Promise<{ report: unknown; stats: unknown }> {
        return this.requestExtended((id, requestId) => ({
            v: 1,
            id,
            type: MSG_TYPE_SCAN_ASYMMETRIC,
            params: {
                requestId,
                config: config as unknown as Record<string, unknown>,
                inputs,
                options,
            },
        }));
    }

    /** Ping the daemon (status command). Rejects when not running / no response. */
    ping(timeoutMs: number = DEFAULT_PING_TIMEOUT_MS): Promise<void> {
        return new Promise((resolve, reject) => {
            if (!this.socket || this.socket.destroyed) {
                reject(new Error(NOT_CONNECTED_ERROR));
                return;
            }
            let settled = false;
            const timer = setTimeout(() => {
                if (!settled) {
                    settled = true;
                    reject(new Error('PING_TIMEOUT'));
                }
            }, timeoutMs);
            this.pendingPong = {
                resolve: () => {
                    if (settled) return;
                    settled = true;
                    clearTimeout(timer);
                    resolve();
                },
                reject: (error) => {
                    if (settled) return;
                    settled = true;
                    clearTimeout(timer);
                    reject(error);
                },
            };
            this.sendDaemonMessage({ v: 1, id: ++this.nextId, type: MSG_TYPE_PING });
        });
    }

    /** Ask the daemon to shut down (daemon stop). Best-effort. */
    shutdown(): void {
        try {
            this.sendDaemonMessage({
                v: 1,
                id: ++this.nextId,
                type: MSG_TYPE_SHUTDOWN,
                reason: MSG_TYPE_CLIENT_REQUEST,
            });
        } catch {
            /* ignore */
        }
        try {
            this.socket?.destroy();
        } catch {
            /* ignore */
        }
        this.socket = null;
    }

    close(): void {
        try {
            if (this.dataListener) {
                this.socket?.removeListener('data', this.dataListener);
                this.dataListener = null;
            }
            this.socket?.destroy();
        } catch {
            /* ignore */
        }
        this.socket = null;
    }

    /** Disposes client socket connections and drains active event subscriptions. */
    dispose(): void {
        this.caps = null;
        this.registry = null;
        this.close();
    }

    private sendDaemonMessage(msg: DaemonMessage): void {
        if (!this.socket || this.socket.destroyed) throw new Error(NOT_CONNECTED_ERROR);
        this.socket.write(encodeMessage(msg as DaemonMessage));
    }

    private onData(chunk: string): void {
        this.buffer += chunk;
        let idx: number;
        while ((idx = this.buffer.indexOf('\n')) >= 0) {
            const line = this.buffer.slice(0, idx).trim();
            this.buffer = this.buffer.slice(idx + 1);
            if (!line) continue;
            let msg: DaemonMessage;
            try {
                msg = decodeLine(line);
            } catch {
                continue; // ignore malformed lines
            }
            this.onMessage(msg);
        }
    }

    private handleHelloAck(msg: HelloAckMessage): void {
        if (this.pendingHello?.id !== msg.id) return;
        if (msg.protocol !== PROTOCOL_VERSION || msg.version !== PROTOCOL_SOFTWARE_VERSION) {
            this.pendingHello?.reject(
                new Error(
                    `VERSION_DRIFT: daemon ${msg.version}/p${msg.protocol} != client ${PROTOCOL_SOFTWARE_VERSION}/p${PROTOCOL_VERSION}`,
                ),
            );
        } else {
            this.caps = msg.caps;
            this.pendingHello?.resolve(msg);
        }
        this.pendingHello = null;
    }

    private handleScanDone(msg: ScanDoneMessage): void {
        const pending = this.pendingScans.get(msg.id);
        if (pending?.requestId === msg.requestId) {
            pending.resolve({ report: msg.report, stats: msg.stats });
        }
    }

    private handleError(msg: ErrorMessage): void {
        const handshake = this.pendingHello;
        if (handshake?.id === msg.id && msg.requestId === undefined) {
            this.pendingHello = null;
            handshake.reject(new Error(`${msg.code}: ${msg.message}`));
            return;
        }
        const pending = this.pendingScans.get(msg.id);
        if (pending && (msg.requestId === undefined || pending.requestId === msg.requestId)) {
            pending.reject(new Error(`DAEMON_ERROR(${msg.code}): ${msg.message}`));
        }
    }

    private handlePong(_msg: PongMessage): void {
        this.pendingPong?.resolve();
        this.pendingPong = null;
    }

    private onMessage(msg: DaemonMessage): void {
        switch (msg.type) {
            case 'hello_ack':
                this.handleHelloAck(msg);
                break;
            case 'scan_done':
                this.handleScanDone(msg);
                break;
            case 'error':
                this.handleError(msg);
                break;
            case 'pong':
                this.handlePong(msg);
                break;
            default:
                break;
        }
    }
}

/** Parameters for executing a one-shot warm scan against daemon */
export interface WarmScanParams {
    readonly root: string;
    readonly config: ScanConfig;
    readonly options: DaemonScanOptions;
    readonly logger?: Logger;
}

/** Configuration and execution bundle for a single one-shot daemon IPC call. */
export interface OneShotDaemonParams<T> {
    root: string;
    logger?: Logger;
    label: string;
    checkCap?: (client: DaemonClient) => boolean;
    execute: (client: DaemonClient) => Promise<T>;
}

/**
 * Connect to the per-project daemon, verify capability, execute one request, and close.
 * ASYNC-CONCURRENCY: Single-connection async flow; creates an unshared client per invocation.
 *
 * @param params - Structured connection, capability, and execution bundle.
 * @returns Request result or null whenever the daemon is unavailable or lacks capability.
 */
export async function runOneShotDaemon<T>(params: OneShotDaemonParams<T>): Promise<T | null> {
    const client = new DaemonClient(params.root);
    try {
        await client.connect();
        if (params.checkCap && !params.checkCap(client)) {
            client.close();
            params.logger?.debug(`${params.label} rejected: daemon lacks capability`);
            return null;
        }
        const outcome = await params.execute(client);
        client.close();
        return outcome;
    } catch (error) {
        client.close();
        params.logger?.debug(
            `${params.label} fallback: ${error instanceof Error ? error.message : String(error)}`,
        );
        return null;
    }
}

/**
 * One-shot convenience: connect, run one warm scan, and close the client. Returns null instead
 * of throwing whenever the daemon is missing, drifts, times out, or disconnects, so the caller
 * can degrade to a cold scan. Each call owns its client and shares no state across calls.
 *
 * @param params - Structured WarmScanParams bundle containing root, config, options, and logger.
 * @returns Warm-scan result, or null when the daemon path is unusable; this async call resolves
 *          after the client closes.
 */
export function tryWarmScan(params: WarmScanParams): Promise<WarmScanResult | null> {
    return runOneShotDaemon({
        root: params.root,
        logger: params.logger,
        label: 'warm scan',
        execute: (client) => client.scan(params.config, params.options),
    });
}

/** Parameters for executing a one-shot warm diff scan against daemon */
export interface WarmScanDiffParams {
    readonly root: string;
    readonly config: ScanConfig;
    readonly diffs: Array<Record<string, unknown>>;
    readonly options: DaemonScanDiffOptions;
    readonly logger?: Logger;
}

/**
 * One-shot diff scan: connect, verify the daemon advertises the `diff` capability, run one
 * scan_diff, and close. Returns null instead of throwing when the daemon is unusable or lacks
 * that capability, so callers fall back to an in-process diff scan. Each call owns its client
 * and shares no state across calls.
 *
 * @param params - Structured WarmScanDiffParams bundle containing root, config, diffs,
 *                 options, and logger.
 * @returns Diff-scan result `{ report, stats }`, or null when unusable; this async call
 *          resolves after the client closes.
 */
export function tryWarmScanDiff(
    params: WarmScanDiffParams,
): Promise<{ report: unknown; stats: unknown } | null> {
    return runOneShotDaemon({
        root: params.root,
        logger: params.logger,
        label: 'warm scan diff',
        checkCap: (client) => client.hasDiffCap(),
        execute: (client) => client.scanDiff(params.config, params.diffs, params.options),
    });
}
