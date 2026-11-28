//! Module: taxis_cmd::ls_files — Detailed Index and Working Tree File Enumeration
//! File Path: src/bin/taxis_cmd/ls_files.rs
//! Architecture Role: Implements standard Git `ls-files` with full flag selection:
//!   cached, modified, deleted, untracked (others), unmerged, and ignored filters.
//! Dependencies & Triggers: Dispatched by `taxis ls-files`.
//! Responsibilities: High-performance filesystem walk, index comparison, ignore rule filtering,
//!   and stage-formatted or plain path rendering.
//! Exit Semantics & Design Rationale:
//!   - Defaults to `-c` (cached) if no selection flag is specified.
//!   - Multiple selection flags (`-c`, `-d`, `-m`, `-o`, `-u`) are additive, exactly matching Git.
//!   - Supports `-s` / `--stage` for staged slot inspection and `-z` for NUL termination.
//!
//! ### Domain Governance Rules (SSOT):
//! - `FGT-COR-001`: Core data model and error contract guard
//! - `FGT-GAT-001`: Subcommand gate and CLI surface guard

use std::collections::BTreeSet;
use std::fs;
use std::io::{BufWriter, ErrorKind, Write};
use std::path::Path;

use fg_core::error::{FractalError, FractalResult};
use fg_core::models::{compute_object_oid, IndexStage, ObjectKind, Oid};
use fg_index::{IgnoreMatcher, IndexEntry};
use fg_native::{ContainerReader, FlatIndxView, SectionTag};
use fractal_git::constants::cli::CliTag;

use super::common::{fail_fatal, print_json, reject, CliContext};
use super::native_index::map_native_err;
use super::repo_view::RepoView;
use super::tree_view::write_record;

/// Options parsed from command-line arguments for `ls-files`.
#[derive(Debug, Default, Clone)]
struct LsFilesOptions {
    show_cached: bool,
    show_deleted: bool,
    show_modified: bool,
    show_others: bool,
    show_unmerged: bool,
    show_ignored: bool,
    show_stage: bool,
    exclude_standard: bool,
    nul_terminated: bool,
    path_filters: Vec<String>,
}

impl LsFilesOptions {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut opts = Self::default();
        let mut explicit_selection = false;
        let mut raw_filters: Vec<&str> = Vec::new();

        for arg in args {
            match arg.as_str() {
                "-s" | "--stage" => {
                    opts.show_stage = true;
                    opts.show_cached = true;
                    explicit_selection = true;
                }
                "-z" => opts.nul_terminated = true,
                "-c" | "--cached" => {
                    opts.show_cached = true;
                    explicit_selection = true;
                }
                "-d" | "--deleted" => {
                    opts.show_deleted = true;
                    explicit_selection = true;
                }
                "-m" | "--modified" => {
                    opts.show_modified = true;
                    explicit_selection = true;
                }
                "-o" | "--others" => {
                    opts.show_others = true;
                    explicit_selection = true;
                }
                "-u" | "--unmerged" => {
                    opts.show_unmerged = true;
                    explicit_selection = true;
                }
                "-i" | "--ignored" => opts.show_ignored = true,
                "--exclude-standard" => opts.exclude_standard = true,
                other if other.starts_with('-') => {
                    return Err(format!("ls-files does not support the flag '{other}'"));
                }
                other => raw_filters.push(other.trim_end_matches('/')),
            }
        }
        opts.path_filters = raw_filters.into_iter().map(str::to_owned).collect();

        if !explicit_selection {
            opts.show_cached = true;
        }

        Ok(opts)
    }
}

/// One rendered line entry produced by `ls-files`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OutputEntry {
    path: String,
    stage_info: Option<(u32, String, u8)>,
}

impl OutputEntry {
    fn from_index(entry: &IndexEntry) -> Self {
        Self {
            path: entry.path.clone(),
            stage_info: Some((entry.mode.to_u32(), entry.oid.to_hex(), entry.stage.to_u8())),
        }
    }

    fn from_path(path: String) -> Self {
        Self {
            path,
            stage_info: None,
        }
    }
}

