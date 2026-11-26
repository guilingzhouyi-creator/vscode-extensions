//! Module: fg-topology — Fractal Worktree & Path Jail Isolation
//! File Path: crates/fg-topology/src/worktree.rs
//! Architecture Role: Models physical and virtual worktree bindings with Path Jail isolation,
//!   preventing concurrent agents from cross-contaminating files or touching unauthorized trees.
//! Dependencies & Triggers: Consumed by worktree lifecycle state machines, CLI worktree commands, and pre-commit verifiers.
//! Responsibilities: Enforce component-boundary-aware subpath envelopes (`PathJail`, `ScopeProjection`)
//!   and validate hierarchical parent-to-child scope subsumption without privilege escalation.
//! Exit Semantics & Design Rationale: Delegates prefix matching to `fg_core::path_matches_scope` so sibling
//!   directories sharing a string prefix (e.g. `crates/fg-core-evil` vs `crates/fg-core`) never bypass isolation.
//!
//! Domain Governance Rules: FGT-TOP-001, FGT-COR-001.

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{ProjectionScope, ProjectionTier};
use fg_core::path_matches_scope;
use std::path::PathBuf;

use crate::refs::FractalRef;

#[path = "worktree_patterns.rs"]
mod worktree_patterns;

use self::worktree_patterns::{
    exclude_covers_parent, exclude_intersects_scope, matches_exclude, normalize_pattern_for_core,
    scope_inside_exclude,
};

/// Path Jail security boundary specifying permissible write subtrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathJail {
    pub allowed_prefixes: Vec<String>,
}

impl PathJail {
    /// Creates a jail permitting writes only under specified prefixes.
    pub fn new(allowed_prefixes: Vec<String>) -> Self {
        Self { allowed_prefixes }
    }

    /// Creates an open jail allowing all paths.
    pub fn unrestricted() -> Self {
        Self {
            allowed_prefixes: Vec::new(),
        }
    }

    /// Verifies whether writing to target file path is permitted within the jail.
    pub fn is_permitted(&self, relative_path: &str) -> bool {
        if self.allowed_prefixes.is_empty() {
            return true;
        }
        self.allowed_prefixes
            .iter()
            .any(|prefix| path_matches_scope(relative_path, prefix))
    }

    /// Enforces jail boundary, returning error if path is unauthorized.
    pub fn assert_permitted(&self, relative_path: &str) -> FractalResult<()> {
        if self.is_permitted(relative_path) {
            Ok(())
        } else {
            Err(FractalError::TopologyBreach {
                source_ref: relative_path.to_string(),
                target_ref: format!("Jail({:?})", self.allowed_prefixes),
                reason: "Path Jail violation: write outside authorized subpath envelope".into(),
            })
        }
    }

    /// Verifies if a scope or path intersects with any allowed prefix in the jail.
    pub fn intersects_scope(&self, scope: &str) -> bool {
        if self.allowed_prefixes.is_empty() || scope == "*" {
            return true;
        }
        self.allowed_prefixes
            .iter()
            .any(|prefix| path_matches_scope(scope, prefix) || path_matches_scope(prefix, scope))
    }
}

/// Scope Projection specification defining the delegated subpath region for an agent worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeProjection {
    /// Permitted relative path envelopes (e.g. ["auto-refactor/src/analyzers/"]).
    pub scopes: Vec<String>,
    /// Excluded subpath or `*.ext` patterns subtracted from `scopes`.
    pub exclude_patterns: Vec<String>,
    /// Flag indicating whether this is an explicit full universe checkout.
    /// Defaults to false (only System Trunk defaults to full).
    pub is_full: bool,
}

impl ScopeProjection {
    /// Creates a scoped subtree projection for a list of path prefixes.
    pub fn scoped(scopes: Vec<String>) -> Self {
        Self {
            scopes,
            exclude_patterns: Vec::new(),
            is_full: false,
        }
    }

