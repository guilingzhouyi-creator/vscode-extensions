/**
 * Integration Test: Native TAXC Container, Daemon IPC Bridge & Gate Parity
 * File Path: tests/ts/taxis-native-daemon.test.ts
 */

import * as assert from 'node:assert';
import * as fs from 'node:fs';
import * as net from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import { test } from 'node:test';
import { createFractalGitEngine } from '../../ts/index';
import { PraxisGitClient } from '../../ts/client/praxis-client';
import { GIT_FILE_MODE } from '../../ts/constants';
import type { MaterializeCommitRequest } from '../../ts/contracts';
import { verifyPreReviewZone } from '../../ts/gate-bridge';
import {
    materializeCommitPure,
    materializeCommitViaTaxisBridge,
    readTaxcHeadAndRefs,
    readTaxisDaemonMeta,
    resolveRepositoryLocation,
    resolveTaxisBinaryPath,
    resolveTaxcRefOid,
} from '../../ts/native-binding';

function alignUp8(n: number): number {
    return (n + 7) & ~7;
}

function buildHeadSectionPayload(target: string): Buffer {
    const nameBytes = Buffer.from(target, 'utf8');
    const out = Buffer.alloc(3 + nameBytes.length);
    out.writeUInt8(0, 0);
    out.writeUInt16LE(nameBytes.length, 1);
    nameBytes.copy(out, 3);
    return out;
}

function buildRefsSectionPayload(
    records: ReadonlyArray<{ name: string; oidHex: string; peeledHex?: string }>,
): Buffer {
    const parts: Buffer[] = [Buffer.alloc(4)];
    parts[0].writeUInt32LE(records.length, 0);
    for (const rec of records) {
        const nameBytes = Buffer.from(rec.name, 'utf8');
        const oidBytes = Buffer.from(rec.oidHex, 'hex');
        const peeledBytes = rec.peeledHex ? Buffer.from(rec.peeledHex, 'hex') : null;
        const buf = Buffer.alloc(2 + nameBytes.length + 20 + 1 + (peeledBytes ? 20 : 0));
        let cursor = 0;
        buf.writeUInt16LE(nameBytes.length, cursor);
        cursor += 2;
        nameBytes.copy(buf, cursor);
        cursor += nameBytes.length;
        oidBytes.copy(buf, cursor);
        cursor += 20;
        buf.writeUInt8(peeledBytes ? 1 : 0, cursor);
        cursor += 1;
        if (peeledBytes) {
            peeledBytes.copy(buf, cursor);
        }
        parts.push(buf);
    }
    return Buffer.concat(parts);
}

function buildSyntheticTaxcV2(
    sections: ReadonlyArray<{ tag: string; payload: Buffer }>,
): Buffer {
    const headerLen = 24;
    const entryLen = 28;
    const trailerLen = 8;
    const tableEnd = headerLen + sections.length * entryLen;
    let bodyLen = 0;
    const entries: Array<{ tag: string; offset: number; payload: Buffer }> = [];
    for (const sec of sections) {
        entries.push({ tag: sec.tag, offset: tableEnd + bodyLen, payload: sec.payload });
        bodyLen += alignUp8(sec.payload.length);
    }
    const buf = Buffer.alloc(tableEnd + bodyLen + trailerLen);
    buf.write('TAXC', 0, 'ascii');
    buf.writeUInt16LE(2, 4);
    buf.writeUInt16LE(0, 6);
    buf.writeUInt32LE(sections.length, 8);
    buf.writeBigUInt64LE(BigInt(bodyLen), 12);
    entries.forEach((entry, idx) => {
        const at = headerLen + idx * entryLen;
        buf.write(entry.tag, at, 'ascii');
        buf.writeBigUInt64LE(BigInt(entry.offset), at + 4);
        buf.writeBigUInt64LE(BigInt(entry.payload.length), at + 12);
        buf.writeUInt32LE(0, at + 20);
        buf.writeUInt32LE(0, at + 24);
        entry.payload.copy(buf, entry.offset);
    });
    return buf;
}

function decodeLengthPrefixedFrames(chunks: Buffer): Array<Record<string, unknown>> {
    const messages: Array<Record<string, unknown>> = [];
    let offset = 0;
    while (offset + 4 <= chunks.length) {
        const len = chunks.readUInt32BE(offset);
        if (offset + 4 + len > chunks.length) {
            break;
        }
        messages.push(JSON.parse(chunks.subarray(offset + 4, offset + 4 + len).toString('utf8')) as Record<string, unknown>);
        offset += 4 + len;
    }
    return messages;
}

