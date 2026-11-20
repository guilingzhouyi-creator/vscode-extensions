import { describe, it, expect, vi } from 'vitest';
import type { ScanSnapshotMessage } from '../../../src/daemon/protocol';
import { DaemonClient, tryWarmScan, tryWarmScanDiff } from '../../../src/daemon/client';
import type { ScanConfig } from '../../../src/core/types';

describe('DaemonClient and WarmScan entry points', () => {
    const dummyRoot = 'dummy-daemon-project-root';
    const dummyConfig: ScanConfig = {
        root: dummyRoot,
        include: ['**/*.ts'],
        exclude: ['node_modules'],
        analyzers: [],
        severityThreshold: 'warning',
        effectiveLocThreshold: 800,
        logLevel: 'silent',
    };

    it('initializes DaemonClient with given root and default capabilities', () => {
        const client = new DaemonClient(dummyRoot);
        expect(client.root).toBe(dummyRoot);
        expect(client.hasDiffCap()).toBe(false);
    });

    it('gracefully degrades tryWarmScan to null when daemon is not running', async () => {
        const warmResult = await tryWarmScan({
            root: dummyRoot,
            config: dummyConfig,
            options: {
                cache: false,
            },
        });
        expect(warmResult).toBeNull();
    });

    it('gracefully degrades tryWarmScanDiff to null when daemon is not running', async () => {
        const diffResult = await tryWarmScanDiff({
            root: dummyRoot,
            config: dummyConfig,
            diffs: [],
            options: {
                cache: false,
                verifyDiskContent: false,
                delta: false,
            },
        });
        expect(diffResult).toBeNull();
    });

    it('rejects connect() with NO_DAEMON error when registry does not exist', async () => {
        const client = new DaemonClient(dummyRoot);
        await expect(client.connect(50)).rejects.toThrow('NO_DAEMON');
    });

    it('rejects scan() when client is not connected', async () => {
        const client = new DaemonClient(dummyRoot);
        await expect(
            client.scan(dummyConfig, {
                cache: false,
            }),
        ).rejects.toThrow('NOT_CONNECTED');
    });

    it('rejects scanDiff() when client is not connected', async () => {
        const client = new DaemonClient(dummyRoot);
        await expect(
            client.scanDiff(dummyConfig, [], {
                cache: false,
                verifyDiskContent: false,
                delta: false,
            }),
        ).rejects.toThrow('NOT_CONNECTED');
    });

    it('routes out-of-order scan replies and discards duplicate or unassociated terminals', async () => {
        const client = new DaemonClient(dummyRoot);
        const frames: ScanSnapshotMessage[] = [];
        const transport = client as unknown as {
            socket: { destroyed: boolean; write: (data: string) => void };
            onData: (data: string) => void;
        };
        transport.socket = {
            destroyed: false,
            write: (data) => { frames.push(JSON.parse(data) as ScanSnapshotMessage); },
        };
        const request = () => client.requestExtended((id, requestId) => ({
            v: 1,
            id,
            type: 'scan_snapshot',
            params: { requestId, config: {}, entries: [] },
        }));
        const reply = (frame: ScanSnapshotMessage, report: Record<string, unknown>) => {
            transport.onData(JSON.stringify({
                v: 1, id: frame.id, type: 'scan_done', requestId: frame.params.requestId,
                report, stats: {},
            }) + '\n');
        };
        vi.useFakeTimers();
        try {
            const first = request();
            const second = request();
            void first.catch(() => undefined);
            void second.catch(() => undefined);
            reply({ ...frames[0], id: frames[1].id }, { mismatch: true });
            reply(frames[1], { sequence: 2 });
            await expect(second).resolves.toMatchObject({ report: { sequence: 2 } });
            reply(frames[1], { duplicate: true });
            reply(frames[0], { sequence: 1 });
            await expect(first).resolves.toMatchObject({ report: { sequence: 1 } });

            const expired = request();
            const rejected = expect(expired).rejects.toThrow('SCAN_TIMEOUT');
            await vi.advanceTimersByTimeAsync(120_000);
            await rejected;

            const current = request();
            reply(frames[2], { expired: true });
            reply(frames[3], { sequence: 4 });
            await expect(current).resolves.toMatchObject({ report: { sequence: 4 } });

            const failed = request();
            const unaffected = request();
            const failure = expect(failed).rejects.toThrow('DAEMON_ERROR(TEST_FAILURE)');
            transport.onData(JSON.stringify({
                v: 1, id: frames[4].id, type: 'error', requestId: frames[4].params.requestId,
                code: 'TEST_FAILURE', message: 'fixture failure',
            }) + '\n');
            reply(frames[5], { sequence: 6 });
            await failure;
            await expect(unaffected).resolves.toMatchObject({ report: { sequence: 6 } });
            expect(vi.getTimerCount()).toBe(0);
        } finally {
            vi.useRealTimers();
        }
    });

    it('rejects ping() when client is not connected', async () => {
        const client = new DaemonClient(dummyRoot);
        await expect(client.ping(50)).rejects.toThrow('NOT_CONNECTED');
    });

    it('safely handles shutdown and dispose idempotently when disconnected', () => {
        const client = new DaemonClient(dummyRoot);
        expect(() => client.shutdown()).not.toThrow();
        expect(() => client.dispose()).not.toThrow();
        expect(() => client.close()).not.toThrow();
    });
});
