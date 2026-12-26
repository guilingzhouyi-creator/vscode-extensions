/**
 * Module: Unit Tests — Marker Scope (vocabulary listing vs applied tag)
 * File Path: tests/unit/quality/marker-scope.test.ts
 * Architecture Role: Pins the boundary between vocabulary listings and applied tags.
 * Dependencies & Triggers: Vitest calls the shared marker-scope predicate.
 * Responsibilities: Check spaced and unspaced lists and tags next to comment delimiters.
 * Exit Semantics & Design Rationale: Both fixtures are needed because treating a comment opener
 *   as a list delimiter would exempt applied tags.
 */
import { expect, it } from 'vitest';
import { isVocabularyEnumeration } from '../../../src/core/governance/marker-scope';

/** The marker shape the predicate is exercised against, matching the jargon rules it serves. */
const MARKER_RE = /\b(?:wip|p[0-9]+|phase[\s_]*[0-9]+|st[\s_]*[0-9]+)\b/i;

/**
 * Samples: [line, expectExempt, why it must come out that way].
 * The first six are NEGATIVE samples - they must stay reported.
 */
const SAMPLES = [
    ['// wip: remove before release', false, 'applied tag directly after a // opener'],
    ['//WIP fix this', false, 'no space after the opener; the opener is not a delimiter'],
    ['   // p1 cleanup', false, 'applied phase tag'],
    ['// still wip', false, 'marker inside prose, not inside a list'],
    [' * wip handling', false, 'applied tag in a block comment'],
    ['/* wip */', false, 'bare block-comment tag, not a list'],
    ['pN/stN/phase N/wip', true, 'canonical vocabulary listing, unspaced'],
    ['jargon / WIP marker', true, 'listing with spaces around the slash'],
    ['// p1/stN/phase 2/wip', true, 'listing that begins right after the opener'],
    ['wip/p2/st3', true, 'marker first in the list'],
] as const;

it.each(SAMPLES)('%s has vocabulary scope %s (%s)', (line, expected) => {
    const match = MARKER_RE.exec(line);
    if (!match) throw new Error(`Fixture is missing a marker: ${line}`);
    expect(isVocabularyEnumeration(line, match.index, match[0])).toBe(expected);
});
