import { describe, expect, it } from 'vitest';
import {
    deriveLiteralWords,
    isNameExplainableByLiteral,
    splitNameWords,
} from '../../../src/core/naming/name-integrity';
import { isContentlessName, isWeldName } from '../../../src/utils/placeholder-names';

const literal = 'Approval Window Size';

describe('name integrity', () => {
    it('preserves literal word order and normalizes case', () => {
        expect(deriveLiteralWords(literal)).toEqual(['APPROVAL', 'WINDOW', 'SIZE']);
        expect(deriveLiteralWords('retry')).toEqual(['RETRY']);
    });

    it('splits identifiers into the same ordered words', () => {
        expect(splitNameWords('approvalWindowSize')).toEqual(['APPROVAL', 'WINDOW', 'SIZE']);
        expect(splitNameWords('retryCount')).toEqual(['RETRY', 'COUNT']);
    });

    it('accepts names that share all or some literal words and rejects unrelated names', () => {
        expect(isNameExplainableByLiteral('approvalWindowSize', literal)).toBe(true);
        expect(isNameExplainableByLiteral('windowSize', literal)).toBe(true);
        expect(isNameExplainableByLiteral('footerLabel', literal)).toBe(false);
    });

    it('accepts literal-bearing names without treating them as placeholders or welds', () => {
        expect(isWeldName('approvalWindowSize', literal)).toBe(false);
        expect(isWeldName('approvalWindow', 'Approval Window')).toBe(false);
        expect(isContentlessName('approvalWindowSize')).toBe(false);
    });
});
