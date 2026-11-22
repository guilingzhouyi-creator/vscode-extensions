/**
 * Module: Unit Test — Declarative Literal Policy Validation Suite
 * File Path: tests/unit/core/literal-policy-declarative.test.ts
 * Architecture Role: Validates that the declarative literal policy engine properly decouples
 *   AST predicates from hardcoded call argument tolerance, supporting both built-in defaults
 *   and custom configuration layers.
 * Dependencies & Triggers: Consumes vitest and src/core/policy/literal-policy-engine;
 *   executed via `vitest run` or `npm run validate-literal-policy-declarative`.
 * Responsibilities: Test base callee resolution, default policies (parseInt radix, slice/indexOf
 *   index 0), and custom declarative policy extensions.
 * Exit Semantics & Design Rationale: Pure in-memory unit tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    DEFAULT_TOLERATED_CALL_ARGUMENTS,
    extractBaseCallee,
    isCallArgumentToleratedByPolicy,
} from '../../../src/core/policy/literal-policy-engine';
import type { LiteralPolicyConfig } from '../../../src/core/types';

describe('Declarative Literal Policy Engine', () => {
    it('extracts base callee identifiers from method chains and padded strings', () => {
        expect(extractBaseCallee('parseInt')).toBe('parseInt');
        expect(extractBaseCallee('Number.parseInt')).toBe('parseInt');
        expect(extractBaseCallee('items.slice')).toBe('slice');
        expect(extractBaseCallee('ctx.scope.indexOf')).toBe('indexOf');
        expect(extractBaseCallee('   trimmed.call   ')).toBe('call');
    });

    it('enforces built-in default tolerance rules for parseInt, slice, and indexOf', () => {
        // parseInt radix: 2, 8, 10, 16 are tolerated at argument index 1
        expect(isCallArgumentToleratedByPolicy('parseInt', 1, 10)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('Number.parseInt', 1, 16)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('parseInt', 1, 2)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('parseInt', 1, 8)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('parseInt', 1, 3)).toBe(false);
        expect(isCallArgumentToleratedByPolicy('parseInt', 0, 10)).toBe(false);

        // slice / indexOf index 0
        expect(isCallArgumentToleratedByPolicy('slice', 0, 0)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('arr.slice', 0, 0)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('slice', 0, 1)).toBe(false);
        expect(isCallArgumentToleratedByPolicy('indexOf', 1, 0)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('str.indexOf', 1, 0)).toBe(true);
    });

    it('supports custom declarative policies layered on top of defaults', () => {
        const customPolicy: LiteralPolicyConfig = {
            toleratedCallArguments: {
                ...DEFAULT_TOLERATED_CALL_ARGUMENTS,
                setLogLevel: {
                    argIndex: 0,
                    allowedValues: ['debug', 'info', 'warn', 'error'],
                },
                clampScore: {
                    argIndex: 1,
                    allowedValues: [0, 100],
                },
            },
        };

        expect(isCallArgumentToleratedByPolicy('setLogLevel', 0, 'debug', customPolicy)).toBe(true);
        expect(
            isCallArgumentToleratedByPolicy('logger.setLogLevel', 0, 'fatal', customPolicy),
        ).toBe(false);
        expect(isCallArgumentToleratedByPolicy('clampScore', 1, 100, customPolicy)).toBe(true);
        expect(isCallArgumentToleratedByPolicy('clampScore', 1, 50, customPolicy)).toBe(false);
    });
});