    /// Creates an explicit full-universe checkout projection.
    pub fn full() -> Self {
        Self {
            scopes: vec!["*".to_string()],
            exclude_patterns: Vec::new(),
            is_full: true,
        }
    }

    /// Attaches exclusion patterns to this scope projection.
    #[must_use]
    pub fn with_excludes(mut self, exclude_patterns: Vec<String>) -> Self {
        self.exclude_patterns = exclude_patterns;
        self
    }

    /// Converts this worktree projection into a core [`ProjectionScope`] at `tier`.
    #[must_use]
    pub fn to_projection_scope(&self, tier: ProjectionTier) -> ProjectionScope {
        let include_patterns = if self.is_full {
            Vec::new()
        } else if self.scopes.is_empty() {
            // Non-full empty scope admits nothing; preserve sentinel non-matching pattern.
            vec!["__unscoped_empty__/**".to_owned()]
        } else {
            self.scopes
                .iter()
                .map(|scope| normalize_pattern_for_core(scope))
                .collect()
        };
        let exclude_patterns = self
            .exclude_patterns
            .iter()
            .map(|excl| normalize_pattern_for_core(excl))
            .collect();
        ProjectionScope {
            tier,
            include_patterns,
            exclude_patterns,
        }
    }

    /// Verifies if a path is included within this projection scope and not excluded.
    pub fn contains_path(&self, relative_path: &str) -> bool {
        if relative_path.trim_matches(['/', '\\']).is_empty()
            || (!self.is_full && self.scopes.is_empty())
        {
            return false;
        }
        if self
            .exclude_patterns
            .iter()
            .any(|excl| matches_exclude(relative_path, excl))
        {
            return false;
        }
        if self.is_full {
            return true;
        }
        self.scopes
            .iter()
            .any(|scope| matches_exclude(relative_path, scope))
    }

    /// Checks whether this projection intersects with a path or subpath prefix.
    pub fn intersects_path(&self, candidate_path: &str) -> bool {
        if self
            .exclude_patterns
            .iter()
            .any(|excl| scope_inside_exclude(candidate_path, excl))
        {
            return false;
        }
        if self.is_full || candidate_path == "*" {
            return true;
        }
        self.scopes.iter().any(|prefix| {
            path_matches_scope(candidate_path, prefix) || path_matches_scope(prefix, candidate_path)
        })
    }

