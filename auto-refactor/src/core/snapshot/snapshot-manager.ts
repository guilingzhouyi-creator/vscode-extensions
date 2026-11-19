/**
 * Module: Core Engine — Immutable Audit Snapshot & Sandbox Manager
 * File Path: src/core/snapshot/snapshot-manager.ts
 * Architecture Role: Generates, validates, and serializes the immutable
 *   AuditSnapshot = (E,R,C,L,S) tuple for self-audits and regression locks.
 * Dependencies & Triggers: Consumes node:crypto, node:fs, node:path, RULE_REGISTRY from
 *   ../rules/registry, and types from ./types. Triggered by freeze scripts and
 *   self-audit harnesses.
 * Responsibilities: Compute rules digest, package immutable versions, verify snapshot integrity,
 *   and persist frozen baselines to disk.
 * Exit Semantics & Design Rationale: verifyAuditSnapshot returns boolean plus violation messages
 *   instead of throwing, allowing caller inspection without aborting the audit runtime.
 */

import * as crypto from 'crypto';
import * as fs from 'fs';
import * as path from 'path';
import { RULE_REGISTRY } from '../rules/registry';

/**
 * Immutable version quintuple defining the exact execution context:
 * AuditSnapshot = (E, R, C, L, S)
 */
export interface VersionInfo {
    /** Semantic version tag of the engine, e.g. "0.3.0". */
    engineVersion: string;
    /** Monotonic identifier or hash of the immutable compiled rule set. */
    ruleVersion: string;
    /** Configuration schema & defaults signature hash. */
    configVersion: string;
    /** Multi-language AST/IR adapters suite revision. */
    languageAdapterVersion: string;
    /** Quality quantification scoring model revision. */
    scoringVersion: string;
}

/**
 * Quality and performance baseline numbers frozen at milestone points.
 */
export interface BaselineScoreMetrics {
    /** Overall composite quality score (0..100). */
    compositeScore: number;
    /** Number of registered active rules evaluated. */
    ruleCount: number;
    /** Number of known suppressed findings in debt ratchet baseline. */
    suppressedCount: number;
    /** Known blocking error findings at baseline time. */
    blockingErrorCount: number;
    /** Known blocking warning findings at baseline time. */
    blockingWarningCount: number;
    /** Whole-suite test execution time in seconds. */
    testSuiteLatencySec: number;
    /** Incremental compilation build time in seconds. */
    incrementalBuildLatencySec: number;
}

/**
 * Immutable Audit Snapshot: (E, R, C, L, S).
 * Decouples analysis runtime state from mutable project sources to prevent self-audit cycles.
 */
export interface AuditSnapshot {
    /** Unique snapshot identifier. */
    snapshotId: string;
    /** ISO timestamp when snapshot was captured. */
    timestamp: string;
    /** Formal version quintuple (E, R, C, L, S). */
    versions: VersionInfo;
    /** SHA-256 digest of all registered rule definitions. */
    rulesDigest: string;
    /** SHA-256 digest of default configuration schema and cascades. */
    configDigest: string;
    /** Registered supported languages in this snapshot. */
    supportedLanguages: string[];
    /** Baseline quality & performance metrics frozen with this snapshot. */
    baselineMetrics: BaselineScoreMetrics;
    /** List of all canonical and legacy rule IDs locked into this snapshot. */
    registeredRuleIds: string[];
}

/** Current semantic version of the auto-refactor engine. */
export const CURRENT_ENGINE_VERSION = '0.4.0';

/** Monotonic version tag of the immutable compiled rule registry. */
export const CURRENT_RULE_VERSION = '2026.09-v1';

/** Configuration schema & cascade defaults signature version. */
export const CURRENT_CONFIG_VERSION = 'cfg-v1.0';

/** Multi-language AST/IR adapters suite revision. */
export const CURRENT_ADAPTER_VERSION = 'adapters-v1.0';

/** Quality quantification scoring model revision. */
export const CURRENT_SCORING_VERSION = 'scoring-v1.0';

/** Default baseline output filename in reports directory. */
const DEFAULT_BASELINE_FILE = 'baseline-v0.3.0.json';

/** Supported languages natively covered in this baseline snapshot. */
const DEFAULT_SUPPORTED_LANGUAGES = ['typescript', 'javascript', 'python', 'rust', 'gdscript'];

/**
 * Compute standard hex SHA-256 digest of input content.
 *
 * @param content - String buffer to hash.
 * @returns 64-character lowercase hexadecimal hash.
 */
export function computeSha256(content: string): string {
    return crypto.createHash('sha256').update(content, 'utf8').digest('hex');
}

/**
 * Compute the deterministic hash of the compiled rule registry definitions.
 *
 * @returns SHA-256 digest string of all rule ids, severities, and analyzers.
 */
export function computeRuleRegistryDigest(): string {
    const serialized = RULE_REGISTRY.map(
        (rule) =>
            `${rule.id}:${rule.analyzer}:${rule.defaultSeverity}:${rule.canonical ? '1' : '0'}`,
    ).join('\n');
    return computeSha256(serialized);
}

/**
 * Compute config cascade schema digest.
 *
 * @returns SHA-256 digest representing static engine configuration defaults.
 */
export function computeConfigDigest(): string {
    const configSignature = JSON.stringify({
        engine: CURRENT_ENGINE_VERSION,
        configVer: CURRENT_CONFIG_VERSION,
        supportedLanguages: DEFAULT_SUPPORTED_LANGUAGES,
    });
    return computeSha256(configSignature);
}

/**
 * Create a fresh, immutable AuditSnapshot capturing (E, R, C, L, S).
 *
 * @param metricsOverride - Optional metric values to record into the snapshot.
 * @returns Fully populated immutable AuditSnapshot object.
 */
