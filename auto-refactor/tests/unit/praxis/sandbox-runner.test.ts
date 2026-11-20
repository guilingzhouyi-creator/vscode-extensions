import { describe, expect, it } from 'vitest';
import { runInSandbox } from '../../../src/core/praxis/vfs/projection/sandbox-runner';

const command = process.execPath;
const cwd = process.cwd();

describe('Praxis command execution', () => {
    it('preserves argv boundaries and shell metacharacters as literal arguments', async () => {
        const args = ['hello world', 'A&B', '$HOME', ''];
        const result = await runInSandbox({
            command, cwd, args: ['-p', 'JSON.stringify(process.argv.slice(1))', '--', ...args],
        });
        expect(result).toMatchObject({ started: true, outcome: 'exited', exitCode: 0, signal: null });
        expect(JSON.parse(result.stdout)).toEqual(args);
    });

    it('bounds collected output while draining both pipes', async () => {
        const result = await runInSandbox({
            command, cwd, maxOutputBytes: 32,
            args: ['-e', 'process.stdout.write("a".repeat(50000));process.stderr.write("b".repeat(50000))'],
        });
        expect(result.success).toBe(true);
        expect(result.stdout).toBe('a'.repeat(32));
        expect(result.stderr).toBe('b'.repeat(32));
        expect(result.outputTruncated).toBe(true);
    });

    it('keeps the final diagnostics when both streams overflow', async () => {
        const result = await runInSandbox({
            command, cwd, maxOutputBytes: 16,
            args: ['-e', [
                'process.stdout.write("a".repeat(50000))',
                'process.stderr.write("b".repeat(50000))',
                'process.stdout.write("final output")',
                'process.stderr.write("final error")',
                'process.exitCode = 3',
            ].join(';')],
        });
        expect(result).toMatchObject({ exitCode: 3, outputTruncated: true });
        expect(result.stdout).toBe('aaaafinal output');
        expect(result.stderr).toBe('bbbbbfinal error');
    });

    it('rejects an already aborted request before running the command', async () => {
        const result = await runInSandbox({
            command, cwd, signal: AbortSignal.abort(), args: ['-p', '42'],
        });
        expect(result.outcome).toBe('cancelled');
        expect(result.success).toBe(false);
        expect(result.stdout).toBe('');
    });

    it.runIf(process.platform !== 'win32')('preserves an externally delivered termination signal', async () => {
        const result = await runInSandbox({
            command, cwd, args: ['-e', 'process.kill(process.pid, "SIGTERM");'],
        });
        expect(result).toMatchObject({
            started: true, outcome: 'signalled', success: false, signal: 'SIGTERM',
        });
    });

    it('reports a missing executable independently of its exit code', async () => {
        const result = await runInSandbox({ command: 'praxis-missing-test-executable', cwd });
        expect(result).toMatchObject({
            started: false, outcome: 'spawn-error', success: false, signal: null,
        });
    });
});
