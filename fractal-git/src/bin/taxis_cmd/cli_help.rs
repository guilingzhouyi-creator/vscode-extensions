//! Module: taxis_cmd::cli_help — Taxis CLI Banner & Help Renderer
//! File Path: src/bin/taxis_cmd/cli_help.rs
//! Architecture Role: Renders canonical edition banner, version matrix, and CLI usage guide
//!   shared between `taxis` and `taxis-dev`.

use super::cli_root::compiled_build_features;
use super::common::CliContext;

pub(crate) fn handle_version(_ctx: &CliContext) {
    print_banner();
    let edition = fg_core::constants::Edition::CURRENT;
    let capabilities = edition.capabilities();
    println!("Version: 0.1.0 (Rust Stable, 11 Kernel Subsystems)");
    println!("Edition: {}", edition.as_str());
    println!("  {}", edition.description());
    println!("  build_features: {}", compiled_build_features());
    println!(
        "  capabilities: network_transport={} multi_repo_coordination={} local_git_parity={}",
        capabilities.network_transport,
        capabilities.multi_repo_coordination,
        capabilities.local_git_parity
    );
    for planned in fg_core::constants::PLANNED_CAPABILITIES {
        if capabilities.allows(planned.name) {
            continue;
        }
        println!("  planned {}: {}", planned.name, planned.landing_point);
    }
}

pub(crate) fn handle_help(_ctx: &CliContext) {
    print_help();
}

pub(crate) fn print_banner() {
    print!(
        "=== Taxis (Fractal Git) Engine v0.1.0 [{} edition] ===\n\
         Agent-Native In-Memory CAS & Fractal Version Matrix\n\
         SSOT Rules: FGT-COR-001 through FGT-CAS-001\n\n",
        fg_core::constants::Edition::CURRENT.as_str()
    );
}

