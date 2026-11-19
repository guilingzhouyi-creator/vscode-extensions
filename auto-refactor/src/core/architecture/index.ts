/**
 * Module: Core Architecture — Module Entry & Facade
 * File Path: src/core/architecture/index.ts
 * Architecture Role: Public facade of the Semantic Architecture Graph engine, providing role
 *   inference, meta-architecture rules evaluation, and architectural contracts.
 * Dependencies & Triggers: Re-exports types, graph classes, and evaluators.
 * Responsibilities: Single-source entry point for the architecture governance subsystem.
 * Exit Semantics & Design Rationale: Clean declarative re-exports under 100 columns.
 */

export type {
    ArchitectureAuditOptions,
    ArchitectureAuditResult,
    SemanticArchitectureEdge,
    SemanticArchitectureNode,
    SystemTopologyRole,
} from './types';

export { DEFAULT_ALLOWED_DEPENDENCIES } from './types';

export {
    CLI_FRAMEWORK_IMPORTS,
    DATA_LAYER_IMPORTS,
    extractDomainName,
    INFRASTRUCTURE_IMPORTS,
    inferSystemTopologyRole,
} from './role-inference';

export type { RoleInferenceResult } from './role-inference';

export { SemanticArchitectureGraph } from './semantic-architecture-graph';
export type { SourceArchitectureFile } from './semantic-architecture-graph';

export {
    defaultMetaArchitectureEvaluator,
    META_ARCH_RULES,
    MetaArchitectureEvaluator,
} from './meta-architecture-evaluator';

export { auditConfigDrivenArchitecture } from './config-driven-architecture';

export type {
    ConfigScanFile,
    ProjectScaleProfile,
    ConfigMaturityGrade,
    ConfigMaturityBreakdown,
    ConfigDrivenAnalysisResult,
    ConfigDrivenOptions,
} from './config-driven-architecture';

export { classifyFileOntology, auditFileTaxonomy } from './file-taxonomy-ontology';
export type {
    FileOntologyRole,
    FileBehavioralMetrics,
    FileOntologyClassification,
    FileTaxonomyAuditResult,
} from './file-taxonomy-ontology';

export {
    DEFAULT_NAMING_DECOUPLING_CONFIG,
    deriveDomainProposal,
    NamingDecouplingAuditor,
    splitIdentifierTokens,
} from './naming-decoupling-auditor';
export type {
    ActionableDecouplingProposal,
    NamingDecouplingConfig,
    NamingDecouplingFinding,
    SymbolDeclarationKind,
    SymbolEntry,
} from './naming-decoupling-auditor';
