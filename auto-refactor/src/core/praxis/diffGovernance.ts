/**
 * Module: Core Engine — Praxis Diff Governance Subsystem Facade
 * File Path: src/core/praxis/diffGovernance.ts
 * Architecture Role: Primary service interface and facade for the Praxis Diff review
 *   and governance subsystem, orchestrating semantic enrichment, Layer 1 rule evaluation,
 *   threshold verification, and merge gate decisions.
 * Dependencies & Triggers: Consumes contracts and defaults from ./index; consumes SemanticGraph
 *   and defaultPyramidEvaluator; consumed by external Praxis development teams.
 * Responsibilities: Provide interface-driven diff inspection, AST/LSP context enrichment,
 *   backward dependency impact calculation, and unified issue aggregation.
 * Exit Semantics & Design Rationale: Interface-first design ensures long-term API stability
 *   for Praxis cells without breaking changes or tight coupling to internal AST implementations.
 */

import type { DiffInput, Issue } from '../types';
import type {
    PraxisCardContext,
    PraxisEnrichedContext,
    PraxisPluginHooks,
    PraxisVerdict,
    ReviewDiffHunk,
} from './contracts';
import {
    DefaultPraxisAttributionResolver,
    DefaultPraxisHumanFaceStorage,
    DefaultPraxisRollbackGatekeeper,
    DefaultPraxisThresholdPolicy,
} from './defaults';
import { SemanticPraxisContextEnricher } from './semantic-enricher';
import { SemanticGraph } from '../semantic/semanticGraph';
import { defaultPyramidEvaluator } from '../rules/universal-hierarchy/layer1Evaluator';
import { defaultPerformanceEvaluator } from '../rules/universal-hierarchy/performanceRules';
import { defaultDataArchitectureEvaluator } from '../intelligence/dataArchitecture';
import { defaultTestModernityEvaluator, isTestFilePath } from '../intelligence/testModernity';
import { defaultSemanticAdapterRegistry } from '../semantic/adapters/registry';
import { defaultMetaArchitectureEvaluator, SemanticArchitectureGraph } from '../architecture';
import { evaluatePatchQuality, type PatchQualityResult } from '../scoring/patch-quality';
import { computeDetailedHunks } from '../diff/edit-diff';
import {
    buildThreeTierTopologicalDiff,
    formatUnifiedDiff,
    toAgentUnifiedPatch,
    type ThreeTierTopologicalDiff,
} from './diff-topology';

export * from './diff-topology';

/**
 * Options configuring the Praxis diff governance execution.
 */
export interface PraxisGovernanceOptions<TMeta = Record<string, unknown>> {
    /** Optional custom Praxis SPI plugin hooks */
    hooks?: PraxisPluginHooks<TMeta>;
    /** Pre-built or incremental SemanticGraph instance */
    graph?: SemanticGraph;
    /** Dynamic task card context */
    cardContext?: PraxisCardContext<TMeta>;
    /** Whether to run deep algorithmic and loop performance audit (default: true) */
    enablePerformanceAudit?: boolean;
    /** Whether to run data architecture and query governance audit (default: true) */
    enableDataArchitectureAudit?: boolean;
    /** Whether to run test modernity and contract coverage audit (default: true) */
    enableTestModernityAudit?: boolean;
    /** Whether to run semantic architecture & meta-architecture audit (default: true) */
    enableArchitectureAudit?: boolean;
    /** Whether to evaluate patch quality and eight-pillar quantification (default: true) */
    enablePatchQuality?: boolean;
    /** Whether diff is targeting engine self-repo */
    isSelfRepo?: boolean;
    /** Minimum EMTD threshold (default: 100) */
    minTestEmtd?: number;
    /** Minimum CBCR threshold (default: 0.70) */
    minTestCbcr?: number;
    /** Whether test integrity issues (e.g. TST-TAU-001) are fatal errors (default: true) */
    testIntegrityFatal?: boolean;
}

/**
 * Composite governance report delivered to Praxis review cells.
 */
export interface PraxisDiffGovernanceResult {
    /** Rich review diff hunks with AST and impact closure metadata */
    hunks: ReviewDiffHunk[];
    /** Quality, architecture, and security issues detected */
    issues: Issue[];
    /** Consolidated merge gate verdict */
    verdict: PraxisVerdict;
    /** Aggregated backward impact summary across all changed symbols */
    impactSummary: {
        totalImpactedFiles: number;
        affectedFiles: string[];
        /** Observed topology is bounded; absent observations remain unknown. */
        completeness?: 'unknown' | 'partial';
    };
    /** Patch quality evaluation score and eight-pillar breakdown */
    patchQuality?: PatchQualityResult;
    /** Delta score resulting from this diff */
    deltaScore?: number;
    /** Three-Tier Topological Diff adhering to blueprint §2.1 */
    topologicalDiff?: ThreeTierTopologicalDiff;
    /** Standard unified diff patch consumable by git apply or autonomous agents */
    unifiedPatch?: string;
}

