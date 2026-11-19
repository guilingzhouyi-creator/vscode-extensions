/**
 * Module: Core Reporting — Agent Audit Schema (AAS v1.0) Contracts
 * File Path: src/core/reporting/aas-types.ts
 * Architecture Role: Strongly-typed wire format and API contract for Agent-Native
 *   audit reports, designed for high LLM readability and maximum token economy.
 * Dependencies & Triggers: Consumes QualityDimension, Severity from ../types;
 *   consumed by aas-reporter.ts, reporter-registry.ts, and external Agents.
 * Responsibilities:
 *   1. Define AAS-v1 protocol identifier and headline verdict/health envelopes.
 *   2. Define file-grouped defect records with inline code anchors and fix recipes.
 *   3. Define topological ordering categories (L1_CONTRACT -> L5_GOVERNANCE).
 * Exit Semantics & Design Rationale: Type declarations only; CC = 0, zero runtime overhead.
 */

import type { CompactVerificationTelemetry } from '../trajectory/eloc-types';
import type { FinancialDebtMetrics } from '../scoring/quantitative-risk-model';

/** Protocol schema identifier for AAS v1.0 reports. */
export const AAS_SCHEMA_ID = 'aas-v1';

/** Executive audit verdict category: PASS, WARN, or BLOCK. */
export type AasVerdict = 'PASS' | 'WARN' | 'BLOCK';

/** Severity tier mapped to Agent automated remediation prioritization. */
export type AasSeverity = 'BLOCK' | 'WARN' | 'INFO';

/** Counter summary of scanned files and detected defects by severity. */
export interface AasCounts {
    /** Total scanned files */
    readonly files: number;
    /** Total detected defects */
    readonly total: number;
    /** Blocking error count */
    readonly errors: number;
    /** Warning count */
    readonly warns: number;
    /** Info count */
    readonly info: number;
    /** Suppressed defects count */
    readonly suppressed?: number;
}

/** Optional in-kernel verification & 5D Riemannian manifold health telemetry */
export type AasVrfTelemetry =
    | {
          readonly k: number;
          readonly cr: number;
          readonly ci: number;
          readonly q: number;
          readonly dm: number;
      }
    | CompactVerificationTelemetry;

/** Executive health block containing composite score, letter grade, and CAI. */
export interface AasHealth {
    /** Composite quality score (0..100) or null when unmeasured */
    readonly score: number | null;
    /** Standard letter grade (A+, A, B, C, D, F, N/A) */
    readonly grade: string;
    /** Code autonomy index (CAI) percentage */
    readonly cai?: number;
    /** Effective code density ratio (0.0 .. 1.0) */
    readonly density?: number;
    /** 5D Riemannian manifold and tensor density summary */
    readonly tensorSummary?: {
        readonly compositeDensity: number;
        readonly averageTspr: number;
        readonly averagePor: number;
        readonly averageColumnDensity: number;
        readonly averageSpatialDensity?: number;
        readonly averageMahalanobisDistance?: number;
        readonly averageFisherSimplexDistance?: number;
    };
    /** SQALE technical debt assessment (ISO/IEC 25010) */
    readonly sqale?: {
        readonly tdr: number;
        readonly remediationMinutes: number;
        readonly grade: string;
    };
    /** Polyglot multi-language generalization & modernization balance */
    readonly polyglot?: {
        readonly index: number;
        readonly meanScore: number;
        readonly dispersionPenalty: number;
        readonly standardDeviation: number;
        readonly languageCount: number;
    };
    /** Anti-gaming defense fuse status (BLOCK_GAMING_DETECTED) */
    readonly gamingDefense?: {
        readonly isBlocked: boolean;
        readonly semanticRatio?: number;
        readonly netDebtDelta?: number;
        readonly reason?: string;
    };
    /** Ten-dimensional aggregate status summary */
    readonly dimensionSummary?: {
        readonly healthyCount: number;
        readonly warningCount: number;
        readonly failingCount: number;
        readonly lowestDimension?: string;
        readonly lowestScore?: number;
    };
    /** Optional eight strategic quality pillars synthesized natively by the kernel */
    readonly pillars?: Readonly<Record<string, number>>;
    /** Optional in-kernel verification & 5D Riemannian manifold health telemetry */
    readonly vrf?: AasVrfTelemetry;
    /** Quantitative financial capital debt and risk engineering metrics */
    readonly quant?: AasQuantMetrics;
    /** Aggregate counter summary */
    readonly counts: AasCounts;
}