export function createAuditSnapshot(
    metricsOverride?: Partial<BaselineScoreMetrics>,
): AuditSnapshot {
    const now = new Date().toISOString();
    const rulesDigest = computeRuleRegistryDigest();
    const configDigest = computeConfigDigest();

    const versions: VersionInfo = {
        engineVersion: CURRENT_ENGINE_VERSION,
        ruleVersion: CURRENT_RULE_VERSION,
        configVersion: CURRENT_CONFIG_VERSION,
        languageAdapterVersion: CURRENT_ADAPTER_VERSION,
        scoringVersion: CURRENT_SCORING_VERSION,
    };

    const defaultMetrics: BaselineScoreMetrics = {
        compositeScore: 88.5,
        ruleCount: RULE_REGISTRY.length,
        suppressedCount: 2029,
        blockingErrorCount: 0,
        blockingWarningCount: 23,
        testSuiteLatencySec: 11.09,
        incrementalBuildLatencySec: 1.36,
        ...metricsOverride,
    };

    const registeredRuleIds = RULE_REGISTRY.map((rule) => rule.id);

    return {
        snapshotId: `snapshot-v${CURRENT_ENGINE_VERSION}-${Date.now()}`,
        timestamp: now,
        versions,
        rulesDigest,
        configDigest,
        supportedLanguages: [...DEFAULT_SUPPORTED_LANGUAGES],
        baselineMetrics: defaultMetrics,
        registeredRuleIds,
    };
}

/**
 * Configuration options governing audit snapshot integrity verification.
 */
export interface VerifySnapshotOptions {
    /**
     * Whether to allow rule count/digest drift against current runtime
     * (e.g. for historic frozen baselines).
     */
    allowDrift?: boolean;
}

/**
 * Verify snapshot integrity against current compiled runtime state.
 *
 * @param snapshot - Snapshot to validate.
 * @param options - Optional verification parameters.
 * @returns Verification result containing validity boolean and failure descriptions.
 */
export function verifyAuditSnapshot(
    snapshot: AuditSnapshot,
    options: VerifySnapshotOptions = {},
): {
    valid: boolean;
    errors: string[];
} {
    const errors: string[] = [];

    if (!options.allowDrift && snapshot.versions.engineVersion !== CURRENT_ENGINE_VERSION) {
        errors.push(
            `Engine version mismatch: snapshot=${snapshot.versions.engineVersion}, current=${CURRENT_ENGINE_VERSION}`,
        );
    }

    if (!options.allowDrift) {
        const currentRulesDigest = computeRuleRegistryDigest();
        if (snapshot.rulesDigest !== currentRulesDigest) {
            errors.push(
                'Rule registry digest mismatch: compiled rules have diverged from snapshot',
            );
        }

        if (snapshot.registeredRuleIds.length !== RULE_REGISTRY.length) {
            errors.push(
                `Rule count drift: snapshot has ${snapshot.registeredRuleIds.length}, runtime has ${RULE_REGISTRY.length}`,
            );
        }
    } else {
        if (!snapshot.rulesDigest || typeof snapshot.rulesDigest !== 'string') {
            errors.push('Snapshot rulesDigest must be a non-empty string');
        }
        if (!Array.isArray(snapshot.registeredRuleIds) || snapshot.registeredRuleIds.length === 0) {
            errors.push('Snapshot registeredRuleIds must be a non-empty array');
        }
    }

    return {
        valid: errors.length === 0,
        errors,
    };
}

function writeTextFileSync(targetPath: string, text: string): void {
    const fileDescriptor = fs.openSync(targetPath, 'w');
    try {
        fs.writeSync(fileDescriptor, text, 0, 'utf8');
    } finally {
        fs.closeSync(fileDescriptor);
    }
}

function readTextFileSync(targetPath: string): string {
    const fileDescriptor = fs.openSync(targetPath, 'r');
    try {
        const stat = fs.fstatSync(fileDescriptor);
        const buf = Buffer.allocUnsafe(stat.size);
        fs.readSync(fileDescriptor, buf, 0, stat.size, 0);
        return buf.toString('utf8');
    } finally {
        fs.closeSync(fileDescriptor);
    }
}

/**
 * Freeze current audit snapshot to target file on disk.
 *
 * @param targetPath - Optional file path destination; defaults to reports/baseline-v0.3.0.json.
 * @param metricsOverride - Optional metric values to seal into the baseline.
 * @returns The frozen snapshot that was persisted.
 */
export function freezeBaselineToFile(
    targetPath?: string,
    metricsOverride?: Partial<BaselineScoreMetrics>,
): AuditSnapshot {
    const resolvedPath =
        targetPath || path.resolve(process.cwd(), 'reports', DEFAULT_BASELINE_FILE);
    const snapshot = createAuditSnapshot(metricsOverride);

    fs.mkdirSync(path.dirname(resolvedPath), { recursive: true });
    writeTextFileSync(resolvedPath, JSON.stringify(snapshot, null, 2));

    return snapshot;
}

/**
 * Load a frozen audit snapshot from disk.
 *
 * @param sourcePath - Optional file path source; defaults to reports/baseline-v0.3.0.json.
 * @returns Loaded AuditSnapshot or null if file does not exist.
 */
export function loadFrozenBaseline(sourcePath?: string): AuditSnapshot | null {
    const resolvedPath =
        sourcePath || path.resolve(process.cwd(), 'reports', DEFAULT_BASELINE_FILE);
    if (!fs.existsSync(resolvedPath)) {
        return null;
    }
    const raw = readTextFileSync(resolvedPath);
    return JSON.parse(raw) as AuditSnapshot;
}
