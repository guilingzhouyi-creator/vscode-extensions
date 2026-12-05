//! Module: Taxis Production Binary Entrypoint
//! File Path: src/bin/taxis.rs
//! Architecture Role: Stripped production binary entrypoint for Taxis (`dist-ast` / `dist-slim`),
//!   retaining runtime VCS, daemon IPC, and strict kernel diagnostics while excluding dev tooling.

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod taxis_cmd;

pub(crate) const IS_DEV_BINARY: bool = false;
pub(crate) use fractal_git::constants::cli::CliTag;
pub(crate) use taxis_cmd::cli_root::{handle_authority, handle_help, handle_version};

fn main() {
    taxis_cmd::cli_root::run_cli_entrypoint();
}