/// Dispatches the `taxis ls-files` command.
pub fn handle_ls_files(ctx: &CliContext) {
    let opts = match LsFilesOptions::parse(&ctx.args) {
        Ok(parsed) => parsed,
        Err(err) => reject(CliTag::ERROR, err),
    };
    if opts.show_cached
        && !opts.show_deleted
        && !opts.show_modified
        && !opts.show_others
        && !opts.show_unmerged
        && !opts.show_ignored
        && !opts.show_stage
        && !opts.nul_terminated
        && opts.path_filters.is_empty()
    {
        if let Some(receipt) = super::daemon_cli_bridge::try_forward_cached_entries(&ctx.git_dir) {
            if ctx.json_mode {
                print_json(&serde_json::json!({
                    "engine": "taxis",
                    "ok": true,
                    "operation": "ls-files",
                    "count": receipt.entries.len(),
                    "files": receipt.entries,
                    "daemon_forwarded": true,
                    "cache_hit": receipt.cache_hit,
                    "cache_generation": receipt.cache_generation,
                }));
            } else {
                for path in &receipt.entries {
                    println!("{path}");
                }
            }
            return;
        }
    }
    if is_cached_only_text_mode(ctx.json_mode, &opts) && try_stream_flat_indx(&ctx.git_dir, &opts) {
        return;
    }
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(open_err) => fail_fatal(open_err),
    };
    let index = match view.index_cow() {
        Ok(loaded) => loaded,
        Err(load_err) => reject(CliTag::ERROR, load_err),
    };
    let staged_entries: &[IndexEntry] = match &index {
        Some(loaded) => loaded.entries(),
        None => &[],
    };

    if is_cached_only_text_mode(ctx.json_mode, &opts) {
        stream_cached_entries(staged_entries, &opts);
        return;
    }

    let mut results = collect_ls_files_entries(&view, staged_entries, &opts);
    sort_ls_files_entries(&mut results);

    if ctx.json_mode {
        render_ls_files_json(&results);
    } else {
        render_ls_files_text(&results, &opts);
    }
}

fn is_cached_only_text_mode(json_mode: bool, opts: &LsFilesOptions) -> bool {
    !json_mode
        && opts.show_cached
        && !opts.show_deleted
        && !opts.show_modified
        && !opts.show_others
        && !opts.show_unmerged
        && !opts.show_ignored
}

/// Attempts the zero-`String`-allocation `FlatIndxView` fast path on primary `.taxis/repo.txc`
/// or linked-worktree `index.txi`. Returns `false` when no native index store exists.
fn try_stream_flat_indx(git_dir_arg: &Path, opts: &LsFilesOptions) -> bool {
    let git_dir = match super::repo_view_locate::locate_git_dir(git_dir_arg) {
        Ok(located) => located,
        Err(open_err) => fail_fatal(open_err),
    };
    let is_linked = super::repo_view_locate::is_linked_worktree(&git_dir);
    let source_path = if is_linked {
        let common_dir = super::repo_view_locate::resolve_common_dir(&git_dir);
        if !fg_native::container_path(&common_dir).is_file() {
            return false;
        }
        git_dir.join("index.txi")
    } else {
        fg_native::container_path(&git_dir)
    };
    if !source_path.is_file() {
        return is_linked;
    }
    let stdout = std::io::stdout();
    let mut sink = BufWriter::with_capacity(64 * 1024, stdout.lock());
    let stream_outcome = if is_linked {
        let bytes = match fs::read(&source_path) {
            Ok(raw) => raw,
            Err(io_err) => reject(CliTag::ERROR, FractalError::Io(io_err)),
        };
        FlatIndxView::parse(&bytes)
            .map_err(map_native_err)
            .and_then(|flat| stream_flat_view_to_writer(&flat, opts, &mut sink))
    } else {
        stream_flat_indx_from_container(&source_path, opts, &mut sink)
    };
    if let Err(err) = stream_outcome {
        reject(CliTag::ERROR, err);
    }
    true
}

/// Streams validated `INDX` entries directly from `.taxis/repo.txc` via selective seek-read.
fn stream_flat_indx_from_container<W: Write>(
    container_path: &Path,
    opts: &LsFilesOptions,
    sink: &mut W,
) -> FractalResult<()> {
    let mut reader = ContainerReader::open_fast(container_path).map_err(map_native_err)?;
    let Some(indx_bytes) = reader
        .read_optional_section(SectionTag::Indx)
        .map_err(map_native_err)?
    else {
        return Ok(());
    };
    let flat = FlatIndxView::parse(&indx_bytes).map_err(map_native_err)?;
    stream_flat_view_to_writer(&flat, opts, sink)
}