/**
 * Formal service interface exposed to the Praxis development team.
 */
export interface IPraxisDiffGovernanceService {
    /**
     * Conducts a comprehensive semantic-aware diff review for a given file change.
     */
    reviewDiff(
        input: DiffInput,
        options?: PraxisGovernanceOptions,
    ): Promise<PraxisDiffGovernanceResult>;

    /**
     * Enriches a series of raw diff hunks with semantic graph context and impact closures.
     */
    enrichHunks(filePath: string, hunks: ReviewDiffHunk[], graph?: SemanticGraph): ReviewDiffHunk[];

    /**
     * Creates a composite bundle of standard Praxis SPI hooks with SemanticGraph integration.
     */
    createHooks(graph?: SemanticGraph): PraxisPluginHooks;
}

/**
 * High-performance, interface-driven implementation of the Praxis Diff Governance Subsystem.
 */
export class PraxisDiffGovernanceService implements IPraxisDiffGovernanceService {
    /**
     * Creates standard Praxis hooks with semantic graph enrichment enabled.
     */
    public createHooks(graph?: SemanticGraph): PraxisPluginHooks {
        return {
            attributionResolver: new DefaultPraxisAttributionResolver(),
            contextEnricher: new SemanticPraxisContextEnricher(graph),
            thresholdPolicy: new DefaultPraxisThresholdPolicy(),
            humanStorage: new DefaultPraxisHumanFaceStorage(),
            rollbackGatekeeper: new DefaultPraxisRollbackGatekeeper(),
        };
    }

    /**
     * Enriches diff hunks using either the provided or newly populated graph.
     */
    public enrichHunks(
        filePath: string,
        hunks: ReviewDiffHunk[],
        graph?: SemanticGraph,
    ): ReviewDiffHunk[] {
        const enricher = new SemanticPraxisContextEnricher(graph);
        for (const hunk of hunks) {
            const context: PraxisEnrichedContext = enricher.enrichHunk(filePath, hunk);
            hunk.astContext = {
                enclosingSymbol: context.enclosingSymbol,
                symbolKind: context.symbolKind,
                scopeRange: context.scopeRange,
                impactFiles: context.impactFiles,
                impactCompleteness: context.impactCompleteness ?? 'unknown',
            };
        }
        return hunks;
    }

    /**
     * Executes the end-to-end diff governance review.
     */
    public async reviewDiff(
        input: DiffInput,
        options: PraxisGovernanceOptions = {},
    ): Promise<PraxisDiffGovernanceResult> {
        const filePath = input.filePath || 'workspace';
        const newContent = input.newContent;
        const graph = options.graph || new SemanticGraph();

        if (typeof newContent === 'string' && input.filePath) {
            await defaultSemanticAdapterRegistry.extractFileToGraph(filePath, newContent, graph);
        }

        const issues = this.collectStaticIssues(filePath, newContent, graph, options);
        const patchQuality = this.runPatchQualityAudit(
            filePath,
            input.oldContent ?? '',
            newContent,
            issues,
            options,
        );
        if (patchQuality?.gamingViolations?.length) issues.push(...patchQuality.gamingViolations);

        const enrichedHunks = this.enrichHunks(filePath, this.buildInitialHunks(input), graph);
        const hooks = options.hooks || this.createHooks(graph);
        const rawVerdict = await this.evaluateHunksVerdict(
            filePath,
            enrichedHunks,
            hooks.thresholdPolicy,
        );
        let verdict = this.resolveDiffVerdict(issues, rawVerdict, patchQuality, enrichedHunks);
        const affectedFiles = this.computeAggregatedImpact(enrichedHunks);
        const topologicalDiff = buildThreeTierTopologicalDiff({
            filePath,
            oldContent: input.oldContent,
            newContent,
            hunks: enrichedHunks,
            issues,
            graph,
            impactFiles: affectedFiles,
        });
        const unifiedPatch = this.resolveUnifiedPatch(input, newContent, enrichedHunks, filePath);
        verdict = this.applyLayer3Escalation(verdict, topologicalDiff);

        return {
            hunks: enrichedHunks,
            issues,
            verdict,
            impactSummary: {
                totalImpactedFiles: affectedFiles.length,
                affectedFiles,
                completeness:
                    enrichedHunks.length > 0 &&
                    enrichedHunks.every((hunk) => hunk.astContext?.impactCompleteness === 'partial')
                        ? 'partial'
                        : 'unknown',
            },
            patchQuality,
            deltaScore: patchQuality?.deltaScore ?? undefined,
            topologicalDiff,
            unifiedPatch,
        };
    }

