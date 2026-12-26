//! Module: taxis_cmd::status — Three-Way Status Report
//! File Path: src/bin/taxis_cmd/status.rs
//! Architecture Role: Compares `HEAD`, the index, and the worktree, which is the definition of a
//!   status report. Produces `--porcelain=v1 -z` output compatible with Git's.
//! Dependencies & Triggers: Dispatched by `taxis status`; also supplies the file list `diff` walks.
//! Responsibilities: Status entry abstraction, CLI option dispatch, and porcelain rendering.
//! Exit Semantics & Design Rationale:
//!   - Supports human-readable Git-compatible porcelain, short, long, and JSON outputs.
//!   - Logic decoupled into `status_collect` and `status_render` to enforce single responsibility.

use fractal_git::constants::cli::CliTag;

use super::common::{fail_fatal, print_json, reject, CliContext};
use super::repo_view::RepoView;
use super::status_render::{branch_header, render_long};

pub use super::status_collect::{
    collect_status, collect_status_entries_with_options, collect_status_with_untracked,
};
use super::tree_view::write_record;

/// Status code for an unmodified side.
pub const CODE_UNCHANGED: char = ' ';

/// Status code for an added path.
pub const CODE_ADDED: char = 'A';

/// Status code for a modified path.
pub const CODE_MODIFIED: char = 'M';

/// Status code for a deleted path.
pub const CODE_DELETED: char = 'D';

/// Status code for a path that survived a rename.
pub const CODE_RENAMED: char = 'R';

/// Status code marking a merge conflict.
pub const CODE_UNMERGED: char = 'U';

/// Index-side character reserved for untracked paths.
pub const CODE_UNTRACKED: char = '?';

const OPT_NUL: &str = "-z";
const OPT_VERBOSE_SHORT: &str = "-v";
const OPT_VERBOSE_LONG: &str = "--verbose";
const OPT_LONG: &str = "--long";
const OPT_SHORT: &str = "--short";
const OPT_SHORT_FLAG: &str = "-s";
const OPT_PORCELAIN: &str = "--porcelain";
const OPT_PORCELAIN_V1: &str = "--porcelain=v1";
const OPT_PORCELAIN_V2: &str = "--porcelain=v2";
const OPT_BRANCH: &str = "--branch";
const OPT_BRANCH_SHORT: &str = "-b";

/// One report line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// Index-side status character.
    pub index_code: char,
    /// Worktree-side status character.
    pub worktree_code: char,
    /// Repository-relative path with `/` separators. For a rename this is the new path.
    pub path: String,
    /// Path the file came from when this entry is a rename; `None` for every other status.
    pub rename_from: Option<String>,
    /// Similarity on Git's 0..=60000 scale when this entry is a rename; `None` otherwise.
    pub score: Option<u32>,
}

impl StatusEntry {
    /// Creates an entry from its two codes and path.
    pub fn new(index_code: char, worktree_code: char, path: impl Into<String>) -> Self {
        Self {
            index_code,
            worktree_code,
            path: path.into(),
            rename_from: None,
            score: None,
        }
    }

    /// Creates an entry that records a rename from `from` to `path`.
    pub fn with_rename(
        index_code: char,
        worktree_code: char,
        path: impl Into<String>,
        from: impl Into<String>,
        score: u32,
    ) -> Self {
        Self {
            index_code,
            worktree_code,
            path: path.into(),
            rename_from: Some(from.into()),
            score: Some(score),
        }
    }

    /// Renders the two-character code Git prints.
    pub fn code(&self) -> String {
        if self.index_code == CODE_UNTRACKED {
            return "??".to_string();
        }
        format!("{}{}", self.index_code, self.worktree_code)
    }

    /// Renders the record text without its terminator.
    pub fn record_text(&self, nul_terminated: bool) -> String {
        let code = self.code();
        match (&self.rename_from, nul_terminated) {
            (Some(from), false) => format!("{code} {from} -> {}", self.path),
            _ => format!("{code} {}", self.path),
        }
    }

    /// Reports whether this entry describes an unresolved merge conflict.
    pub fn is_conflicted(&self) -> bool {
        self.index_code == CODE_UNMERGED || self.worktree_code == CODE_UNMERGED
    }

    /// Reports whether the change is staged.
    pub fn is_staged(&self) -> bool {
        self.index_code != CODE_UNCHANGED && self.index_code != CODE_UNTRACKED
    }

    /// Reports whether the change exists only in the worktree.
    pub fn is_unstaged(&self) -> bool {
        self.worktree_code != CODE_UNCHANGED && self.index_code != CODE_UNTRACKED
    }