test('resolveRepositoryLocation distinguishes native .taxis/repo.txc, .git dir, and gitdir pointer', () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'fgt-ts-layout-'));
    try {
        const nativeWorktree = path.join(tmp, 'native-wt');
        const nativeTaxis = path.join(nativeWorktree, '.taxis');
        fs.mkdirSync(nativeTaxis, { recursive: true });
        fs.writeFileSync(path.join(nativeTaxis, 'repo.txc'), buildSyntheticTaxcV2([]));

        const fromRoot = resolveRepositoryLocation(nativeWorktree);
        assert.strictEqual(fromRoot.layout, 'taxis-native');
        assert.strictEqual(fromRoot.repoDir, nativeTaxis);
        assert.strictEqual(fromRoot.containerPath, path.join(nativeTaxis, 'repo.txc'));

        const fromMeta = resolveRepositoryLocation(nativeTaxis);
        assert.strictEqual(fromMeta.layout, 'taxis-native');
        assert.strictEqual(fromMeta.containerPath, path.join(nativeTaxis, 'repo.txc'));

        const nativeClient = new PraxisGitClient(nativeWorktree, { taxisBinPath: '' });
        assert.strictEqual(nativeClient.isNativeTaxisRepo(), true);
        assert.strictEqual(nativeClient.getGitDir(), nativeTaxis);

        const legacyDir = path.join(tmp, 'legacy-wt');
        fs.mkdirSync(path.join(legacyDir, '.git'), { recursive: true });
        const legacyLoc = resolveRepositoryLocation(legacyDir);
        assert.strictEqual(legacyLoc.layout, 'git-legacy');
        assert.strictEqual(legacyLoc.repoDir, path.join(legacyDir, '.git'));

        const linkedDir = path.join(tmp, 'linked-wt');
        const targetGitDir = path.join(tmp, 'shared-git');
        fs.mkdirSync(linkedDir, { recursive: true });
        fs.mkdirSync(targetGitDir, { recursive: true });
        fs.writeFileSync(path.join(linkedDir, '.git'), `gitdir: ${targetGitDir}\n`);
        const linkedLoc = resolveRepositoryLocation(linkedDir);
        assert.strictEqual(linkedLoc.layout, 'git-legacy');
        assert.strictEqual(linkedLoc.repoDir, targetGitDir);
    } finally {
        fs.rmSync(tmp, { recursive: true, force: true });
    }
});

test('readTaxcHeadAndRefs and PraxisGitClient decode TAXC v2 refs and fail closed without daemon bridge', async () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'fgt-ts-taxc-'));
    try {
        const taxisDir = path.join(tmp, '.taxis');
        fs.mkdirSync(taxisDir, { recursive: true });
        const mainOid = '1'.repeat(40);
        const tagOid = '2'.repeat(40);
        const peeledOid = '3'.repeat(40);
        const containerBytes = buildSyntheticTaxcV2([
            { tag: 'HEAD', payload: buildHeadSectionPayload('refs/heads/main') },
            {
                tag: 'REFS',
                payload: buildRefsSectionPayload([
                    { name: 'refs/heads/main', oidHex: mainOid },
                    { name: 'refs/tags/v1', oidHex: tagOid, peeledHex: peeledOid },
                ]),
            },
        ]);
        const containerPath = path.join(taxisDir, 'repo.txc');
        fs.writeFileSync(containerPath, containerBytes);

        const decoded = readTaxcHeadAndRefs(containerPath);
        assert.strictEqual(decoded.headSymbolic, 'refs/heads/main');
        assert.strictEqual(decoded.refs.get('refs/heads/main'), mainOid);
        assert.strictEqual(decoded.refs.get('refs/tags/v1'), tagOid);
        assert.strictEqual(resolveTaxcRefOid(tmp, 'HEAD'), mainOid);
        assert.strictEqual(resolveTaxcRefOid(tmp, '/refs/tags/v1'), tagOid);

        const client = new PraxisGitClient(tmp, { taxisBinPath: '' });
        assert.strictEqual(client.isNativeTaxisRepo(), true);
        assert.strictEqual(fs.existsSync(path.join(tmp, '.git')), false);

        const req: MaterializeCommitRequest = {
            targetRef: { tier: 'cell_main', gitRef: 'refs/heads/agent', cellId: 'cell1' },
            parentCommitOids: [mainOid],
            files: [{ path: 'src/lib.rs', mode: GIT_FILE_MODE.REGULAR, content: 'pub fn ok() {}\n' }],
            message: 'feat(core): test native bridge',
            authorName: 'agent1',
            authorEmail: 'agent1@praxis.local',
        };
        assert.throws(() => materializeCommitPure(taxisDir, req), /\[FGT-STO-001\]/);
        assert.throws(
            () => materializeCommitViaTaxisBridge(tmp, req, { taxisBinPath: '' }),
            /\[FGT-TRN-001\]/,
        );

        const wt = client.spawnSubAgentWorktree('cell1', 'card1', 'agent1');
        wt.stageFile('src/lib.rs', 'pub fn ok() {}\n');
        assert.throws(() => wt.submitForPreReview(), /\[FGT-TRN-001\]/);

        const prevTaxisBin = process.env.TAXIS_BIN;
        process.env.TAXIS_BIN = '';
        try {
            const nativeEngine = createFractalGitEngine(tmp);
            assert.throws(() => nativeEngine.materializeCommit(req), /\[FGT-TRN-001\]/);
        } finally {
            if (prevTaxisBin === undefined) {
                delete process.env.TAXIS_BIN;
            } else {
                process.env.TAXIS_BIN = prevTaxisBin;
            }
        }

        fs.writeFileSync(containerPath, Buffer.from('BADMAGIC'));
        assert.throws(() => readTaxcHeadAndRefs(containerPath), /\[FGT-STO-001\]/);
    } finally {
        fs.rmSync(tmp, { recursive: true, force: true });
    }
});

