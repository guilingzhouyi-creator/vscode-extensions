//! Module: taxis_cmd::view_cmd::commits — Composable Revset & Fileset Commit Projection
//! File Path: src/bin/taxis_cmd/view_cmd/commits.rs
//! Architecture Role: Implements `taxis view commits [--revset R] [--fileset F] [--scope S]... [-n N]`.

use fg_algorithms::query::{FilesetExpr, RevsetExpr};
use fg_core::models::Oid;
use fractal_git::constants::cli::CliTag;

use super::super::common::{fail_fatal, print_json, reject, CliContext};
use super::super::repo_view::RepoView;
use super::revset_graph::RepoRevsetGraph;
use super::scope::build_effective_scope;

struct CommitsQueryArgs {
    revset_raw: String,
    fileset_raw: Option<String>,
    scope_rules: Vec<String>,
    limit: usize,
    ids_only: bool,
}

fn parse_commits_args(args: &[String]) -> Result<CommitsQueryArgs, String> {
    let mut parsed = CommitsQueryArgs {
        revset_raw: "all()".to_owned(),
        fileset_raw: None,
        scope_rules: Vec::new(),
        limit: 50,
        ids_only: false,
    };
    let mut cursor = 0usize;
    while cursor < args.len() {
        let arg = args[cursor].as_str();
        cursor += 1;
        match arg {
            "--ids-only" => parsed.ids_only = true,
            "--revset" => {
                let Some(expr) = args.get(cursor) else {
                    return Err("--revset requires an expression".to_owned());
                };
                parsed.revset_raw = expr.clone();
                cursor += 1;
            }
            "--fileset" => {
                let Some(expr) = args.get(cursor) else {
                    return Err("--fileset requires an expression".to_owned());
                };
                parsed.fileset_raw = Some(expr.clone());
                cursor += 1;
            }
            "--scope" => {
                let Some(rule) = args.get(cursor) else {
                    return Err("--scope requires a pattern or rule".to_owned());
                };
                parsed.scope_rules.push(rule.clone());
                cursor += 1;
            }
            "-n" | "--max-count" => {
                let Some(raw_n) = args.get(cursor) else {
                    return Err(format!("{arg} requires a positive integer"));
                };
                parsed.limit = raw_n
                    .parse()
                    .map_err(|err| format!("{arg} invalid integer: {err}"))?;
                cursor += 1;
            }
            other if other.starts_with("--revset=") => {
                if let Some((_, expr)) = other.split_once('=') {
                    parsed.revset_raw = expr.to_owned();
                }
            }
            other if other.starts_with("--fileset=") => {
                if let Some((_, expr)) = other.split_once('=') {
                    parsed.fileset_raw = Some(expr.to_owned());
                }
            }
            other if other.starts_with("--scope=") => {
                if let Some((_, rule)) = other.split_once('=') {
                    parsed.scope_rules.push(rule.to_owned());
                }
            }
            other => {
                return Err(format!(
                    "unsupported option '{other}' for 'taxis view commits'"
                ));
            }
        }
    }
    Ok(parsed)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct CommitHitJson {
    pub(crate) oid: String,
    pub(crate) tree: String,
    pub(crate) parents: Vec<String>,
    pub(crate) subject: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct ViewCommitsJson {
    pub(crate) ok: bool,
    pub(crate) engine: String,
    pub(crate) operation: String,
    pub(crate) revset: String,
    pub(crate) fileset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ids_only: Option<bool>,
    pub(crate) total_matched: usize,
    pub(crate) commits: Vec<CommitHitJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) daemon_forwarded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cache_hit: Option<bool>,
}

pub(crate) fn collect_commit_hits(
    graph: &RepoRevsetGraph<'_>,
    shown_oids: &[Oid],
    ids_only: bool,
) -> Vec<CommitHitJson> {
    let empty_subject = String::new();
    let mut commits = Vec::with_capacity(shown_oids.len());
    for oid in shown_oids {
        if ids_only {
            if let Ok(meta) = graph.commit_meta_of(oid) {
                commits.push(CommitHitJson {
                    oid: oid.to_hex(),
                    tree: meta.tree_oid.to_hex(),
                    parents: meta.parents.iter().map(Oid::to_hex).collect(),
                    subject: empty_subject.clone(),
                });
            }
        } else if let Ok((tree, parents, subject)) = graph.commit_summary_of(oid) {
            commits.push(CommitHitJson {
                oid: oid.to_hex(),
                tree: tree.to_hex(),
                parents: parents.iter().map(Oid::to_hex).collect(),
                subject,
            });
        }
    }
    commits
}

fn render_view_commits_output(
    ctx: &CliContext,
    query: &CommitsQueryArgs,
    payload: &ViewCommitsJson,
) {
    if ctx.json_mode {
        print_json(payload);
        return;
    }
    if query.ids_only {
        for commit in &payload.commits {
            println!("{}", commit.oid);
        }
        return;
    }
    println!(
        "View commits (revset='{}', matched={}, shown={}):",
        query.revset_raw,
        payload.total_matched,
        payload.commits.len()
    );
    for commit in &payload.commits {
        let short_oid = &commit.oid[..12.min(commit.oid.len())];
        println!("  {short_oid} {}", commit.subject);
    }
}

/// Executes `taxis view commits`.
pub(super) fn handle_view_commits(ctx: &CliContext, args: &[String]) {
    let query = match parse_commits_args(args) {
        Ok(parsed) => parsed,
        Err(reason) => reject(CliTag::ERROR, reason),
    };
    if query.scope_rules.is_empty() {
        if let Some(receipt) = super::super::daemon_cli_bridge::try_forward_view_commits(
            &ctx.git_dir,
            (
                &query.revset_raw,
                query.fileset_raw.as_deref(),
                query.limit,
                query.ids_only,
            ),
        ) {
            if let Ok(mut payload) = serde_json::from_str::<ViewCommitsJson>(&receipt.detail) {
                payload.daemon_forwarded = Some(true);
                payload.cache_hit = Some(receipt.cache_hit);
                render_view_commits_output(ctx, &query, &payload);
                return;
            }
        }
    }
    let revset = match RevsetExpr::parse(&query.revset_raw) {
        Ok(expr) => expr,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };
    let fileset = match query
        .fileset_raw
        .as_deref()
        .map(FilesetExpr::parse)
        .transpose()
    {
        Ok(expr) => expr,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };
    let view = match RepoView::open(ctx) {
        Ok(opened) => opened,
        Err(err) => fail_fatal(err),
    };
    let explicit_scope = if query.scope_rules.is_empty() {
        None
    } else {
        match build_effective_scope(&view, &query.scope_rules) {
            Ok(built) => built,
            Err(err) => reject(CliTag::ERROR, err),
        }
    };

    let graph = RepoRevsetGraph::open(&view);
    let mut matched_oids = match revset.evaluate(&graph) {
        Ok(oids) => oids,
        Err(err) => reject(CliTag::ERROR, err.to_string()),
    };

    if let Some(ref expr) = fileset {
        matched_oids.retain(|oid| {
            fg_algorithms::query::RevsetGraph::commit_touches_fileset(&graph, oid, expr)
                .unwrap_or(false)
        });
    }
    if let Some(ref scope) = explicit_scope {
        matched_oids.retain(|oid| graph.commit_touches_scope(oid, scope).unwrap_or(false));
    }

    let total_matched = matched_oids.len();
    let shown_oids = &matched_oids[..matched_oids.len().min(query.limit)];
    let commits = collect_commit_hits(&graph, shown_oids, query.ids_only);

    let payload = ViewCommitsJson {
        ok: true,
        engine: "taxis".to_owned(),
        operation: "view_commits".to_owned(),
        revset: query.revset_raw.clone(),
        fileset: query.fileset_raw.clone(),
        ids_only: query.ids_only.then_some(true),
        total_matched,
        commits,
        daemon_forwarded: None,
        cache_hit: None,
    };
    render_view_commits_output(ctx, &query, &payload);
}