    private collectStaticIssues(
        filePath: string,
        newContent: string | undefined,
        graph: SemanticGraph,
        options: PraxisGovernanceOptions,
    ): Issue[] {
        return [
            ...defaultPyramidEvaluator.evaluateAllLayer1(graph, { currentFilePath: filePath }),
            ...this.runPerformanceAudit(filePath, newContent, options),
            ...this.runDataArchAudit(filePath, newContent, graph, options),
            ...this.runTestModernityAudit(filePath, newContent, options),
            ...this.runArchitectureAudit(graph, options),
        ];
    }

    private mergeHunkReviewVerdict(
        hunk: ReviewDiffHunk,
        verdict: PraxisVerdict,
        baseViolations: string[],
    ): void {
        const prevViolations = hunk.reviewVerdict?.violations ?? [];
        const merged = Array.from(new Set(prevViolations.concat(baseViolations)));
        hunk.reviewVerdict = { ...verdict, violations: merged };
    }

    private resolveDiffVerdict(
        issues: Issue[],
        rawVerdict: PraxisVerdict,
        patchQuality: PatchQualityResult | undefined,
        enrichedHunks: ReviewDiffHunk[],
    ): PraxisVerdict {
        let verdict = this.resolveBlockingVerdict(issues, rawVerdict);
        if (patchQuality?.verdict === 'gaming_rejected') {
            verdict = {
                status: 'major_rework_needed',
                isMajorChange: true,
                shouldEscalateToL3A: true,
                violations: [
                    ...(verdict.violations || []),
                    'Anti-gaming violation: detected artificial metric manipulation.',
                ],
            };
        }
        if (verdict.status !== 'major_rework_needed') return verdict;
        const baseViolations = verdict.violations ?? [];
        for (const hunk of enrichedHunks) {
            this.mergeHunkReviewVerdict(hunk, verdict, baseViolations);
        }
        return verdict;
    }

    private resolveUnifiedPatch(
        input: DiffInput,
        newContent: string | undefined,
        enrichedHunks: ReviewDiffHunk[],
        filePath: string,
    ): string {
        if (input.oldContent !== undefined && newContent !== undefined) {
            return formatUnifiedDiff(input.oldContent, newContent, filePath);
        }
        return toAgentUnifiedPatch(enrichedHunks, filePath);
    }

    private applyLayer3Escalation(
        verdict: PraxisVerdict,
        topologicalDiff: ThreeTierTopologicalDiff,
    ): PraxisVerdict {
        if (!topologicalDiff.layer3.shouldEscalateToL3A || verdict.shouldEscalateToL3A) {
            return verdict;
        }
        return {
            ...verdict,
            shouldEscalateToL3A: true,
            violations: [
                ...(verdict.violations || []),
                ...topologicalDiff.layer3.escalationReasons,
            ],
        };
    }

    private runPatchQualityAudit(
        filePath: string,
        oldContent: string,
        newContent: string | undefined,
        issues: Issue[],
        options: PraxisGovernanceOptions,
    ): PatchQualityResult | undefined {
        const enabled = options.enablePatchQuality ?? true;
        if (!enabled || !newContent) {
            return undefined;
        }
        return evaluatePatchQuality({
            filePath,
            beforeContent: oldContent,
            afterContent: newContent,
            newIssues: issues,
        });
    }

    private runPerformanceAudit(
        filePath: string,
        newContent: string | undefined,
        options: PraxisGovernanceOptions,
    ): Issue[] {
        const enabled = options.enablePerformanceAudit ?? true;
        if (!enabled || !newContent) {
            return [];
        }
        return defaultPerformanceEvaluator.auditSource(filePath, newContent);
    }

    private runDataArchAudit(
        filePath: string,
        newContent: string | undefined,
        graph: SemanticGraph,
        options: PraxisGovernanceOptions,
    ): Issue[] {
        const enabled = options.enableDataArchitectureAudit ?? true;
        if (!enabled || !newContent) {
            return [];
        }
        return defaultDataArchitectureEvaluator.audit(filePath, newContent, graph);
    }