    /// Reports whether this path is untracked.
    pub fn is_untracked(&self) -> bool {
        self.index_code == CODE_UNTRACKED
    }
}

/// Controls how `taxis status` discovers and formats untracked worktree files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UntrackedMode {
    /// Omit untracked files completely (`-uno` / `--untracked-files=no`).
    No,
    /// Collapse purely untracked directories to `<dir>/` (`-unormal`, default).
    #[default]
    Normal,
    /// Expand untracked directories to list every non-ignored file individually (`-u` / `-uall`).
    All,
}

/// Structured options governing `taxis status` collection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusOptions {
    /// Untracked file discovery and collapsing mode.
    pub untracked: UntrackedMode,
    /// Normalized repository-relative pathspecs; empty inspects the entire worktree.
    pub pathspecs: Vec<String>,
}

/// Output flavour for `taxis status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusFormat {
    /// Human-readable long form, the default.
    Long,
    /// One record per path.
    Short,
    /// Porcelain v1, the stable machine form.
    Porcelain,
    /// Porcelain v2, structured machine form with mode/oid columns and optional branch headers.
    PorcelainV2,
}

struct ParsedStatusFlags {
    nul_terminated: bool,
    format: StatusFormat,
    show_branch: bool,
    options: StatusOptions,
}

fn normalize_status_pathspec(raw: &str) -> String {
    let mut normalized = if raw.contains('\\') {
        raw.replace('\\', "/")
    } else {
        raw.to_owned()
    };
    while let Some(stripped) = normalized.strip_prefix("./") {
        normalized = stripped.to_owned();
    }
    while normalized.ends_with('/') {
        normalized.pop();
    }
    if normalized == "." {
        normalized.clear();
    }
    normalized
}

fn parse_status_flags(args: &[String]) -> Result<ParsedStatusFlags, String> {
    let mut flags = ParsedStatusFlags {
        nul_terminated: false,
        format: StatusFormat::Long,
        show_branch: false,
        options: StatusOptions::default(),
    };
    let mut after_dashdash = false;
    let mut match_all_paths = false;

    for argument in args {
        if after_dashdash {
            let spec = normalize_status_pathspec(argument);
            if spec.is_empty() {
                match_all_paths = true;
            } else {
                flags.options.pathspecs.push(spec);
            }
            continue;
        }
        match argument.as_str() {
            "--" => after_dashdash = true,
            OPT_NUL => flags.nul_terminated = true,
            OPT_LONG | OPT_VERBOSE_SHORT | OPT_VERBOSE_LONG => flags.format = StatusFormat::Long,
            OPT_SHORT | OPT_SHORT_FLAG => flags.format = StatusFormat::Short,
            OPT_PORCELAIN | OPT_PORCELAIN_V1 => flags.format = StatusFormat::Porcelain,
            OPT_PORCELAIN_V2 => flags.format = StatusFormat::PorcelainV2,
            OPT_BRANCH_SHORT | OPT_BRANCH => flags.show_branch = true,
            "-uno" | "--untracked-files=no" => flags.options.untracked = UntrackedMode::No,
            "-unormal" | "--untracked-files=normal" => {
                flags.options.untracked = UntrackedMode::Normal;
            }
            "-u" | "-uall" | "--untracked-files" | "--untracked-files=all" => {
                flags.options.untracked = UntrackedMode::All;
            }
            other if other.starts_with('-') => return Err(unknown_status_flag_msg(other)),
            positional => {
                let spec = normalize_status_pathspec(positional);
                if spec.is_empty() {
                    match_all_paths = true;
                } else {
                    flags.options.pathspecs.push(spec);
                }
            }
        }
    }
    if match_all_paths {
        flags.options.pathspecs.clear();
    }
    Ok(flags)
}

#[cold]
fn unknown_status_flag_msg(flag: &str) -> String {
    flag.to_string()
}

fn render_status_by_format(view: &RepoView, entries: &[StatusEntry], flags: &ParsedStatusFlags) {
    match flags.format {
        StatusFormat::Long => render_long(view, entries),
        StatusFormat::Short | StatusFormat::Porcelain => {
            render_records(view, entries, flags.nul_terminated, flags.show_branch);
        }
        StatusFormat::PorcelainV2 => {
            render_porcelain_v2(view, entries, flags.nul_terminated, flags.show_branch);
        }
    }
}

