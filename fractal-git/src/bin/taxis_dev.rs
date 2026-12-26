//! Module: Taxis Developer Tooling & Self-Audit Entrypoint (`taxis-dev`)
//! File Path: src/bin/taxis_dev.rs
//! Architecture Role: Developer-only binary compiled under `--features dev-ops`, carrying
//!   microbenchmarks, 3-layer SLA gates (`bench-gate`), PE32+ verification (`verify-prod`),
//!   and workspace kernel self-audit commands (`audit kernel`).

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod taxis_cmd;

pub(crate) const IS_DEV_BINARY: bool = true;
pub(crate) use fractal_git::constants::cli::CliTag;
pub(crate) use taxis_cmd::cli_root::{handle_authority, handle_help, handle_version};

fn main() {
    taxis_cmd::cli_root::run_cli_entrypoint();
}