    private runTestModernityAudit(
        filePath: string,
        newContent: string | undefined,
        options: PraxisGovernanceOptions,
    ): Issue[] {
        const enabled = options.enableTestModernityAudit ?? true;
        if (!enabled || !newContent || !isTestFilePath(filePath)) {
            return [];
        }
        return defaultTestModernityEvaluator.auditTestSource(filePath, newContent, {
            minEmtd: options.minTestEmtd,
            minCbcr: options.minTestCbcr,
            strict: options.testIntegrityFatal ?? true,
        });
    }

    private runArchitectureAudit(graph: SemanticGraph, options: PraxisGovernanceOptions): Issue[] {
        const enabled = options.enableArchitectureAudit ?? true;
        if (!enabled) {
            return [];
        }
        const archGraph = SemanticArchitectureGraph.fromSemanticGraph(graph, {
            isSelfRepo: options.isSelfRepo,
        });
        return defaultMetaArchitectureEvaluator.evaluate(archGraph, {
            enforceHeadless: true,
            enforceCleanLayers: true,
            flagCrossDomainBypass: true,
            flagConfigHardcoding: true,
            flagGeneralizationLeak: true,
            flagSelfViolation: true,
            isSelfRepo: options.isSelfRepo,
        }).issues;
    }

    private async evaluateHunksVerdict(
        filePath: string,
        hunks: ReviewDiffHunk[],
        policy: PraxisPluginHooks['thresholdPolicy'],
    ): Promise<PraxisVerdict> {
        const activePolicy = policy || new DefaultPraxisThresholdPolicy();
        let highest: PraxisVerdict = {
            status: 'passed',
            isMajorChange: false,
            shouldEscalateToL3A: false,
        };

        for (const hunk of hunks) {
            const ctx: PraxisEnrichedContext = {
                enclosingSymbol: hunk.astContext?.enclosingSymbol,
                impactFiles: hunk.astContext?.impactFiles,
            };
            const hunkVerdict = await activePolicy.evaluateChange(filePath, hunk, ctx);
            hunk.reviewVerdict = hunkVerdict;
            if (hunkVerdict.status === 'major_rework_needed') {
                highest = hunkVerdict;
            } else if (hunkVerdict.status === 'minor_fix_needed' && highest.status === 'passed') {
                highest = hunkVerdict;
            }
        }
        return highest;
    }

    private resolveBlockingVerdict(issues: Issue[], currentVerdict: PraxisVerdict): PraxisVerdict {
        const hasBlocking = issues.some((i) => i.severity === 'error');
        if (hasBlocking && currentVerdict.status !== 'major_rework_needed') {
            return {
                status: 'major_rework_needed',
                isMajorChange: true,
                shouldEscalateToL3A: true,
                violations: issues.map((i) => `[${i.rule}] ${i.message}`),
            };
        }
        return currentVerdict;
    }

    private computeAggregatedImpact(hunks: ReviewDiffHunk[]): string[] {
        const impactSet = new Set<string>();
        for (const hunk of hunks) {
            if (hunk.astContext?.impactFiles) {
                for (const file of hunk.astContext.impactFiles) {
                    impactSet.add(file);
                }
            }
        }
        return Array.from(impactSet);
    }

    /**
     * Converts DiffInput into baseline ReviewDiffHunk structures.
     */
    private buildInitialHunks(input: DiffInput): ReviewDiffHunk[] {
        if (input.oldContent !== undefined && input.newContent !== undefined) {
            const computed = computeDetailedHunks(input.oldContent, input.newContent);
            if (computed.length > 0) {
                return computed;
            }
            if (input.oldContent === input.newContent) {
                return [];
            }
        }
        const lines = (input.newContent || '').split(/\r?\n/);
        return [
            {
                hunkId: `hunk:${input.filePath}:1`,
                header: `@@ -1,1 +1,${lines.length} @@`,
                oldSpan: { startLine: 1, lineCount: 1 },
                newSpan: { startLine: 1, lineCount: lines.length },
                lines: lines.map((content, idx) => ({
                    type: 'insert',
                    lineNoNew: idx + 1,
                    content,
                })),
            },
        ];
    }
}

/** Default singleton instance for Praxis integration */
export const defaultPraxisGovernanceService = new PraxisDiffGovernanceService();

/**
 * Factory creating a fresh instance of Praxis diff governance service.
 *
 * @returns Fresh instance conforming to IPraxisDiffGovernanceService.
 */
export function createPraxisDiffGovernanceService(): IPraxisDiffGovernanceService {
    return new PraxisDiffGovernanceService();
}