/** Architecture Dynamics and Resilience Quantitative indicators (ADR-Q). */
export interface AasQuantMetrics {
    /** Native term: Remediation Clearance Ratio (RCR, alias for icr) */
    readonly rcr?: number;
    /** Native term: Engineering Resilience Quotient (ERQ, alias for qsr) */
    readonly erq?: number;
    /** Native term: Downside Defense Ratio (DDR, alias for sortino) */
    readonly ddr?: number;
    /** Native term: Extreme Degradation Bound at 95% confidence (EDB-95, alias for var95) */
    readonly edb95?: number;
    /** Native term: Peak-to-Trough Degradation (PTD, alias for mdd) */
    readonly ptd?: number;
    /** Native term: Debt Skewness Index (DSI, alias for debtGini) */
    readonly dsi?: number;
    /** Native term: Root-Cause Dispersion (RCD, alias for defectEntropy) */
    readonly rcd?: number;
    /** Native term: Elastic Healing Half-Life in commits (EHL, alias for halfLifeCommits) */
    readonly ehl?: number;
    /** Interest coverage ratio (multiple) [Legacy Alias] */
    readonly icr?: number;
    /** Quality Sharpe ratio [Legacy Alias] */
    readonly qsr?: number;
    /** Quality Sortino downside ratio [Legacy Alias] */
    readonly sortino?: number;
    /** File-level technical debt Gini coefficient [0.0 .. 1.0] [Legacy Alias] */
    readonly debtGini?: number;
    /** Rule family normalized Shannon entropy [0.0 .. 1.0] [Legacy Alias] */
    readonly defectEntropy?: number;
    /** 95% Value at Risk maximum anticipated drop (%) [Legacy Alias] */
    readonly var95?: number;
    /** Historical maximum drawdown (%) [Legacy Alias] */
    readonly mdd?: number;
    /** Ornstein-Uhlenbeck mean-reversion half-life in commits [Legacy Alias] */
    readonly halfLifeCommits?: number;
    /** Qualitative debt governance status */
    readonly status?: FinancialDebtMetrics['status'];
}

/** Bottleneck entry ranking rules by composite score point loss. */
export interface AasBottleneck {
    /** Offending rule identifier */
    readonly rule: string;
    /** Dimension key or name */
    readonly dim?: string;
    /** Total point loss from this rule */
    readonly loss: number;
    /** Number of violations */
    readonly count: number;
}

/** Exact text range replacement for programmatic patch application. */
export interface AasExactPatch {
    readonly range: {
        readonly startLine: number;
        readonly startCol: number;
        readonly endLine: number;
        readonly endCol: number;
    };
    readonly replacementText: string;
}

/** Actionable remediation recipe advising machine-actionable repair steps. */
export interface AasFixRecipe {
    /** Action verb (e.g. lift_allocation, split_function, extract_constant) */
    readonly action: string;
    /** Suggested patch operator or exact range replacement */
    readonly patch?: string | AasExactPatch;
    /** Code template or replacement snippet */
    readonly template?: string;
    /** Whether safe to automate without human supervision */
    readonly safeToAutomate?: boolean;
}

