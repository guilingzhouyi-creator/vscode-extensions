/**
 * Module: Unit Tests — Python Modernization Rule Key Points
 * File Path: tests/unit/quality/lang-python-modern.test.ts
 * Architecture Role: Integration suite for the `python-modern` analyzer verifying positive hits
 *   on legacy Python idioms and zero false positives on modern Python equivalents or decoys.
 * Dependencies & Triggers: Vitest unit suite; loads built `dist/api` (`scan`).
 * Responsibilities:
 *   1. Assert legacy `PYM-{PATH,RAISE,DEFAULT,ASYNC,FSTRING,OPEN}-001` fire on legacy fixtures;
 *   2. Assert typing/dataclass/import rules (`PYM-{IMPORT,SLOTS,GENERIC,ABC,DATETIME,UNION}-001`) fire;
 *   3. Assert modern twins, non-Python decoys, and edge cases stay completely silent.
 * Exit Semantics & Design Rationale: Uses isolated `os.tmpdir()` workspaces cleaned in `finally`.
 */

import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const requireFromHere = createRequire(import.meta.url);
const { scan } = requireFromHere('../../../dist/api') as typeof import('../../../src/api');

const SANDBOX_ROOT = fs.realpathSync(os.tmpdir());

const LEGACY = [
    '"""Module docstring."""',
    'import os',
    'import time',
    '',
    'import requests',
    '',
    '',
    'def read_config(path=[], name=None):',
    '    """Docstring."""',
    '    full = os.path.join("a", "b")',
    '    handle = open(full)',
    '    try:',
    '        return handle.read()',
    '    except OSError as exc:',
    '        raise RuntimeError("read failed")',
    '',
    '',
    'async def fetch(session):',
    '    """Docstring."""',
    '    time.sleep(1)',
    '    requests.get("https://x")',
    '    session.execute("SELECT 1")',
    '',
    '',
    'def render(name):',
    '    """Docstring."""',
    '    return "%s!" % name',
    '',
].join('\n');

const MODERN = [
    '"""Module docstring."""',
    'from pathlib import Path',
    '',
    '',
    'def read_config(path=None):',
    '    """Docstring."""',
    '    full = Path("a") / "b"',
    '    with full.open() as handle:',
    '        try:',
    '            return handle.read()',
    '        except OSError as exc:',
    '            raise RuntimeError("read failed") from exc',
    '',
    '',
    'async def fetch(session):',
    '    """Docstring."""',
    '    await asyncio.sleep(1)',
    '    await session.execute("SELECT 1")',
    '',
    '',
    'def render(name):',
    '    """Docstring."""',
    '    return f"{name}!"',
    '',
].join('\n');

const EDGE_CASES = [
    '"""Module docstring."""',
    'import asyncio',
    '',
    'async def handler(session):',
    '    """Docstring."""',
    '    await session.execute("SELECT 1")',
    '    session.get_bind()',
    '    try:',
    '        await asyncio.sleep(0)',
    '    except ValueError as exc:',
    '        raise  # deliberate re-raise',
    '    except OSError as exc:',
    '        raise RuntimeError(',
    '            "boom"',
    '        ) from exc',
    '    return None',
    '',
].join('\n');

const LEGACY_TYPING = [
    '"""Module docstring."""',
    'import os',
    'import requests',
    'import dataclasses',
    'from typing import List, Optional, Iterable, Union',
    '',
    'from datetime import datetime',
    '',
    '',
    '@dataclasses.dataclass',
    'class Job:',
    '    """Docstring."""',
    '',
    '    name: str',
    '',
    '',
    'def build():',
    '    """Docstring."""',
    '    rows: List[str] = []',
    '    handle: Optional[str] = None',
    '    created = datetime.now(timezone.utc)',
    '    alias = Union[str, int]',
    '    return rows, handle, created, alias',
    '',
].join('\n');

const MODERN_TYPING = [
    '"""Module docstring."""',
    'import dataclasses',
    'import os',
    '',
    'import requests',
    '',
    'from app.services import jobs',
    '',
    '',
    '@dataclasses.dataclass(frozen=True, slots=True)',
    'class Job:',
    '    """Docstring."""',
    '',
    '    name: str',
    '',
    '',
    'def build():',
    '    """Docstring."""',
    '    rows: list[str] = []',
    '    handle: str | None = None',
    '    created = datetime.now(datetime.UTC)',
    '    alias = str | int',
    '    return rows, handle, created, alias, jobs',
    '',
].join('\n');

describe('Python Modernization Rule Key Points', () => {
    it('flags legacy Python idioms and typing patterns while keeping modern equivalents and decoys silent', async () => {
        const root = fs.mkdtempSync(path.join(SANDBOX_ROOT, 'ar-pymod-'));
        try {
            const fixtures: Record<string, string> = {
                'legacy.py': LEGACY,
                'modern.py': MODERN,
                'edge_cases.py': EDGE_CASES,
                'legacy_typing.py': LEGACY_TYPING,
                'modern_typing.py': MODERN_TYPING,
                'decoy.ts': 'export const osPath = "os.path.join";\n',
                'ar.config.json': JSON.stringify({}),
            };
            for (const [rel, content] of Object.entries(fixtures)) {
                fs.writeFileSync(path.join(root, rel), content, 'utf8');
            }

            const report = await scan({
                root,
                configFile: path.join(root, 'ar.config.json'),
                include: ['**/*.py', '**/*.ts'],
                analyzers: ['python-modern'],
                cache: false,
                daemon: 'off',
                logLevel: 'silent',
                respectGitignore: false,
                workers: 1,
            });

            const byRule = (rule: string): string[] =>
                report.issues.filter((i) => i.rule === rule).map((i) => i.location.file);

            expect(byRule('PYM-PATH-001')).toEqual(['legacy.py']);
            expect(byRule('PYM-RAISE-001')).toEqual(['legacy.py']);
            expect(byRule('PYM-DEFAULT-001')).toEqual(['legacy.py']);
            expect(byRule('PYM-ASYNC-001').sort()).toEqual(['legacy.py', 'legacy.py', 'legacy.py']);
            expect(byRule('PYM-FSTRING-001')).toEqual(['legacy.py']);
            expect(byRule('PYM-OPEN-001')).toEqual(['legacy.py']);

            expect(report.issues.some((i) => i.location.file === 'modern.py')).toBe(false);
            expect(report.issues.some((i) => i.location.file === 'decoy.ts')).toBe(false);

            const typingHits = (rule: string): number =>
                report.issues.filter(
                    (i) => i.rule === rule && i.location.file === 'legacy_typing.py',
                ).length;
            expect(typingHits('PYM-IMPORT-001')).toBeGreaterThanOrEqual(1);
            expect(typingHits('PYM-SLOTS-001')).toBe(1);
            expect(typingHits('PYM-GENERIC-001')).toBe(1);
            expect(typingHits('PYM-ABC-001')).toBe(1);
            expect(typingHits('PYM-DATETIME-001')).toBe(1);
            expect(typingHits('PYM-UNION-001')).toBe(2);

            expect(report.issues.some((i) => i.location.file === 'modern_typing.py')).toBe(false);
            expect(report.issues.filter((i) => i.location.file === 'edge_cases.py')).toEqual([]);
        } finally {
            fs.rmSync(root, { recursive: true, force: true, maxRetries: 6, retryDelay: 40 });
        }
    });
});