    /// Asserts that a child projection's scopes are strictly a subset of this parent projection,
    /// and that intersecting parent exclusions are never dropped or bypassed.
    /// Prevents privilege escalation across fractal delegation boundaries.
    pub fn assert_subsumes(&self, child: &ScopeProjection) -> FractalResult<()> {
        if !self.is_full {
            if child.is_full {
                return Err(FractalError::TopologyBreach {
                    source_ref: "Child(full)".into(),
                    target_ref: format!("ParentScopes({:?})", self.scopes),
                    reason: "Child worktree cannot request full checkout when parent is scoped"
                        .into(),
                });
            }
            for child_scope in &child.scopes {
                let permitted = self
                    .scopes
                    .iter()
                    .any(|parent_scope| path_matches_scope(child_scope, parent_scope));
                if !permitted {
                    return Err(topology_breach_err(
                        child_scope,
                        ("ParentScopes", &self.scopes),
                        "Child scope breaches parent delegation boundary (not a subset)",
                    ));
                }
            }
        }

        for child_scope in &child.scopes {
            if self
                .exclude_patterns
                .iter()
                .any(|excl| scope_inside_exclude(child_scope, excl))
            {
                return Err(topology_breach_err(
                    child_scope,
                    ("ParentExcludes", &self.exclude_patterns),
                    "Child scope enters a region explicitly excluded by parent worktree",
                ));
            }
        }

        for parent_excl in &self.exclude_patterns {
            let intersects_child = child.is_full
                || parent_excl.trim().starts_with("*.")
                || child
                    .scopes
                    .iter()
                    .any(|child_scope| exclude_intersects_scope(child_scope, parent_excl));
            if intersects_child {
                let preserved = child
                    .exclude_patterns
                    .iter()
                    .any(|child_excl| exclude_covers_parent(child_excl, parent_excl));
                if !preserved {
                    return Err(topology_breach_err(
                        parent_excl,
                        ("ChildExcludes", &child.exclude_patterns),
                        "Child worktree must inherit intersecting parent exclusion pattern",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cold]
fn topology_breach_err(
    source_ref: &str,
    target_spec: (&str, &[String]),
    reason: &'static str,
) -> FractalError {
    let (label, list) = target_spec;
    FractalError::TopologyBreach {
        source_ref: source_ref.to_owned(),
        target_ref: format!("{label}({list:?})"),
        reason: reason.into(),
    }
}

/// A physical or virtual Fractal Git worktree instance.
#[derive(Debug, Clone)]
pub struct FractalWorktree {
    pub worktree_id: String,
    pub fractal_ref: FractalRef,
    pub physical_path: Option<PathBuf>,
    pub jail: PathJail,
    pub parent_ref: Option<FractalRef>,
    pub projection: ScopeProjection,
}

impl FractalWorktree {
    /// Constructs a worktree with optional physical directory and Path Jail.
    pub fn new(
        worktree_id: impl Into<String>,
        fractal_ref: FractalRef,
        physical_path: Option<PathBuf>,
        jail: PathJail,
    ) -> Self {
        let scopes = jail.allowed_prefixes.clone();
        let projection = if scopes.is_empty() {
            ScopeProjection::full()
        } else {
            ScopeProjection::scoped(scopes)
        };
        Self {
            worktree_id: worktree_id.into(),
            fractal_ref,
            physical_path,
            jail,
            parent_ref: None,
            projection,
        }
    }

    /// Constructs a worktree with explicit parent reference and scope projection.
    pub fn with_projection(
        worktree_id: impl Into<String>,
        fractal_ref: FractalRef,
        parent_ref: Option<FractalRef>,
        physical_path: Option<PathBuf>,
        projection: ScopeProjection,
    ) -> Self {
        let jail = if projection.is_full {
            PathJail::unrestricted()
        } else {
            PathJail::new(projection.scopes.clone())
        };
        Self {
            worktree_id: worktree_id.into(),
            fractal_ref,
            physical_path,
            jail,
            parent_ref,
            projection,
        }
    }

    /// Asserts that a child worktree's scope is strictly subsumed by this worktree's scope.
    pub fn assert_child_scope_subsumed(&self, child: &FractalWorktree) -> FractalResult<()> {
        self.projection.assert_subsumes(&child.projection)
    }

    /// Checks if a proposed file change violates this worktree's Path Jail or projection exclusions.
    pub fn check_write(&self, relative_path: &str) -> FractalResult<()> {
        self.jail.assert_permitted(relative_path)?;
        if !self.projection.contains_path(relative_path) {
            return Err(topology_breach_err(
                relative_path,
                ("ProjectionExcludes", &self.projection.exclude_patterns),
                "Path Jail violation: write targets a path excluded by worktree scope projection",
            ));
        }
        Ok(())
    }

    /// Checks if this worktree has a dedicated physical directory on disk.
    pub fn has_physical_path(&self) -> bool {
        self.physical_path
            .as_ref()
            .is_some_and(|disk_path| disk_path.exists())
    }
}

#[cfg(test)]
mod tests {
    use super::{FractalWorktree, PathJail, ScopeProjection};
    use crate::refs::FractalRef;

    #[test]
    fn check_write_enforces_projection_exclude_patterns() {
        let projection =
            ScopeProjection::scoped(vec!["crates/fg-core".to_string()]).with_excludes(vec![
                "crates/fg-core/secret".to_string(),
                "*.tmp".to_string(),
            ]);
        let worktree = FractalWorktree::with_projection(
            "wt-excl-1",
            FractalRef::CardWorktree {
                cell_id: "cell-a".to_string(),
                card_id: "card-1".to_string(),
            },
            None,
            None,
            projection,
        );
        assert!(worktree.check_write("crates/fg-core/src/lib.rs").is_ok());
        assert!(worktree
            .check_write("crates/fg-core/secret/key.rs")
            .is_err());
        assert!(worktree
            .check_write("crates/fg-core/src/scratch.tmp")
            .is_err());
        assert!(worktree.check_write("crates/fg-other/src/lib.rs").is_err());

        let full_with_excl = ScopeProjection::full().with_excludes(vec!["*.secret".to_string()]);
        let full_wt = FractalWorktree::with_projection(
            "wt-full-excl",
            FractalRef::Trunk,
            None,
            None,
            full_with_excl,
        );
        assert!(full_wt.check_write("README.md").is_ok());
        assert!(full_wt.check_write("keys/prod.secret").is_err());
    }

    #[test]
    fn path_jail_enforces_directory_component_boundaries() {
        let jail = PathJail::new(vec!["crates/fg-core".to_string()]);
        assert!(jail.is_permitted("crates/fg-core/src/lib.rs"));
        assert!(jail.is_permitted("crates\\fg-core\\Cargo.toml"));
        assert!(!jail.is_permitted("crates/fg-core-evil/src/lib.rs"));

        let parent = ScopeProjection::scoped(vec!["crates/fg-core".to_string()]);
        let valid_child = ScopeProjection::scoped(vec!["crates/fg-core/src".to_string()]);
        let evil_child = ScopeProjection::scoped(vec!["crates/fg-core-evil".to_string()]);
        assert!(parent.assert_subsumes(&valid_child).is_ok());
        assert!(parent.assert_subsumes(&evil_child).is_err());

        let restricted_parent = ScopeProjection::scoped(vec!["crates/fg-core".to_string()])
            .with_excludes(vec![
                "crates/fg-core/secret".to_string(),
                "*.tmp".to_string(),
            ]);
        assert!(restricted_parent.contains_path("crates/fg-core/src/lib.rs"));
        assert!(!restricted_parent.contains_path("crates/fg-core/secret/key.rs"));
        assert!(!restricted_parent.contains_path("crates/fg-core/src/scratch.tmp"));

        let dropped_excl_child = ScopeProjection::scoped(vec!["crates/fg-core/src".to_string()]);
        assert!(restricted_parent
            .assert_subsumes(&dropped_excl_child)
            .is_err());

        let valid_subsumed_child = ScopeProjection::scoped(vec!["crates/fg-core/src".to_string()])
            .with_excludes(vec!["*.tmp".to_string()]);
        assert!(restricted_parent
            .assert_subsumes(&valid_subsumed_child)
            .is_ok());
    }

    #[test]
    fn contains_path_rejects_root_slashes_and_aligns_extension_case_with_core() {
        use fg_core::models::ProjectionTier;

        let full_proj = ScopeProjection::full().with_excludes(vec!["*.tmp".to_string()]);
        assert!(!full_proj.contains_path(""));
        assert!(!full_proj.contains_path("/"));
        assert!(!full_proj.contains_path("\\"));
        assert!(!full_proj.contains_path("///"));

        let core_scope = full_proj.to_projection_scope(ProjectionTier::IntegrationCell);
        assert_eq!(
            full_proj.contains_path("dir/file.tmp"),
            core_scope.admits("dir/file.tmp")
        );
        assert!(!full_proj.contains_path("dir/file.tmp"));
        assert_eq!(
            full_proj.contains_path("dir/file.TMP"),
            core_scope.admits("dir/file.TMP")
        );
        assert!(full_proj.contains_path("dir/file.TMP"));

        let parent = ScopeProjection::scoped(vec!["crates/fg-core".to_string()])
            .with_excludes(vec!["*.tmp".to_string()]);
        let upper_excl_child = ScopeProjection::scoped(vec!["crates/fg-core/src".to_string()])
            .with_excludes(vec!["*.TMP".to_string()]);
        assert!(
            parent.assert_subsumes(&upper_excl_child).is_err(),
            "case-mismatched *.TMP exclude must not satisfy parent *.tmp exclude"
        );
    }
}