/** Actionable defect item associated with a specific code location. */
export interface AasDefectRecord {
    /** 1-based start line */
    readonly line: number;
    /** 1-based start column (optional) */
    readonly col?: number;
    /** Canonical rule ID (catalogued SSOT) */
    readonly rule: string;
    /** Severity mapped to Agent prioritization tier */
    readonly sev: AasSeverity;
    /** Factual technical violation message */
    readonly msg: string;
    /** Compact 1-2 line anchor code context with '> ' highlighting line */
    readonly anchor?: string;
    /** Deterministic remediation recipe if available */
    readonly fix?: AasFixRecipe;
    /** Localized qualitative verification command (omitted when identical to root defaultVerify) */
    readonly verify?: string;
    /** Originating analyzer name if explicitly requested */
    readonly analyzer?: string;
    /** Whether this defect is newly introduced compared to the baseline */
    readonly isNew?: boolean;
    /**
     * Calibrated confidence in [0, 1], emitted only when the arbitration pass ran.
     *
     * Omitted rather than defaulted on purpose: a defect with no adjudicated score must be
     * visibly unknown to a consumer, because a number that looks like 0.95 but means "nobody
     * checked" is worse than no number at all.
     */
    readonly conf?: number;
    /** Confidence tier: T1 proven (blocks), T2 patchable, T3 suggestion only. */
    readonly tier?: 'T1' | 'T2' | 'T3';
    /** Secondary overlapping rules merged at the same location via OVERLAP_CLUSTERS. */
    readonly also?: readonly string[];
    /** Additional line numbers in the same file when T3 rule occurrences exceed per-file cap. */
    readonly moreLines?: readonly number[];
}

/**
 * Counts answering "how much of this report can be used without a human".
 *
 * This is the block a consumer reads first: it separates findings the arbiter proved, findings a
 * patch can settle mechanically, and the small remainder that genuinely needs a person. Without
 * it a reader has only a severity total, which conflates "one real defect" with "four hundred
 * suggestions nobody has verified".
 */
export interface AasUsability {
    /** Findings proven deterministically; these are what block the gate. */
    readonly proven: number;
    /** Findings carrying a mechanically applicable patch. */
    readonly patchable: number;
    /** Findings that are suggestions only and never block. */
    readonly advisory: number;
    /**
     * Findings whose rule has no outcome history, so the score is the analyzer's own report.
     * The honest count of "nobody has confirmed this class of finding".
     */
    readonly uncalibrated: number;
    /**
     * Findings a human must actually read: non-blocking, uncalibrated, and requiring runtime
     * confirmation. Everything else is either proven or mechanically fixable.
     */
    readonly needsHuman: number;
}

/** Aggregated executive summary of a build/review run. */
export interface AasSummary {
    /** Protocol schema id */
    readonly schema: string;
    /** One-sentence headline */
    readonly headline: string;
    /** Verdict */
    readonly verdict: AasVerdict;
    /** Health block */
    readonly health: AasHealth;
    /** Severity/count summary */
    readonly counts: AasCounts;
    /** Usability block, present when the arbitration pass ran */
    readonly usability?: AasUsability;
}