/// Streams entries from a borrowed [`FlatIndxView`] directly into `sink`.
fn stream_flat_view_to_writer<W: Write>(
    flat: &FlatIndxView<'_>,
    opts: &LsFilesOptions,
    sink: &mut W,
) -> FractalResult<()> {
    let terminator: &[u8] = if opts.nul_terminated { b"\0" } else { b"\n" };
    let mut hex_buf = [0u8; 64];
    let write_outcome: std::io::Result<()> = (|| {
        for entry in flat {
            if !matches_filters(entry.path, &opts.path_filters) {
                continue;
            }
            if opts.show_stage {
                let oid_hex = Oid::from_bytes(*entry.oid).to_hex_buf(&mut hex_buf);
                write!(sink, "{:06o} ", entry.mode.to_u32())?;
                sink.write_all(oid_hex.as_bytes())?;
                write!(sink, " {}\t", entry.stage.to_u8())?;
            }
            sink.write_all(entry.path.as_bytes())?;
            sink.write_all(terminator)?;
        }
        sink.flush()
    })();
    match write_outcome {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(FractalError::Io(err)),
    }
}

/// Zero-copy buffered streaming fast path for default `taxis ls-files` (`-c` / `-s`).
fn stream_cached_entries(staged_entries: &[IndexEntry], opts: &LsFilesOptions) {
    let stdout = std::io::stdout();
    let mut sink = BufWriter::with_capacity(64 * 1024, stdout.lock());
    let terminator: &[u8] = if opts.nul_terminated { b"\0" } else { b"\n" };
    for entry in staged_entries {
        if !matches_filters(&entry.path, &opts.path_filters) {
            continue;
        }
        if opts.show_stage {
            let _ = write!(
                sink,
                "{:06o} {} {}\t{}",
                entry.mode.to_u32(),
                entry.oid.to_hex(),
                entry.stage.to_u8(),
                entry.path
            );
            let _ = sink.write_all(terminator);
        } else {
            let _ = sink.write_all(entry.path.as_bytes());
            let _ = sink.write_all(terminator);
        }
    }
    let _ = sink.flush();
}

fn collect_ls_files_entries(
    view: &RepoView,
    staged_entries: &[IndexEntry],
    opts: &LsFilesOptions,
) -> Vec<OutputEntry> {
    let mut results = Vec::new();
    collect_index_based_entries(view.work_root(), staged_entries, opts, &mut results);

    if opts.show_others {
        let tracked_paths: BTreeSet<&str> =
            staged_entries.iter().map(|e| e.path.as_str()).collect();
        let matcher = (opts.exclude_standard || opts.show_ignored)
            .then(|| view.ignore_matcher().ok())
            .flatten();
        collect_others(
            view.work_root(),
            view.work_root(),
            &tracked_paths,
            matcher.as_ref(),
            opts.show_ignored,
            &opts.path_filters,
            &mut results,
        );
    }
    results
}

fn collect_index_based_entries(
    work_root: &Path,
    staged_entries: &[IndexEntry],
    opts: &LsFilesOptions,
    results: &mut Vec<OutputEntry>,
) {
    for entry in staged_entries {
        if !matches_filters(&entry.path, &opts.path_filters) {
            continue;
        }
        if opts.show_unmerged && entry.stage != IndexStage::Normal {
            results.push(OutputEntry::from_index(entry));
        }
        if opts.show_cached {
            results.push(OutputEntry::from_index(entry));
        }
        if entry.stage != IndexStage::Normal {
            continue;
        }
        if opts.show_deleted && !work_root.join(&entry.path).exists() {
            results.push(OutputEntry::from_path(entry.path.clone()));
        }
        if opts.show_modified && is_file_modified(work_root, entry) {
            results.push(OutputEntry::from_path(entry.path.clone()));
        }
    }
}

fn sort_ls_files_entries(results: &mut [OutputEntry]) {
    results.sort_by(|a, b| {
        let path_cmp = a.path.cmp(&b.path);
        if path_cmp != std::cmp::Ordering::Equal {
            return path_cmp;
        }
        let a_stage = a.stage_info.as_ref().map(|(_, _, s)| *s).unwrap_or(0);
        let b_stage = b.stage_info.as_ref().map(|(_, _, s)| *s).unwrap_or(0);
        a_stage.cmp(&b_stage)
    });
}

fn render_ls_files_json(results: &[OutputEntry]) {
    let rendered: Vec<serde_json::Value> = results
        .iter()
        .map(|entry| match &entry.stage_info {
            Some((mode, oid, stage)) => serde_json::json!({
                "path": entry.path,
                "mode": format!("{:06o}", mode),
                "oid": oid,
                "stage": stage,
            }),
            None => serde_json::json!({ "path": entry.path }),
        })
        .collect();
    print_json(&serde_json::json!({
        "engine": "taxis",
        "operation": "ls-files",
        "count": rendered.len(),
        "entries": rendered,
    }));
}