test('probeTaxisDaemonBridge and PraxisGitClient.forwardDaemonRequest speak HelloAuth over persistent TCP IPC', async () => {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'fgt-ts-ipc-'));
    const receivedFrames: Array<Record<string, unknown>> = [];
    const server = net.createServer((socket) => {
        let acc = Buffer.alloc(0);
        socket.on('data', (chunk) => {
            acc = Buffer.concat([acc, chunk]);
            const decoded = decodeLengthPrefixedFrames(acc);
            if (decoded.length >= 2) {
                receivedFrames.push(...decoded);
                const reqType = decoded[1]?.type;
                const envelope = reqType === 'QueryAuditStatus'
                    ? { type: 'AuditStatus', payload: { active: true, paused: false, queued_jobs: 0 } }
                    : { type: 'DaemonReceipt', payload: { receipt: { ok: true, command: 'status', cache_hit: true } } };
                const reply = Buffer.from(JSON.stringify(envelope), 'utf8');
                const frame = Buffer.alloc(4 + reply.length);
                frame.writeUInt32BE(reply.length, 0);
                reply.copy(frame, 4);
                socket.end(frame);
            }
        });
    });
    await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
    try {
        const addr = server.address() as net.AddressInfo;
        const taxisDir = path.join(tmp, '.taxis');
        fs.mkdirSync(taxisDir, { recursive: true });
        fs.writeFileSync(path.join(taxisDir, 'repo.txc'), buildSyntheticTaxcV2([
            { tag: 'HEAD', payload: buildHeadSectionPayload('refs/heads/main') },
        ]));
        fs.writeFileSync(
            path.join(taxisDir, 'daemon.json'),
            JSON.stringify({
                pid: process.pid,
                transport: 'tcp',
                endpoint: `127.0.0.1:${addr.port}`,
                token_hex: 'deadbeefcafebabe',
                manages_async_audit: true,
                started_at_ms: Date.now(),
            }),
        );

        const meta = readTaxisDaemonMeta(tmp);
        assert.strictEqual(meta?.token_hex, 'deadbeefcafebabe');

        const client = new PraxisGitClient(tmp, { taxisBinPath: '' });
        const bridge = client.probeDaemonReadiness();
        assert.strictEqual(bridge.ready, true);
        assert.strictEqual(bridge.layout, 'taxis-native');
        assert.strictEqual(bridge.persistentDaemon?.endpoint, `127.0.0.1:${addr.port}`);

        const receipt = await client.forwardDaemonRequest({ type: 'Status' });
        assert.deepStrictEqual(receipt, { ok: true, command: 'status', cache_hit: true });

        const auditStatus = await client.forwardDaemonRequest({ type: 'QueryAuditStatus' });
        assert.deepStrictEqual(auditStatus, {
            type: 'AuditStatus',
            payload: { active: true, paused: false, queued_jobs: 0 },
        });
        assert.strictEqual(receivedFrames.length, 4);
        assert.deepStrictEqual(receivedFrames[0], { type: 'HelloAuth', payload: { token: 'deadbeefcafebabe' } });
        assert.deepStrictEqual(receivedFrames[1], { type: 'Status' });
        assert.deepStrictEqual(receivedFrames[2], { type: 'HelloAuth', payload: { token: 'deadbeefcafebabe' } });
        assert.deepStrictEqual(receivedFrames[3], { type: 'QueryAuditStatus' });
    } finally {
        await new Promise<void>((resolve) => server.close(() => resolve()));
        fs.rmSync(tmp, { recursive: true, force: true });
    }
});

