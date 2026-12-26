/**
 * Module: Unit Test — Function Cohesion & Execution Skeleton Discovery
 * File Path: tests/unit/intelligence/validate-function-cohesion-skeleton.test.ts
 * Architecture Role: Validates detection of intra-file responsibility aggregation (ARCH-BLR-001)
 *   and execution skeleton / strategy pattern opportunities (ARCH-SKL-001).
 * Dependencies & Triggers: Consumes vitest and analyzeFunctionCohesionAndSkeleton;
 *   executed via `vitest run` or `test-parallel` filter `validate-function-cohesion-skeleton`.
 * Responsibilities: Assert Jaccard token overlap for blurred boundaries, verify shared
 *   prologue/epilogue matching for strategy extraction, and check false positive resistance.
 * Exit Semantics & Design Rationale: Pure in-memory unit assertions; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    analyzeFunctionCohesionAndSkeleton,
    type ComplexFunctionDescriptor,
} from '../../../src/core/intelligence/function-cohesion-skeleton';

describe('Function Cohesion & Execution Skeleton Discovery Suite', () => {
    it('detects blurred boundaries and low cohesion (ARCH-BLR-001) for disparate functions', () => {
        const fns: ComplexFunctionDescriptor[] = [
            {
                name: 'authenticateUserToken',
                startLine: 1,
                endLine: 25,
                cc: 12,
                lines: [
                    'export function authenticateUserToken(jwt: string, secretKey: string, db: DatabaseSession) {',
                    '  const decoded = crypto.verify(jwt, secretKey);',
                    '  if (!decoded) throw new AuthError("invalid token");',
                    '  const user = db.findUser(decoded.userId);',
                    '  if (user.isSuspended) throw new AccountLocked();',
                    '  return user.permissions;',
                    '}',
                ],
            },
            {
                name: 'renderParticleMesh',
                startLine: 30,
                endLine: 60,
                cc: 12,
                lines: [
                    'export function renderParticleMesh(vertexBuffer: Float32Array, shader: GLShader, matrix: Mat4) {',
                    '  gl.bindBuffer(gl.ARRAY_BUFFER, vertexBuffer);',
                    '  gl.useProgram(shader.program);',
                    '  gl.uniformMatrix4fv(shader.u_matrix, false, matrix);',
                    '  gl.drawArrays(gl.TRIANGLES, 0, vertexBuffer.length / 3);',
                    '}',
                ],
            },
        ];

        const result = analyzeFunctionCohesionAndSkeleton('src/mixed_god_file.ts', fns);
        const blrIssue = result.issues.find((issue) => issue.rule === 'ARCH-BLR-001');
        expect(blrIssue).toBeDefined();
        expect(blrIssue?.message).toContain('authenticateUserToken');
        expect(blrIssue?.message).toContain('renderParticleMesh');
        expect(result.disjointPairs).toHaveLength(1);
    });

    it('avoids false positive ARCH-BLR-001 on cohesive domain functions', () => {
        const cohesiveFns: ComplexFunctionDescriptor[] = [
            {
                name: 'calculateCartSubtotal',
                startLine: 1,
                endLine: 20,
                cc: 10,
                lines: [
                    'function calculateCartSubtotal(cart: Cart, discounts: DiscountMap) {',
                    '  let total = 0;',
                    '  for (const item of cart.items) {',
                    '    const discount = discounts.get(item.id) || 0;',
                    '    total += item.price * item.quantity * (1 - discount);',
                    '  }',
                    '  return total;',
                    '}',
                ],
            },
            {
                name: 'calculateCartTaxes',
                startLine: 25,
                endLine: 45,
                cc: 10,
                lines: [
                    'function calculateCartTaxes(cart: Cart, taxRate: number) {',
                    '  let taxTotal = 0;',
                    '  for (const item of cart.items) {',
                    '    taxTotal += item.price * item.quantity * taxRate;',
                    '  }',
                    '  return taxTotal;',
                    '}',
                ],
            },
        ];

        const result = analyzeFunctionCohesionAndSkeleton(
            'src/domain/cart_pricing.ts',
            cohesiveFns,
        );
        const blrIssue = result.issues.find((issue) => issue.rule === 'ARCH-BLR-001');
        expect(blrIssue).toBeUndefined();
    });

    it('detects shared prologue/epilogue execution skeletons (ARCH-SKL-001)', () => {
        const skeletonFns: ComplexFunctionDescriptor[] = [
            {
                name: 'handleSyncPayment',
                startLine: 1,
                endLine: 35,
                cc: 11,
                lines: [
                    'async function handleSyncPayment(req: Request) {',
                    '  validateRequest(req);',
                    '  const span = telemetry.startSpan("payment");',
                    '  // Specific body A',
                    '  const gatewayRes = await stripe.charge(req.amount);',
                    '  span.recordStatus("ok");',
                    '  telemetry.endSpan(span);',
                    '  return gatewayRes;',
                    '}',
                ],
            },
            {
                name: 'handleAsyncPayment',
                startLine: 40,
                endLine: 75,
                cc: 11,
                lines: [
                    'async function handleAsyncPayment(req: Request) {',
                    '  validateRequest(req);',
                    '  const span = telemetry.startSpan("payment");',
                    '  // Specific body B',
                    '  const kafkaRes = await eventBus.publish("payment_queue", req);',
                    '  span.recordStatus("ok");',
                    '  telemetry.endSpan(span);',
                    '  return kafkaRes;',
                    '}',
                ],
            },
        ];

        const result = analyzeFunctionCohesionAndSkeleton(
            'src/services/payment_orchestrator.ts',
            skeletonFns,
        );
        const sklIssue = result.issues.find((issue) => issue.rule === 'ARCH-SKL-001');
        expect(sklIssue).toBeDefined();
        expect(result.skeletonCandidates.length).toBeGreaterThanOrEqual(1);
        expect(sklIssue?.suggestion?.toLowerCase()).toContain('template method');
    });

    it('exempts parent-child helper pairs with high overlap coefficient from ARCH-BLR-001', () => {
        const orchestratorLines = [
            'export function orchestrateCompilation(target: string, flags: FlagMap, ast: AstRoot, emitter: Emitter) {',
            '  const symbols = collectSymbols(ast);',
            '  const types = resolveTypes(symbols);',
            '  const ir = buildIntermediateRepresentation(types, flags);',
            '  const optimized = runOptimizationPasses(ir, flags);',
            '  const output = emitter.emitBinary(optimized, target);',
            '  return output;',
            '}',
        ];
        const helperLines = [
            'function runOptimizationPasses(ir: IntermediateRep, flags: FlagMap) {',
            '  if (flags.has("opt-dce")) ir.eliminateDeadCode();',
            '  if (flags.has("opt-inline")) ir.inlineFunctions();',
            '  return ir;',
            '}',
        ];

        const fns: ComplexFunctionDescriptor[] = [
            {
                name: 'orchestrateCompilation',
                startLine: 1,
                endLine: 40,
                cc: 14,
                lines: orchestratorLines,
            },
            {
                name: 'runOptimizationPasses',
                startLine: 45,
                endLine: 65,
                cc: 13,
                lines: helperLines,
            },
        ];

        const result = analyzeFunctionCohesionAndSkeleton('src/compiler.ts', fns);
        const blrIssue = result.issues.find((issue) => issue.rule === 'ARCH-BLR-001');
        expect(blrIssue).toBeUndefined();
    });
});
