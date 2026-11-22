/**
 * Module: Unit Test — Multi-Tier Topology Cache & Cascade Invalidation
 * File Path: tests/unit/core/topology-cache.test.ts
 * Architecture Role: Integration and correctness verification suite for the multi-tier
 *   TopologyCacheManager dependency cache and cascade invalidation engine.
 * Dependencies & Triggers: Consumes vitest and TopologyCacheManager; executed via
 *   `vitest run` or `npm run validate-topology-cache`.
 * Responsibilities:
 *   1. Assert basic L1 store and lookup fresh retrieval and L2 promotion;
 *   2. Assert signature-invariant single-point invalidation (dependents stay cached);
 *   3. Assert signature-changed transitive reverse-dependency cascade invalidation;
 *   4. Assert isolation of sibling branches and telemetry metrics accuracy.
 * Exit Semantics & Design Rationale: Pure in-memory cache topology tests; zero disk I/O.
 */

import { describe, expect, it } from 'vitest';
import {
    TopologyCacheManager,
    computeContentHash,
} from '../../../src/core/scheduler/topology-cache-manager';

describe('TopologyCacheManager Suite', () => {
    it('supports L1 hits, content-hash misses, and L2-to-L1 promotion', () => {
        const cache = new TopologyCacheManager<{ astNodes: number }>(10);

        const fileA = 'src/models/user.ts';
        const hashA = computeContentHash('export interface User { id: string; }');
        const sigA = computeContentHash('User');

        cache.put(fileA, hashA, sigA, { astNodes: 15 });

        expect(cache.get(fileA, hashA)).toEqual({ astNodes: 15 });
        expect(cache.get(fileA, 'different_hash')).toBeUndefined();

        for (let i = 0; i < 15; i++) {
            cache.put(`src/dummy/file_${i}.ts`, `hash_${i}`, 'sig', { astNodes: i });
        }

        expect(cache.get(fileA, hashA)).toEqual({ astNodes: 15 });
    });

    it('isolates invalidation to modified file when signature is unchanged', () => {
        const cache = new TopologyCacheManager<{ role: string }>(50);

        const fileRepo = 'src/repo/user-repo.ts';
        const fileService = 'src/service/user-service.ts';
        const fileCtrl = 'src/controller/user-controller.ts';

        cache.recordDependency(fileService, fileRepo);
        cache.recordDependency(fileCtrl, fileService);

        cache.put(fileRepo, 'repo_hash_v1', 'repo_sig_v1', { role: 'repo' });
        cache.put(fileService, 'service_hash_v1', 'service_sig_v1', { role: 'service' });
        cache.put(fileCtrl, 'ctrl_hash_v1', 'ctrl_sig_v1', { role: 'controller' });

        const invalidated = cache.invalidateSubtree(fileRepo, false);

        expect(invalidated).toEqual([fileRepo.toLowerCase()]);
        expect(cache.get(fileRepo, 'repo_hash_v1')).toBeUndefined();
        expect(cache.get(fileService, 'service_hash_v1')).toEqual({ role: 'service' });
        expect(cache.get(fileCtrl, 'ctrl_hash_v1')).toEqual({ role: 'controller' });
    });

    it('cascades invalidation transitively on signature change while preserving siblings', () => {
        const cache = new TopologyCacheManager<{ id: string }>(50);

        const repo = 'src/core/repo.ts';
        const serviceA = 'src/services/service-a.ts';
        const viewA = 'src/views/view-a.ts';
        const serviceB = 'src/services/service-b.ts';
        const viewB = 'src/views/view-b.ts';
        const authUtil = 'src/auth/auth-util.ts';
        const authGuard = 'src/auth/auth-guard.ts';

        cache.recordDependency(serviceA, repo);
        cache.recordDependency(viewA, serviceA);
        cache.recordDependency(serviceB, repo);
        cache.recordDependency(viewB, serviceB);
        cache.recordDependency(authGuard, authUtil);

        cache.put(repo, 'h_repo', 's_repo', { id: 'repo' });
        cache.put(serviceA, 'h_sa', 's_sa', { id: 'sa' });
        cache.put(viewA, 'h_va', 's_va', { id: 'va' });
        cache.put(serviceB, 'h_sb', 's_sb', { id: 'sb' });
        cache.put(viewB, 'h_vb', 's_vb', { id: 'vb' });
        cache.put(authUtil, 'h_au', 's_au', { id: 'au' });
        cache.put(authGuard, 'h_ag', 's_ag', { id: 'ag' });

        const invalidated = cache.invalidateSubtree(serviceA, true);

        expect(invalidated).toContain(serviceA.toLowerCase());
        expect(invalidated).toContain(viewA.toLowerCase());
        expect(invalidated).toHaveLength(2);

        expect(cache.get(serviceA, 'h_sa')).toBeUndefined();
        expect(cache.get(viewA, 'h_va')).toBeUndefined();

        expect(cache.get(repo, 'h_repo')).toEqual({ id: 'repo' });
        expect(cache.get(serviceB, 'h_sb')).toEqual({ id: 'sb' });
        expect(cache.get(viewB, 'h_vb')).toEqual({ id: 'vb' });
        expect(cache.get(authUtil, 'h_au')).toEqual({ id: 'au' });
        expect(cache.get(authGuard, 'h_ag')).toEqual({ id: 'ag' });
    });

    it('accurately tracks hit, miss, invalidation, and hitRatio telemetry metrics', () => {
        const cache = new TopologyCacheManager<number>(100);

        cache.put('a.ts', 'h1', 's1', 1);
        cache.get('a.ts', 'h1');
        cache.get('a.ts', 'wrong');
        cache.invalidateSubtree('a.ts', false);

        const metrics = cache.getMetrics();
        expect(metrics.totalHits).toBe(1);
        expect(metrics.totalMisses).toBe(1);
        expect(metrics.totalInvalidations).toBe(1);
        expect(metrics.hitRatio).toBe(0.5);
    });
});