/// Dispatches `taxis status`.
pub fn handle_status(ctx: &CliContext) {
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(open_err) => fail_fatal(open_err),
    };

    let flags = match parse_status_flags(&ctx.args) {
        Ok(f) => f,
        Err(flag) => reject(
            CliTag::ERROR,
            format!("status does not support the flag '{flag}'"),
        ),
    };

    let entries = match collect_status_entries_with_options(&view, &flags.options) {
        Ok(collected) => collected,
        Err(status_err) => reject(CliTag::ERROR, status_err),
    };

    if ctx.json_mode {
        report_json(&view, &entries);
        return;
    }

    render_status_by_format(&view, &entries, &flags);
}

/// Renders the record-per-line forms.
fn render_records(
    view: &RepoView,
    entries: &[StatusEntry],
    nul_terminated: bool,
    show_branch: bool,
) {
    let mut sink = std::io::stdout();
    if show_branch {
        let _ = write_record(&mut sink, &branch_header(view), nul_terminated);
    }
    for entry in entries {
        let _ = write_record(
            &mut sink,
            &entry.record_text(nul_terminated),
            nul_terminated,
        );
        if nul_terminated {
            if let Some(from) = &entry.rename_from {
                let _ = write_record(&mut sink, from, true);
            }
        }
    }
}

/// Renders Porcelain v2 records (`# branch.*`, `1 <XY> ...`, `2 <XY> ...`, `? <path>`).
fn render_porcelain_v2(
    view: &RepoView,
    entries: &[StatusEntry],
    nul_terminated: bool,
    show_branch: bool,
) {
    let mut sink = std::io::stdout();
    let needs_entry_details = entries.iter().any(|entry| !entry.is_untracked());
    let effective = if show_branch || needs_entry_details {
        view.effective_head_commit().ok().flatten()
    } else {
        None
    };
    if show_branch {
        render_porcelain_v2_branch_headers(view, effective.as_ref(), nul_terminated, &mut sink);
    }
    if entries.is_empty() {
        return;
    }

    let head_tree_oid = if needs_entry_details {
        effective
            .as_ref()
            .and_then(|(_, oid)| view.object(oid).ok())
            .and_then(|obj| super::repo_view::parse_commit_tree(&obj.payload).ok())
    } else {
        None
    };

    if needs_entry_details {
        let rendered_via_flat = view
            .with_flat_indx(|flat| {
                for entry in entries {
                    let meta = if entry.is_untracked() {
                        (None, None)
                    } else {
                        (
                            resolve_head_entry(view, head_tree_oid, entry),
                            lookup_flat_index_entry(flat, &entry.path),
                        )
                    };
                    render_porcelain_v2_entry(entry, meta, nul_terminated, &mut sink);
                }
                Ok(())
            })
            .ok()
            .flatten()
            .is_some();
        if rendered_via_flat {
            return;
        }
    }

    let fallback_index = if needs_entry_details {
        view.index_cow().ok().flatten()
    } else {
        None
    };
    for entry in entries {
        let meta = if entry.is_untracked() {
            (None, None)
        } else {
            let head_entry = resolve_head_entry(view, head_tree_oid, entry);
            let idx_entry = fallback_index
                .as_deref()
                .and_then(|idx| lookup_staging_index_entry(idx, &entry.path));
            (head_entry, idx_entry)
        };
        render_porcelain_v2_entry(entry, meta, nul_terminated, &mut sink);
    }
}

const PORCELAIN_V2_STAGE_ORDER: [fg_core::models::IndexStage; 4] = [
    fg_core::models::IndexStage::Normal,
    fg_core::models::IndexStage::Ours,
    fg_core::models::IndexStage::Theirs,
    fg_core::models::IndexStage::Base,
];

fn resolve_head_entry(
    view: &RepoView,
    head_tree_oid: Option<fg_core::models::Oid>,
    entry: &StatusEntry,
) -> Option<super::tree_view::TreeEntry> {
    let head_lookup_path = entry.rename_from.as_deref().unwrap_or(&entry.path);
    head_tree_oid
        .and_then(|tree| super::path_filter::resolve_entry_in_tree(view, &tree, head_lookup_path))
}

fn lookup_flat_index_entry(
    flat: &fg_native::FlatIndxView<'_>,
    path: &str,
) -> Option<super::tree_view::TreeEntry> {
    PORCELAIN_V2_STAGE_ORDER.iter().find_map(|&stage| {
        flat.find_by_path(path, stage)
            .map(|rec| super::tree_view::TreeEntry {
                mode: rec.mode,
                oid: fg_core::models::Oid::from_bytes(*rec.oid),
            })
    })
}

