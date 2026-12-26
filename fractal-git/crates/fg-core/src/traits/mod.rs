//! Module: fg-core — Trait Abstractions Facade
//! File Path: crates/fg-core/src/traits/mod.rs

pub mod call_contract;
pub mod engine;
pub mod gate;
pub mod odb;
pub mod reclaimer;
pub mod refs;

pub use call_contract::{ActionRefusal, ActionRefusalCode, CallContractSpec, CallSurfaceAdapter};
pub use engine::{AgentWorktreeHandle, TaxisEngine};
pub use gate::{GateVerdict, GateVerifier, StagedCandidate};
pub use odb::OdbStore;
pub use reclaimer::{ReclamationAudit, WorktreeReclaimer};
pub use refs::RefStore;
