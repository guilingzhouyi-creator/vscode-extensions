//! Module: fg-core::models::file_taxonomy::compiled_index — O(1) Batch Path Classifier
//! File Path: crates/fg-core/src/models/file_taxonomy/compiled_index.rs
//! Architecture Role: Builds a pre-merged hash table of exact filenames, prefixes, compound
//!   extensions, and single extensions from [`FileTaxonomyPolicy`] so high-cardinality scans
//!   (50,000+ worktree projection files) classify every path in O(1) with zero per-file allocations.

use std::borrow::Cow;

use crate::models::hygiene_profile::HygieneCapabilities;
use crate::models::oid::{FastFxBuildHasher, FastFxMap};

use super::catalog::{
    COMPOUND_EXT_RULES, DEFAULT_EXT_RULES, PREFIX_FILENAME_RULES, SPECIAL_FILENAME_RULES,
};
use super::matcher::{
    apply_binary_downgrade, compound_suffix_of, extract_file_name, single_suffix_of,
    unknown_fallback_policy,
};
use super::normalize::{
    apply_hygiene_modulation, lowercase_ascii_into, starts_with_ignore_ascii_case,
};
use super::{ExtensionRule, FileTaxonomyPolicy, ResolvedFilePolicy, MAX_EXTENSION_KEY_LEN};

type TaxonomyMap = FastFxMap<Cow<'static, str>, ResolvedFilePolicy>;

/// Pre-compiled O(1) lookup index built once per projection preflight or commit batch.
#[derive(Debug, Clone)]
pub struct CompiledTaxonomyIndex {
    exact_map: TaxonomyMap,
    override_prefixes: Vec<(String, ResolvedFilePolicy)>,
    builtin_prefixes: Vec<(&'static str, ResolvedFilePolicy)>,
    ext_map: TaxonomyMap,
    strict_reject_unknown_extensions: bool,
}

impl CompiledTaxonomyIndex {
    /// Compiles built-in defaults overlaid by `policy.overrides` into O(1) lookup tables.
    #[must_use]
    pub fn compile(policy: &FileTaxonomyPolicy) -> Self {
        let mut exact_map = TaxonomyMap::with_capacity_and_hasher(
            SPECIAL_FILENAME_RULES.len() + 8,
            FastFxBuildHasher::default(),
        );
        let mut override_prefixes: Vec<(String, ResolvedFilePolicy)> = Vec::new();
        let mut builtin_prefixes: Vec<(&'static str, ResolvedFilePolicy)> =
            Vec::with_capacity(PREFIX_FILENAME_RULES.len());
        let mut ext_map = TaxonomyMap::with_capacity_and_hasher(
            DEFAULT_EXT_RULES.len() + COMPOUND_EXT_RULES.len() + policy.overrides.len(),
            FastFxBuildHasher::default(),
        );

        for rule in SPECIAL_FILENAME_RULES {
            exact_map.insert(Cow::Borrowed(rule.key), rule.policy);
        }
        for rule in PREFIX_FILENAME_RULES {
            if let Some(stem) = rule.key.strip_prefix("prefix:") {
                push_static_prefix_entry(&mut builtin_prefixes, stem, rule.policy);
            }
        }
        for rule in COMPOUND_EXT_RULES.iter().chain(DEFAULT_EXT_RULES.iter()) {
            ext_map.insert(Cow::Borrowed(rule.key), rule.policy);
        }

        // Pass 1: non-`exact:` overrides (prefix, dotfile/ext, bare special filename).
        for custom in &policy.overrides {
            apply_non_exact_override(
                custom,
                (&mut exact_map, &mut ext_map),
                &mut override_prefixes,
            );
        }
        // Pass 2: explicit `exact:` overrides always win over bare or dot-prefixed keys in `exact_map`.
        for custom in &policy.overrides {
            if let Some(exact) = custom.extension.strip_prefix("exact:") {
                insert_owned_entry(&mut exact_map, exact, custom.to_resolved(true, true));
            }
        }

        sort_prefixes_longest_first(&mut override_prefixes);
        sort_prefixes_longest_first(&mut builtin_prefixes);

        Self {
            exact_map,
            override_prefixes,
            builtin_prefixes,
            ext_map,
            strict_reject_unknown_extensions: policy.strict_reject_unknown_extensions,
        }
    }

    /// Classifies `rel_path` in O(1) without heap allocation.
    #[must_use]
    pub fn classify_path(&self, rel_path: &str, is_binary: bool) -> ResolvedFilePolicy {
        let file_name = extract_file_name(rel_path);
        let mut lower_buf = [0u8; MAX_EXTENSION_KEY_LEN];

        let base = 'classify: {
            if let Some(lower_name) = lowercase_ascii_into(file_name, &mut lower_buf) {
                if let Some(&exact) = self.exact_map.get(lower_name) {
                    break 'classify exact;
                }
            }
            if let Some(prefixed) = self.match_prefix(file_name) {
                break 'classify prefixed;
            }
            if let Some(compound) = compound_suffix_of(file_name)
                .and_then(|s| lowercase_ascii_into(s, &mut lower_buf))
                .and_then(|key| self.ext_map.get(key).copied())
            {
                break 'classify compound;
            }
            if let Some(single) = single_suffix_of(file_name)
                .and_then(|s| lowercase_ascii_into(s, &mut lower_buf))
                .and_then(|key| self.ext_map.get(key).copied())
            {
                break 'classify single;
            }
            unknown_fallback_policy(self.strict_reject_unknown_extensions)
        };

        apply_binary_downgrade(base, is_binary)
    }