pub(crate) fn print_help() {
    print_banner();
    print!(
        r#"Usage: taxis <command> [options]

Native Fractal Commands (with Git Alias Mappings):
  init               Create a Taxis-native repository (--dev | --release)
  doctor             Inspect repository layout & section integrity
  relocate           Move a repository between the workspace and the store layout
  status,   st       Display fractal ref topology, staged index & quota status
  view               Inspect projection scopes, filesets, revsets, overlay layers, and OPLG diffs
  branch,   br       List, create, delete, or verify branches (Trunk/Cell/Card/Sub)
  commit,   ci       Create atomic commit with agent metadata
  update-ref         Update, read or delete a reference (CAS guard supported)
  symbolic-ref       Read or set HEAD's symbolic target
  merge-base         Find the best common ancestor; --is-ancestor for a predicate
  reflog             Show reference update history from the operation ledger
  diff,     di       Show working tree, index, or revision tree diffs
  checkout, co       Switch fractal worktree or git reference (-b to create branch)
  merge,    mg       3-Way hierarchical branch merge with fast-forward and conflict markers
  reset              Reset HEAD, index, or worktree (--soft | --mixed | --hard)
  tag                Create, list, or delete lightweight and annotated Git tags
  cherry-pick, cp    Apply commit delta onto current HEAD branch
  revert             Create inverse commit delta reverting a past commit
  apply              Apply a patch to files and/or to the index (--stat, --check, --cached)
  range-diff         Compare two commit ranges
  cherry             Find commits yet to be applied to upstream (-v)
  patch-id           Compute unique ID for a patch from stdin
  merge-tree         Perform 3-way tree merge without touching index or worktree
  mktree             Build a tree-object from ls-tree formatted text
  read-tree          Read tree information into the index (-u, --prefix)
  mktag              Creates a tag object with extra validation
  name-rev           Find symbolic names for given revs (--tags)
  verify-commit      Check cryptographic signature of commits (--raw, --verbose)
  verify-tag         Check the cryptographic signature of tags (--raw, --verbose)
  stash              Shelve and restore uncommitted changes (push, pop, apply, list, drop)
  rebase,   rb       Replay branch commits linearly onto an upstream tip
  undo               Revert repository state to predecessor operation (Jujutsu-style)
  operation, op      Inspect JJ-style Operation Log & agent timeline (log, --limit, --anomalies, --compact)
  verify,   check    Run pre-receive guard, conflict marker scanner & quota checks
  policy             Manage sealed .taxis-policy.txp vault (hygiene, ext, hook, log-gc, limits)
  authority, auth    Issue or verify HMAC authority credentials (--subject / --token)
  archive            Package tree-ish object states into streaming Tar, Tar.gz, or Zip archives
  unarchive, extract Extract Zip, Tar, Tar.gz, or Bundle in-place with SpacePlan preflight (--dry-run, --to-odb)
  bundle             Create, verify, list-heads, or unbundle Git bundle v2 packages in-place
  reclaim            Trigger worktree & sandbox reclamation (or 'worktree prune')
  prune              Prune all unreachable loose objects from the object database
  clean              Remove untracked files from the working tree (-f, -d, -n)
  gc                 Cleanup unnecessary files and optimize the local repository
  fsck               Verify the connectivity and validity of objects in the database
  repack             Consolidate loose objects into Git packfiles and index v2 (--async, --low-disk, --window)
  remote             Manage set of tracked repositories (list, add, remove, get-url)
  fetch              Local transports only; network is disabled in this edition
  push               Local transports only; network is disabled in this edition
  pull               Local transports only; network is disabled in this edition
  config,   cfg      Get and set repository or global options (--global, --local, -f)
  submodule, sub     Initialize, update, inspect, or sync submodules (status, init, sync, add)
  project,  pj       Manage controlled project leases and hierarchical TTL (list, register, renew, evict)
  quarantine, quar   Manage elastic quarantine stash for unauthorized changes (list, show, restore, discard)
  worktree, wt       List, add, remove, lock, unlock, or prune scoped worktree projections
  blackboard, bb     Manage concurrent SubAgent intent leases (claim, check, release, list)
  promotion, pm      Manage staged promotions to System Trunk with Human Elevation gate
"#,
    );
    #[cfg(feature = "dev-ops")]
    if crate::IS_DEV_BINARY {
        println!(
            "  bench,    benchmark Run performance benchmarks (--level <1|2|3|all>, -m <mult>)\n  \
             verify-prod        Verify stripped PE32+ release artifacts, zero .pdb/test leaks, and byte limits\n  \
             bench-gate         Evaluate 3-layer micro/binary/sandbox SLA gate against production baseline"
        );
    }
    print!(
        r#"  daemon,   serve    Display protocol daemon status & IPC endpoints
  audit,    aud      Inspect, query, pause/resume, or run background/snapshot Fractal Audit Trees
  commit-graph       Write or verify Git Commit-Graph (CGPH) generation indices
  maintenance        Run repository optimization tasks (commit-graph, repack, midx)
  unpack-objects     Unpack objects from a packed archive on stdin into loose store
  index-pack         Build pack index file for an existing packed archive (-o)
  multi-pack-index   Write or verify Multi-Pack Index (MIDX) files for object packs (write, verify)
  diagnostics, diag  Inspect JSONL logs, JJ agent timelines, anomalies, and log GC (status, path, tail, timeline, anomalies, gc, config)
  version,  -v       Display version and domain rules SSOT

Transparent Git Command Aliases:
  sw/switch, lg/log, sh/show, rb/rebase, mg/merge, cp/cherry-pick
  Only commands listed above are dispatched natively. Anything else is refused by name rather
  than silently forwarded, so an unimplemented command can never look like it succeeded.

Edition: engineering (network disabled). Run `taxis version` for the capability set.


Slice and horizon flags (accepted by log, show, diff):
  --scope <glob>     Restrict the view to a path slice; repeatable, '!' prefix subtracts
  --tier <name>      system-trunk | integration-cell | agent-card | sub-agent
  --horizon <spec>   full (default) | <n> commits | <n>s seconds

  `log` keeps out-of-scope commits and labels them; `show` and `diff` omit their hunks.
  A slice never removes a commit from the graph: it reports what this tier can see.

Installation:
  install            Copy this binary onto PATH so `taxis` runs without a full path
  uninstall          Remove the installed copy (refuses to delete the running binary)
Flags:
  --json             Output machine-readable JSON format
  --git-dir <path>   Override .git or .taxis directory location
  --log-level <lvl>  trace | debug | info | warn | error | off (TAXIS_LOG / TAXIS_LOG_LEVEL)
"#
    );
}
