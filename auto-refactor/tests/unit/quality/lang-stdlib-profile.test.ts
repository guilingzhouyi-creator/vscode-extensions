/**
 * Verifies standard library & systems runtime profiling, the 6 STDLIB-* mission-critical rules
 * (positive and negative cases), and CAI 2.0 L5_INDEPENDENT evaluation.
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { StdlibAnalyzer } from '../../../src/analyzers/stdlib';
import { detectProjectProfile } from '../../../src/core/profiler/project-profiler';
import { evaluateProjectAutonomy } from '../../../src/core/scoring/autonomy-scorer';
import type { AnalyzerContext, FileMetric } from '../../../src/core/types';

const createdRoots: string[] = [];

function createTempDir(prefix: string): string {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
    createdRoots.push(dir);
    return dir;
}

function buildStdlibContext(filePath: string, content: string): AnalyzerContext {
    return {
        filePath,
        content,
        options: {},
        config: { analyzers: {}, archetype: 'stdlib' } as unknown as AnalyzerContext['config'],
        root: undefined as unknown as AnalyzerContext['root'],
        adapter: undefined as unknown as AnalyzerContext['adapter'],
    };
}

afterAll(() => {
    for (const root of createdRoots) {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('stdlib profile, mission-critical rules, and CAI 2.0 autonomy', () => {
    it('detects stdlib or systems_runtime archetype for no_std/no_core Cargo packages', () => {
        const tempDir = createTempDir('stdlib-profile-');
        fs.mkdirSync(path.join(tempDir, 'core', 'src'), { recursive: true });
        fs.writeFileSync(
            path.join(tempDir, 'Cargo.toml'),
            '[package]\nname = "sys-core"\nversion = "0.1.0"\n',
            'utf8',
        );
        fs.writeFileSync(
            path.join(tempDir, 'core', 'src', 'lib.rs'),
            '#![no_std]\n#![no_core]\npub fn init() {}\n',
            'utf8',
        );

        const profile = detectProjectProfile(tempDir);
        expect(['systems_runtime', 'stdlib']).toContain(profile.archetype);
    });

    it('flags bare panics (STDLIB-PANIC-001) and allows Result returns', () => {
        const analyzer = new StdlibAnalyzer();
        const bad = analyzer.finalize(
            buildStdlibContext(
                'src/lib.rs',
                'pub fn calculate(x: i32) -> i32 {\n' +
                    '    if x < 0 {\n        panic!("negative input");\n    }\n' +
                    '    x * 2\n}\n',
            ),
        );
        const good = analyzer.finalize(
            buildStdlibContext(
                'src/lib.rs',
                "pub fn calculate(x: i32) -> Result<i32, &'static str> {\n" +
                    '    if x < 0 {\n        return Err("negative input");\n    }\n' +
                    '    Ok(x * 2)\n}\n',
            ),
        );

        expect(bad).toHaveLength(1);
        expect(bad[0].rule).toBe('STDLIB-PANIC-001');
        expect(good).toHaveLength(0);
    });

    it('flags implicit heap allocation in no_std (STDLIB-ALLOC-001) and allows stack buffers', () => {
        const analyzer = new StdlibAnalyzer();
        const bad = analyzer.finalize(
            buildStdlibContext(
                'src/core/mem.rs',
                '#![no_std]\npub fn allocate_item() {\n    let _b = Box::new(42);\n}\n',
            ),
        );
        const good = analyzer.finalize(
            buildStdlibContext(
                'src/core/mem.rs',
                '#![no_std]\npub fn allocate_item() {\n    let mut _buf = [0u8; 64];\n}\n',
            ),
        );

        expect(bad.some((issue) => issue.rule === 'STDLIB-ALLOC-001')).toBe(true);
        expect(good).toHaveLength(0);
    });

    it('flags unsafe without SAFETY proof (STDLIB-UNSAFE-001) and accepts documented unsafe', () => {
        const analyzer = new StdlibAnalyzer();
        const bad = analyzer.finalize(
            buildStdlibContext(
                'src/ptr.rs',
                'pub fn deref(p: *const u32) -> u32 {\n    unsafe {\n        *p\n    }\n}\n',
            ),
        );
        const good = analyzer.finalize(
            buildStdlibContext(
                'src/ptr.rs',
                'pub fn deref(p: *const u32) -> u32 {\n' +
                    '    // SAFETY: caller guarantees pointer is aligned and non-null\n' +
                    '    unsafe {\n        *p\n    }\n}\n',
            ),
        );

        expect(bad.some((issue) => issue.rule === 'STDLIB-UNSAFE-001')).toBe(true);
        expect(good).toHaveLength(0);
    });

    it('flags short-circuit crypto comparison (STDLIB-CONST-001) and allows XOR accumulator', () => {
        const analyzer = new StdlibAnalyzer();
        const bad = analyzer.finalize(
            buildStdlibContext(
                'src/crypto/token.rs',
                'pub fn verify_signature(a: &[u8], b: &[u8]) -> bool {\n' +
                    '    for i in 0..a.len() {\n        if a[i] != b[i] { return false; }\n    }\n' +
                    '    true\n}\n',
            ),
        );
        const good = analyzer.finalize(
            buildStdlibContext(
                'src/crypto/token.rs',
                'pub fn verify_signature(a: &[u8], b: &[u8]) -> bool {\n' +
                    '    let mut acc = 0u8;\n    for i in 0..a.len() {\n' +
                    '        acc |= a[i] ^ b[i];\n    }\n    acc == 0\n}\n',
            ),
        );

        expect(bad.some((issue) => issue.rule === 'STDLIB-CONST-001')).toBe(true);
        expect(good).toHaveLength(0);
    });

    it('flags unbounded recursion (STDLIB-RECURSION-001) and allows depth-bounded recursion', () => {
        const analyzer = new StdlibAnalyzer();
        const bad = analyzer.finalize(
            buildStdlibContext(
                'src/algorithm/tree.rs',
                'pub fn compute_depth(node: &Node) -> usize {\n    1 + compute_depth(node.left)\n}\n',
            ),
        );
        const good = analyzer.finalize(
            buildStdlibContext(
                'src/algorithm/tree.rs',
                'pub fn compute_depth(node: &Node, depth: usize) -> Result<usize, ()> {\n' +
                    '    if depth > 64 { return Err(()); }\n' +
                    '    Ok(1 + compute_depth(node.left, depth + 1)?)\n}\n',
            ),
        );

        expect(bad.some((issue) => issue.rule === 'STDLIB-RECURSION-001')).toBe(true);
        expect(good).toHaveLength(0);
    });

    it('flags platform cfg lacking compile_error fallback (STDLIB-PORT-001)', () => {
        const analyzer = new StdlibAnalyzer();
        const bad = analyzer.finalize(
            buildStdlibContext(
                'src/sys/os.rs',
                '#[cfg(target_os = "linux")]\npub fn get_clock() -> u64 { 0 }\n',
            ),
        );
        const good = analyzer.finalize(
            buildStdlibContext(
                'src/sys/os.rs',
                '#[cfg(target_os = "linux")]\npub fn get_clock() -> u64 { 0 }\n' +
                    '#[cfg(not(target_os = "linux"))]\ncompile_error!("Target OS is not supported");\n',
            ),
        );

        expect(bad.some((issue) => issue.rule === 'STDLIB-PORT-001')).toBe(true);
        expect(good).toHaveLength(0);
    });

    it('quantifies a self-contained no_std crate as L5_INDEPENDENT in CAI 2.0', () => {
        const tempDir = createTempDir('stdlib-cai-');
        fs.writeFileSync(
            path.join(tempDir, 'Cargo.toml'),
            '[package]\nname = "standalone-core"\nversion = "1.0.0"\n',
            'utf8',
        );

        const files: FileMetric[] = [
            {
                file: 'src/lib.rs',
                lines: 300,
                nonBlankLines: 300,
                functions: 1,
                maxNestingDepth: 1,
                topLevelDeclarations: 1,
                exportedSymbols: 1,
            },
            {
                file: 'src/crypto.rs',
                lines: 400,
                nonBlankLines: 400,
                functions: 1,
                maxNestingDepth: 1,
                topLevelDeclarations: 1,
                exportedSymbols: 1,
            },
            {
                file: 'src/alloc_pool.rs',
                lines: 500,
                nonBlankLines: 500,
                functions: 1,
                maxNestingDepth: 1,
                topLevelDeclarations: 1,
                exportedSymbols: 1,
            },
        ];
        const contents = new Map<string, string>([
            ['src/lib.rs', '#![no_std]\npub fn run() {}'],
            ['src/crypto.rs', '#![no_std]\npub fn hash() {}'],
            ['src/alloc_pool.rs', '#![no_std]\npub fn pool() {}'],
        ]);

        const result = evaluateProjectAutonomy(
            files,
            [],
            { root: tempDir } as unknown as AnalyzerContext['config'],
            contents,
        );
        expect(result.grade).toBe('L5_INDEPENDENT');
        expect(result.dimensions.effectiveLocAutonomy).toBeGreaterThanOrEqual(99.0);
        expect(result.dimensions.effectiveLocAutonomy).toBeLessThan(100.0);
        expect(result.dimensions.supplyChainResilience).toBeGreaterThanOrEqual(99.0);
        expect(result.dimensions.supplyChainResilience).toBeLessThan(100.0);
        expect(result.compositeAutonomyIndex).toBeGreaterThanOrEqual(95.0);
        expect(result.supplyChain.hasLockfile).toBe(false);
        expect(result.supplyChain.directDependencies).toBe(0);
    });
});