/** Configuration options governing AAS report serialization and token budgeting. */
export interface AasReportOptions {
    /** Maximum number of files to include in output */
    readonly maxFiles?: number;
    /** Maximum defects per file */
    readonly maxDefectsPerFile?: number;
    /** Maximum non-blocking defects per rule per file before folding into moreLines (default: 5) */
    readonly maxPerRulePerFile?: number;
    /** Maximum total defects across all files */
    readonly maxTotalDefects?: number;
    /** Whether to include legacy ADR-Q alias keys in health.quant (defaults to false) */
    readonly includeLegacyQuantAliases?: boolean;
    /** Include detailed ten-dimensional metrics breakdown (defaults to true when uncompressed) */
    readonly includeDimensionDetails?: boolean;
    /** Include info-level findings (defaults to false to conserve tokens) */
    readonly includeInfo?: boolean;
    /** Compress diagnostic messages into high-efficiency token sentences (defaults to true) */
    readonly compressSentences?: boolean;
    /** Include analyzer name per defect (defaults to false to conserve tokens) */
    readonly includeAnalyzer?: boolean;
    /** Default project test command hoisted to root (defaults to 'npm test') */
    readonly defaultVerify?: string;
    /** Context line radius for anchor code slice (defaults to 1 for token economy) */
    readonly contextRadius?: number;
    /** Whether to deduplicate anchor code slices for defects on the same line (defaults to true) */
    readonly deduplicateAnchors?: boolean;
    /** Include source anchor slices on non-blocking WARN defects (defaults to false) */
    readonly includeWarningAnchors?: boolean;
    /** Base repository root directory for resolving file contents */
    readonly baseDir?: string;
    /** Custom file reader for anchor code extraction */
    readonly fileReader?: (relativePath: string) => string | undefined;
    /** Override headline score block with aggregated numbers */
    readonly healthOverride?: {
        readonly score?: number | null;
        readonly grade?: string;
        readonly cai?: number;
        readonly density?: number;
        readonly tensorSummary?: {
            readonly compositeDensity: number;
            readonly averageTspr: number;
            readonly averagePor: number;
            readonly averageColumnDensity: number;
            readonly averageSpatialDensity?: number;
            readonly averageMahalanobisDistance?: number;
            readonly averageFisherSimplexDistance?: number;
        };
        readonly sqale?: {
            readonly tdr: number;
            readonly remediationMinutes: number;
            readonly grade: string;
        };
        readonly polyglot?: {
            readonly index: number;
            readonly meanScore: number;
            readonly dispersionPenalty: number;
            readonly standardDeviation: number;
            readonly languageCount: number;
        };
        readonly gamingDefense?: {
            readonly isBlocked: boolean;
            readonly semanticRatio?: number;
            readonly netDebtDelta?: number;
            readonly reason?: string;
        };
        readonly vrf?: AasVrfTelemetry;
        readonly quant?: AasQuantMetrics;
        readonly dimensions?: Partial<Record<string, number>>;
    };
}

/** Detailed metrics and attribution for a single quality dimension in AAS v1.1. */
export interface AasDimensionDetail {
    /** Dimension canonical index (0.0 to 100.0) */
    readonly score: number;
    /** Standard letter grade (A+, A, B, C, D, F, N/A) */
    readonly grade?: string;
    /** Normalized effective weight in composite calculation (0.0 to 1.0) */
    readonly weight?: number;
    /** Statistical confidence based on evidence volume (0.0 to 1.0) */
    readonly confidence?: number;
    /** Whether this dimension was actively evaluated */
    readonly evaluated?: boolean;
    /** Total point deductions charged to this dimension */
    readonly totalLoss?: number;
    /** Top rule bottlenecks dragging down this dimension */
    readonly topBottlenecks?: readonly {
        readonly rule: string;
        readonly loss: number;
        readonly count: number;
    }[];
}

/** Complete Agent-Native audit report payload adhering to AAS v1.0 / v1.1. */
export interface AgentAuditReport {
    /** Protocol discriminator: 'aas-v1' */
    readonly schema: typeof AAS_SCHEMA_ID;
    /** Tool name: 'auto-refactor' */
    readonly tool: string;
    /** Tool version */
    readonly version: string;
    /** ISO timestamp */
    readonly timestamp: string;
    /** Scanned workspace / root path */
    readonly root: string;
    /** Executive verdict */
    readonly verdict: AasVerdict;
    /** Executive health metrics */
    readonly health: AasHealth;
    /** Default qualitative verification command for entire workspace / project */
    readonly defaultVerify?: string;
    /** Ten-dimensional quality indices if computed (scalar scores) */
    readonly dimensions?: Partial<Record<string, number>>;
    /** Enhanced Ten-Dimensional quality breakdown with weights and rationales (AAS v1.1) */
    readonly dimensionDetails?: Partial<Record<string, AasDimensionDetail>>;
    /** Top quality bottlenecks */
    readonly bottlenecks: readonly AasBottleneck[];
    /** Architectural topology layer mapping: layer -> affected file paths */
    readonly topology: Partial<Record<string, readonly string[]>>;
    /** File-grouped actionable defect records */
    readonly files: Record<string, readonly AasDefectRecord[]>;
    /** Count of omitted findings due to emission cap */
    readonly truncated?: number;
    /** Optional summary warnings / notes */
    readonly notes?: readonly string[];
}
