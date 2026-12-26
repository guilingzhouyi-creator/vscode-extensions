/**
 * Verifies the `rust-modern` and `gdscript-modern` modernization packs across
 * canonical hits, commented/quoted/modern negative fixtures, cross-extension scoping,
 * and default opt-in behavior.
 */
import * as fs from 'node:fs';
import { createRequire } from 'node:module';
import * as os from 'node:os';
import * as path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import type { Issue } from '../../../src/core/types';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const RUST_RULE_IDS = [
    'RSM-TRY-001',
    'RSM-EXTERN-001',
    'RSM-MACRO-001',
    'RSM-STR-001',
    'RSM-CLONE-001',
    'RSM-UNWRAP-001',
    'RSM-FORMAT-001',
];

const GDSCRIPT_RULE_IDS = [
    'GDM-YIELD-001',
    'GDM-EXPORT-001',
    'GDM-ONREADY-001',
    'GDM-TOOL-001',
    'GDM-POOL-001',
    'GDM-CONNECT-001',
    'GDM-RPC-001',
];

const RUST_POSITIVE = [
    'extern crate serde;',
    '',
    '#[macro_use]',
    'mod macros;',
    '',
    'fn parse(input: &String) -> Result<u32, Error> {',
    '    let value = try!(input.trim().parse::<u32>());',
    '    let cached = cache.get(key).unwrap();',
    '    if a.clone() == b {',
    '        println!("{}", value);',
    '    }',
    '    Ok(value)',
    '}',
    '',
].join('\n');

const RUST_NEGATIVE = [
    '// extern crate commented;',
    '/* #[macro_use] inside a block comment */',
    'const TEXT: &str = "try!(x) and .unwrap()";',
    'fn borrow(s: &str) -> usize { s.len() }',
    'fn ok() -> Result<(), E> { do_it()?; Ok(()) }',
    'fn inline(v: u32) { println!("{v}"); }',
    'fn compare(a: &Foo, b: &Foo) -> bool { a == b }',
    '',
].join('\n');

const GDSCRIPT_POSITIVE = [
    'tool',
    'extends Node',
    '',
    'export(int) var speed = 10',
    'onready var sprite = $Sprite',
    '',
    'remote func hit():',
    '\tvar pool = PoolByteArray()',
    '\tyield(get_tree().create_timer(1.0), "timeout")',
    '\tbutton.connect("pressed", self, "_on_pressed")',
    '',
].join('\n');

const GDSCRIPT_NEGATIVE = [
    '# tool',
    '# export var x = 1',
    'var text = "yield(obj) and PoolByteArray"',
    'const NAME = "layout"',
    '@export var speed := 10',
    '@onready var sprite = $Sprite',
    'func _ready():',
    '\tawait get_tree().create_timer(1.0).timeout',
    '',
].join('\n');

const BOTH_PACKS: Record<string, { enabled: boolean }> = {
    'rust-modern': { enabled: true },
    'gdscript-modern': { enabled: true },
};

const createdRoots: string[] = [];

async function scanFixture(
    files: Record<string, string>,
    analyzers: Record<string, { enabled: boolean }>,
): Promise<Issue[]> {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ar-modern-packs-'));
    createdRoots.push(root);
    for (const [relPath, content] of Object.entries(files)) {
        const fullPath = path.join(root, relPath);
        fs.mkdirSync(path.dirname(fullPath), { recursive: true });
        fs.writeFileSync(fullPath, content, 'utf8');
    }
    const configFile = path.join(root, 'auto-refactor.config.json');
    fs.writeFileSync(configFile, JSON.stringify({ include: ['**/*'], analyzers }, null, 2));
    const report = await scan({ root, configFile, logLevel: 'silent', cache: false });
    return report.issues.filter(
        (issue) => issue.rule.startsWith('RSM-') || issue.rule.startsWith('GDM-'),
    );
}

function ruleIds(issues: Issue[]): string[] {
    return [...new Set(issues.map((issue) => issue.rule))].sort();
}

afterAll(() => {
    for (const root of createdRoots) {
        fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
    }
});

describe('rust-modern and gdscript-modern packs', () => {
    it('fires all seven rust-modern rules on canonical shapes', async () => {
        const hits = await scanFixture({ 'src/main.rs': RUST_POSITIVE }, BOTH_PACKS);
        expect(ruleIds(hits)).toEqual([...RUST_RULE_IDS].sort());
    });

    it('keeps rust comments, strings, and modern call sites silent', async () => {
        const silent = await scanFixture({ 'src/negative.rs': RUST_NEGATIVE }, BOTH_PACKS);
        expect(silent.map((issue) => `${issue.rule}:${issue.location.start.line}`)).toEqual([]);
    });

    it('fires all seven gdscript-modern rules on Godot 3 shapes', async () => {
        const hits = await scanFixture({ 'src/player.gd': GDSCRIPT_POSITIVE }, BOTH_PACKS);
        expect(ruleIds(hits)).toEqual([...GDSCRIPT_RULE_IDS].sort());
    });

    it('keeps gdscript comments and Godot 4 forms silent', async () => {
        const silent = await scanFixture({ 'src/migrated.gd': GDSCRIPT_NEGATIVE }, BOTH_PACKS);
        expect(silent.map((issue) => `${issue.rule}:${issue.location.start.line}`)).toEqual([]);
    });

    it('isolates each pack to its own file extension', async () => {
        const crossed = await scanFixture(
            { 'src/rust-as-gd.gd': RUST_POSITIVE, 'src/gd-as-rs.rs': GDSCRIPT_POSITIVE },
            BOTH_PACKS,
        );
        expect(crossed.map((issue) => `${issue.rule}:${issue.location.file}`)).toEqual([]);
    });

    it('keeps both modernization packs disabled until declared in config', async () => {
        const off = await scanFixture(
            { 'src/main.rs': RUST_POSITIVE, 'src/player.gd': GDSCRIPT_POSITIVE },
            {},
        );
        expect(off).toEqual([]);
    });
});