    /// Classifies `rel_path` in O(1) and modulates un-overridden rules by `hygiene`.
    #[must_use]
    pub fn classify_for_hygiene(
        &self,
        rel_path: &str,
        is_binary: bool,
        hygiene: HygieneCapabilities,
    ) -> ResolvedFilePolicy {
        let base = self.classify_path(rel_path, is_binary);
        apply_hygiene_modulation(rel_path, base, is_binary, hygiene)
    }

    fn match_prefix(&self, file_name: &str) -> Option<ResolvedFilePolicy> {
        for (stem, policy) in &self.override_prefixes {
            if starts_with_ignore_ascii_case(file_name, stem.as_str()) {
                return Some(*policy);
            }
        }
        for &(stem, policy) in &self.builtin_prefixes {
            if starts_with_ignore_ascii_case(file_name, stem) {
                return Some(policy);
            }
        }
        None
    }
}

fn insert_owned_entry(map: &mut TaxonomyMap, key: &str, policy: ResolvedFilePolicy) {
    map.insert(Cow::Owned(key.to_owned()), policy);
}

fn push_static_prefix_entry(
    list: &mut Vec<(&'static str, ResolvedFilePolicy)>,
    stem: &'static str,
    policy: ResolvedFilePolicy,
) {
    if let Some(slot) = list.iter_mut().find(|(existing, _)| *existing == stem) {
        slot.1 = policy;
    } else {
        list.push((stem, policy));
    }
}

fn push_prefix_entry(
    list: &mut Vec<(String, ResolvedFilePolicy)>,
    stem: &str,
    policy: ResolvedFilePolicy,
) {
    if let Some(slot) = list.iter_mut().find(|(existing, _)| existing == stem) {
        slot.1 = policy;
    } else {
        list.push((stem.to_owned(), policy));
    }
}

fn apply_non_exact_override(
    custom: &ExtensionRule,
    maps: (&mut TaxonomyMap, &mut TaxonomyMap),
    override_prefixes: &mut Vec<(String, ResolvedFilePolicy)>,
) {
    if custom.extension.starts_with("exact:") {
        return;
    }
    let (exact_map, ext_map) = maps;
    let resolved = custom.to_resolved(true, true);
    if let Some(stem) = custom.extension.strip_prefix("prefix:") {
        push_prefix_entry(override_prefixes, stem, resolved);
    } else if custom.extension.starts_with('.') {
        ext_map.insert(Cow::Owned(custom.extension.clone()), resolved);
        exact_map.insert(Cow::Owned(custom.extension.clone()), resolved);
    } else {
        exact_map.insert(Cow::Owned(custom.extension.clone()), resolved);
    }
}

fn sort_prefixes_longest_first<S: AsRef<str>>(list: &mut [(S, ResolvedFilePolicy)]) {
    list.sort_by(|left, right| {
        right
            .0
            .as_ref()
            .len()
            .cmp(&left.0.as_ref().len())
            .then_with(|| left.0.as_ref().cmp(right.0.as_ref()))
    });
}