fn lookup_staging_index_entry(
    index: &super::native_index::StagingIndex,
    path: &str,
) -> Option<super::tree_view::TreeEntry> {
    let staged = index.entries();
    PORCELAIN_V2_STAGE_ORDER.iter().find_map(|&stage| {
        staged
            .binary_search_by(|rec| (rec.path.as_str(), rec.stage).cmp(&(path, stage)))
            .ok()
            .map(|idx| super::tree_view::TreeEntry {
                mode: staged[idx].mode,
                oid: staged[idx].oid,
            })
    })
}

fn render_porcelain_v2_branch_headers(
    view: &RepoView,
    effective: Option<&(String, fg_core::models::Oid)>,
    nul_terminated: bool,
    sink: &mut impl std::io::Write,
) {
    let oid_str = effective
        .map(|(_, oid)| oid.to_hex())
        .unwrap_or_else(|| "(initial)".to_string());
    let head_str = view
        .head_branch()
        .ok()
        .flatten()
        .map(|(name, _)| name)
        .unwrap_or_else(|| "(detached)".to_string());
    let _ = write_record(sink, &format!("# branch.oid {oid_str}"), nul_terminated);
    let _ = write_record(sink, &format!("# branch.head {head_str}"), nul_terminated);
}

fn render_porcelain_v2_entry(
    entry: &StatusEntry,
    entries_meta: (
        Option<super::tree_view::TreeEntry>,
        Option<super::tree_view::TreeEntry>,
    ),
    nul_terminated: bool,
    sink: &mut impl std::io::Write,
) {
    let (head_entry, idx_entry) = entries_meta;
    if entry.is_untracked() {
        let _ = write_record(sink, &format!("? {}", entry.path), nul_terminated);
        return;
    }
    let x = if entry.index_code == CODE_UNCHANGED {
        '.'
    } else {
        entry.index_code
    };
    let y = if entry.worktree_code == CODE_UNCHANGED {
        '.'
    } else {
        entry.worktree_code
    };
    let zero_hex = fg_core::models::Oid::ZERO.to_hex();

    let m_h = head_entry
        .map(|e| format!("{:06o}", e.mode.to_u32()))
        .unwrap_or_else(|| "000000".to_string());
    let m_i = idx_entry
        .map(|e| format!("{:06o}", e.mode.to_u32()))
        .unwrap_or_else(|| "000000".to_string());
    let m_w = if entry.worktree_code == CODE_DELETED || idx_entry.is_none() {
        "000000".to_string()
    } else {
        m_i.clone()
    };
    let h_h = head_entry
        .map(|e| e.oid.to_hex())
        .unwrap_or_else(|| zero_hex.clone());
    let h_i = idx_entry.map(|e| e.oid.to_hex()).unwrap_or(zero_hex);

    let Some(orig) = &entry.rename_from else {
        let line = format!("1 {x}{y} N... {m_h} {m_i} {m_w} {h_h} {h_i} {}", entry.path);
        let _ = write_record(sink, &line, nul_terminated);
        return;
    };
    let pct = entry
        .score
        .map(|s| (s * 100 + 30_000) / 60_000)
        .unwrap_or(100);
    if nul_terminated {
        let line = format!(
            "2 {x}{y} N... {m_h} {m_i} {m_w} {h_h} {h_i} R{pct} {}",
            entry.path
        );
        let _ = write_record(sink, &line, true);
        let _ = write_record(sink, orig, true);
    } else {
        let line = format!(
            "2 {x}{y} N... {m_h} {m_i} {m_w} {h_h} {h_i} R{pct} {}\t{orig}",
            entry.path
        );
        let _ = write_record(sink, &line, false);
    }
}

/// Renders the status report as JSON.
fn report_json(view: &RepoView, entries: &[StatusEntry]) {
    let rendered: Vec<serde_json::Value> = entries
        .iter()
        .map(|entry| {
            serde_json::json!({
                "code": entry.code(),
                "path": entry.path,
                "staged": entry.is_staged(),
                "unstaged": entry.is_unstaged(),
                "untracked": entry.is_untracked(),
                "conflicted": entry.is_conflicted(),
            })
        })
        .collect();
    let payload = serde_json::json!({
        "engine": "taxis",
        "operation": "status",
        "git_dir": view.git_dir().display().to_string(),
        "pack_count": view.pack_count(),
        "entry_count": rendered.len(),
        "entries": rendered,
    });
    print_json(&payload);
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