fn render_ls_files_text(results: &[OutputEntry], opts: &LsFilesOptions) {
    use std::fmt::Write as _;

    let stdout = std::io::stdout();
    let mut sink = BufWriter::with_capacity(64 * 1024, stdout.lock());
    let mut line_buf = String::with_capacity(128);
    for entry in results {
        line_buf.clear();
        match &entry.stage_info {
            Some((mode, oid, stage)) if opts.show_stage || opts.show_unmerged => {
                let _ = write!(line_buf, "{mode:06o} {oid} {stage}\t{}", entry.path);
            }
            _ => line_buf.push_str(&entry.path),
        }
        let _ = write_record(&mut sink, &line_buf, opts.nul_terminated);
    }
    let _ = sink.flush();
}

/// Checks if an entry's relative path matches explicit positional path filters.
fn matches_filters(path: &str, filters: &[String]) -> bool {
    filters.is_empty()
        || filters.iter().any(|filter| {
            path == filter
                || (path.len() > filter.len()
                    && path.starts_with(filter.as_str())
                    && path.as_bytes()[filter.len()] == b'/')
        })
}

/// Checks whether an indexed file is modified in the physical worktree.
fn is_file_modified(work_root: &Path, entry: &IndexEntry) -> bool {
    let abs_path = work_root.join(&entry.path);
    let Ok(meta) = fs::symlink_metadata(&abs_path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    // Fast path: file size mismatch implies modification
    if meta.len() != entry.size {
        return true;
    }
    // Content hash comparison
    let Ok(bytes) = fs::read(&abs_path) else {
        return false;
    };
    let current_oid = compute_object_oid(ObjectKind::Blob, &bytes);
    current_oid != entry.oid
}

/// Recursively scans worktree for untracked and/or ignored files.
fn collect_others(
    work_root: &Path,
    current_dir: &Path,
    tracked: &BTreeSet<&str>,
    matcher: Option<&IgnoreMatcher>,
    show_ignored_only: bool,
    filters: &[String],
    results: &mut Vec<OutputEntry>,
) {
    let Ok(dir_entries) = fs::read_dir(current_dir) else {
        return;
    };

    let mut subdirs = Vec::new();

    for dir_entry in dir_entries.flatten() {
        let file_name = dir_entry.file_name();
        let name_str = file_name.to_string_lossy();
        if name_str == ".git" || name_str == ".taxis" {
            continue;
        }

        let child_path = dir_entry.path();
        let Ok(rel_path) = child_path.strip_prefix(work_root) else {
            continue;
        };
        let rel_str = rel_path.to_string_lossy().replace('\\', "/");

        let Ok(file_type) = dir_entry.file_type() else {
            continue;
        };

        if file_type.is_dir() {
            let is_dir_ignored = matcher.is_some_and(|m| m.is_ignored(&rel_str, true));
            if !show_ignored_only && is_dir_ignored {
                // Whole directory ignored and not looking for ignored: skip descending
                continue;
            }
            subdirs.push(child_path);
        } else if file_type.is_file() || file_type.is_symlink() {
            if tracked.contains(rel_str.as_str()) {
                continue;
            }
            let is_file_ignored = matcher.is_some_and(|m| m.is_ignored(&rel_str, false));
            let keep = if show_ignored_only {
                is_file_ignored
            } else if matcher.is_some() {
                !is_file_ignored
            } else {
                true
            };

            if keep && matches_filters(&rel_str, filters) {
                results.push(OutputEntry::from_path(rel_str));
            }
        }
    }

    for subdir in subdirs {
        collect_others(
            work_root,
            &subdir,
            tracked,
            matcher,
            show_ignored_only,
            filters,
            results,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{map_native_err, stream_flat_view_to_writer, LsFilesOptions};
    use fg_core::error::FractalResult;
    use fg_core::models::{FileMode, Oid};
    use fg_native::{
        ConfSection, ContainerBuilder, ContainerView, FlatIndxView, HeadState,
        IndexEntry as NativeIndexEntry, IndxSection, LayoutMode, MetaSection, NativeError,
        OpLogSection, PromSection, RefsSection, SectionTag, WktrSection,
    };

    fn stream_flat_indx_to_writer<W: std::io::Write>(
        bytes: &[u8],
        opts: &LsFilesOptions,
        sink: &mut W,
    ) -> FractalResult<()> {
        let container = ContainerView::parse(bytes).map_err(map_native_err)?;
        let indx_bytes = match container.payload(SectionTag::Indx) {
            Ok(payload) => payload,
            Err(NativeError::MissingSection { .. }) => return Ok(()),
            Err(err) => return Err(map_native_err(err)),
        };
        let flat = FlatIndxView::parse(indx_bytes).map_err(map_native_err)?;
        stream_flat_view_to_writer(&flat, opts, sink)
    }

    fn build_container_with_indx(indx: IndxSection) -> Vec<u8> {
        let mut b = ContainerBuilder::new();
        let meta = MetaSection::new([7u8; 16], 1, LayoutMode::Dev);
        let head = HeadState::Symbolic {
            target: "refs/heads/main".to_owned(),
        };
        let add =
            |builder: &mut ContainerBuilder, tag, encoded: fg_native::NativeResult<Vec<u8>>| {
                builder
                    .add_section(tag, encoded.expect("enc"))
                    .expect("add");
            };
        add(&mut b, SectionTag::Meta, meta.encode());
        add(&mut b, SectionTag::Head, head.encode());
        add(&mut b, SectionTag::Refs, RefsSection::new().encode());
        add(&mut b, SectionTag::Conf, ConfSection::default().encode());
        add(&mut b, SectionTag::Indx, indx.encode());
        add(&mut b, SectionTag::OpLog, OpLogSection::default().encode());
        add(&mut b, SectionTag::Prom, PromSection::default().encode());
        add(&mut b, SectionTag::Wktr, WktrSection::default().encode());
        b.try_build().expect("container")
    }

    #[test]
    fn flat_indx_fast_path_streams_default_stage_nul_and_filters() {
        let oid_a = Oid::from_bytes([0xAB; 20]);
        let entries = vec![
            NativeIndexEntry::new("src/lib.rs", FileMode::RegularFile, oid_a),
            NativeIndexEntry::new(
                "src2/extra.rs",
                FileMode::RegularFile,
                Oid::from_bytes([0x12; 20]),
            ),
        ];
        let bytes = build_container_with_indx(IndxSection::from_entries(entries).expect("ok"));

        let (mut plain, default_opts) = (Vec::new(), LsFilesOptions::parse(&[]).expect("opts"));
        stream_flat_indx_to_writer(&bytes, &default_opts, &mut plain).expect("stream");
        assert_eq!(
            String::from_utf8(plain).expect("utf8"),
            "src/lib.rs\nsrc2/extra.rs\n"
        );

        let mut stage_out = Vec::new();
        let stage_opts =
            LsFilesOptions::parse(&["-s".into(), "-z".into(), "src".into()]).expect("opts");
        stream_flat_indx_to_writer(&bytes, &stage_opts, &mut stage_out).expect("stream");
        assert_eq!(
            String::from_utf8(stage_out).expect("utf8"),
            format!("100644 {} 0\tsrc/lib.rs\0", oid_a.to_hex())
        );

        let mut empty_out = Vec::new();
        let empty_bytes = build_container_with_indx(IndxSection::default());
        stream_flat_indx_to_writer(&empty_bytes, &default_opts, &mut empty_out).expect("empty");
        assert!(empty_out.is_empty());
    }

    struct FailingWriter {
        fail_after: usize,
        writes_seen: usize,
        kind: std::io::ErrorKind,
    }

    impl std::io::Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.writes_seen += 1;
            if self.writes_seen > self.fail_after {
                return Err(std::io::Error::new(self.kind, "simulated write failure"));
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn flat_indx_stream_stops_on_broken_pipe_and_propagates_other_io_errors() {
        let entries: Vec<NativeIndexEntry> = (0..10u8)
            .map(|idx| {
                NativeIndexEntry::new(
                    format!("dir/file_{idx}.rs"),
                    FileMode::RegularFile,
                    Oid::from_bytes([idx; 20]),
                )
            })
            .collect();
        let bytes = build_container_with_indx(IndxSection::from_entries(entries).expect("ok"));
        let opts = LsFilesOptions::parse(&[]).expect("opts");

        let mut pipe_sink = FailingWriter {
            fail_after: 1,
            writes_seen: 0,
            kind: std::io::ErrorKind::BrokenPipe,
        };
        assert!(stream_flat_indx_to_writer(&bytes, &opts, &mut pipe_sink).is_ok());
        assert_eq!(pipe_sink.writes_seen, 2);

        let mut io_err_sink = FailingWriter {
            fail_after: 1,
            writes_seen: 0,
            kind: std::io::ErrorKind::WriteZero,
        };
        let outcome = stream_flat_indx_to_writer(&bytes, &opts, &mut io_err_sink);
        assert!(matches!(outcome, Err(fg_core::error::FractalError::Io(_))));
        assert_eq!(io_err_sink.writes_seen, 2);
    }
}