test('resolveTaxisBinaryPath searches release, release-compact, debug, and dist/ fallbacks', () => {
    const tmpTarget = fs.mkdtempSync(path.join(os.tmpdir(), 'fgt-ts-bin-'));
    const prevTarget = process.env.CARGO_TARGET_DIR;
    const prevBin = process.env.TAXIS_BIN;
    delete process.env.TAXIS_BIN;
    process.env.CARGO_TARGET_DIR = tmpTarget;
    try {
        const suffix = process.platform === 'win32' ? '.exe' : '';
        const slimPath = path.join(tmpTarget, 'dist', `taxis-slim${suffix}`);
        fs.mkdirSync(path.dirname(slimPath), { recursive: true });
        fs.writeFileSync(slimPath, '');
        assert.strictEqual(resolveTaxisBinaryPath(), slimPath);

        const astPath = path.join(tmpTarget, 'dist', `taxis-ast${suffix}`);
        fs.writeFileSync(astPath, '');
        assert.strictEqual(resolveTaxisBinaryPath(), astPath);

        const debugPath = path.join(tmpTarget, 'debug', `taxis${suffix}`);
        fs.mkdirSync(path.dirname(debugPath), { recursive: true });
        fs.writeFileSync(debugPath, '');
        assert.strictEqual(resolveTaxisBinaryPath(), debugPath);

        const compactPath = path.join(tmpTarget, 'release-compact', `taxis${suffix}`);
        fs.mkdirSync(path.dirname(compactPath), { recursive: true });
        fs.writeFileSync(compactPath, '');
        assert.strictEqual(resolveTaxisBinaryPath(), compactPath);

        const releasePath = path.join(tmpTarget, 'release', `taxis${suffix}`);
        fs.mkdirSync(path.dirname(releasePath), { recursive: true });
        fs.writeFileSync(releasePath, '');
        assert.strictEqual(resolveTaxisBinaryPath(), releasePath);
    } finally {
        if (prevTarget === undefined) delete process.env.CARGO_TARGET_DIR;
        else process.env.CARGO_TARGET_DIR = prevTarget;
        if (prevBin === undefined) delete process.env.TAXIS_BIN;
        else process.env.TAXIS_BIN = prevBin;
        fs.rmSync(tmpTarget, { recursive: true, force: true });
    }
});

test('verifyPreReviewZone enforces Rust fg-gate parity for safety, errors, loop allocs, and reserved paths', () => {
    const verdict = verifyPreReviewZone([
        { path: '.taxis/repo.txc', mode: GIT_FILE_MODE.REGULAR, content: 'abc' },
        {
            path: 'crates/a/src/lib.rs',
            mode: GIT_FILE_MODE.REGULAR,
            content: 'pub fn f(xs: &[u8]) {\n    unsafe { ptr::read(xs.as_ptr()); }\n    panic!("x");\n    for x in xs {\n        let _v = vec![x];\n    }\n}\n',
        },
        { path: 'crates/a/src/clean.rs', mode: GIT_FILE_MODE.REGULAR, content: 'pub fn ok() {\n    // SAFETY: pointer is aligned and valid.\n    unsafe { let _ = 1; }\n}\n' },
        { path: 'crates/a/tests/unit.rs', mode: GIT_FILE_MODE.REGULAR, content: '#[test]\nfn t() { let _ = Some(1).unwrap(); }\n' },
        { path: 'sub/mod', mode: GIT_FILE_MODE.GITLINK, content: 'not-a-40-hex-oid' },
        { path: 'assets/raw.bin', mode: GIT_FILE_MODE.REGULAR, content: Buffer.from([0, 1, 2, 0xff]) },
    ]);
    assert.strictEqual(verdict.passed, false);
    assert.strictEqual(verdict.shouldEscalateToL3A, true);
    assert.ok(verdict.violations.some((v) => v.includes('FGT-GAT-001:') && v.includes('.taxis/repo.txc')));
    assert.ok(verdict.violations.some((v) => v.includes('FGT-SAF-001:') && v.includes('crates/a/src/lib.rs')));
    assert.ok(verdict.violations.some((v) => v.includes('FGT-ERR-001:') && v.includes('crates/a/src/lib.rs')));
    assert.ok(verdict.violations.some((v) => v.includes('FGT-PRF-001:') && v.includes('crates/a/src/lib.rs')));
    assert.ok(verdict.violations.some((v) => v.includes('FGT-GAT-001:') && v.includes('sub/mod')));
    assert.strictEqual(verdict.violations.some((v) => v.includes('clean.rs') || v.includes('unit.rs') || v.includes('raw.bin')), false);
});
