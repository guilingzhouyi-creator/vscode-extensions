/**
 * Module: Verification Harness — fs Read Recorder Preload
 * File Path: scripts/lib/read-audit-hook.cts
 * Architecture Role: Counts file reads in the scanned process so the redundant-read guard
 *   can measure read amplification.
 * Dependencies & Triggers: The compiled CommonJS module loads through `NODE_OPTIONS=--require`.
 * Responsibilities:
 *   1. Wrap `fs.readFileSync` and `fs.promises.readFile` without changing their call contracts;
 *   2. Emit one row per distinct absolute path with read count and byte volume.
 * Exit Semantics & Design Rationale: Patch the mutable CommonJS `fs` export that the scan
 *   consumes. Record successful reads and let read failures propagate unchanged.
 */
import fs from 'node:fs';
import { resolve } from 'node:path';

interface ReadTotals {
    count: number;
    bytes: number;
}

const output = process.env.AR_READ_AUDIT_OUT;
const reads = new Map<string, ReadTotals>();
let active = output !== undefined && output !== '';

/**
 * Records a successful read when auditing is enabled.
 * @param file - Path or file descriptor passed to Node's read function.
 * @param result - Read result in the original requested encoding.
 */
function record(file: unknown, result: string | Buffer): void {
    if (!active) return;
    const key = resolve(String(file));
    const entry = reads.get(key) ?? { count: 0, bytes: 0 };
    entry.count += 1;
    entry.bytes += typeof result === 'string' ? Buffer.byteLength(result) : result.length;
    reads.set(key, entry);
}

const originalReadFileSync = fs.readFileSync;
// Parameters selects Node's combined overload; forwarding preserves the narrower overloads.
fs.readFileSync = function patchedReadFileSync(
    this: unknown,
    ...args: Parameters<typeof originalReadFileSync>
) {
    const result = originalReadFileSync.apply(this, args);
    record(args[0], result);
    return result;
} as typeof originalReadFileSync;

const originalReadFile = fs.promises.readFile;
fs.promises.readFile = async function patchedReadFile(
    this: unknown,
    ...args: Parameters<typeof originalReadFile>
) {
    const result = await originalReadFile.apply(this, args);
    record(args[0], result);
    return result;
} as typeof originalReadFile;

process.on('exit', () => {
    if (!active || !output) return;
    active = false;
    const rows = [...reads.entries()].map(([absPath, entry]) => ({
        path: absPath,
        count: entry.count,
        bytes: entry.bytes,
    }));
    fs.writeFileSync(output, JSON.stringify(rows), 'utf8');
});
