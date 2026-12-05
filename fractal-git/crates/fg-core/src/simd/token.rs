//! Module: fg-core::simd::token — Zero-Dependency Capability Token Dispatch
//! File Path: crates/fg-core/src/simd/token.rs
//! Architecture Role: Provides compile-time proof tokens (`Avx2Token`, `Sse2Token`, `NeonToken`,
//!   `ScalarToken`) and `SimdDispatch<R>` so multi-ISA kernels share one entry dispatcher without
//!   external crate dependencies.
//! Domain Governance Rules: FGT-COR-001, FGT-PRF-001, FGT-SAF-001.

use super::cpu_caps;

/// Zero-sized capability token proving portable scalar execution is always safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScalarToken(());

impl ScalarToken {
    /// Returns a scalar execution token.
    #[inline(always)]
    #[must_use]
    pub const fn new() -> Self {
        Self(())
    }
}

impl Default for ScalarToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Zero-sized capability token proving `x86_64` SSE2 instructions are supported at runtime.
#[cfg(target_arch = "x86_64")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sse2Token(());

#[cfg(target_arch = "x86_64")]
impl Sse2Token {
    /// Probes runtime `CpuCaps::sse2` and yields a proof token when supported.
    #[inline(always)]
    #[must_use]
    pub fn try_new() -> Option<Self> {
        cpu_caps().sse2.then_some(Self(()))
    }
}

/// Zero-sized capability token proving `x86_64` SSSE3 instructions are supported at runtime.
#[cfg(target_arch = "x86_64")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ssse3Token(());

#[cfg(target_arch = "x86_64")]
impl Ssse3Token {
    /// Probes runtime `CpuCaps::ssse3` and yields a proof token when supported.
    #[inline(always)]
    #[must_use]
    pub fn try_new() -> Option<Self> {
        cpu_caps().ssse3.then_some(Self(()))
    }
}

/// Zero-sized capability token proving `x86_64` AVX2 instructions are supported at runtime.
#[cfg(target_arch = "x86_64")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Avx2Token(());

#[cfg(target_arch = "x86_64")]
impl Avx2Token {
    /// Probes runtime `CpuCaps::avx2` and yields a proof token when supported.
    #[inline(always)]
    #[must_use]
    pub fn try_new() -> Option<Self> {
        cpu_caps().avx2.then_some(Self(()))
    }
}

/// Zero-sized capability token proving `aarch64` NEON instructions are supported at runtime.
#[cfg(target_arch = "aarch64")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeonToken(());

#[cfg(target_arch = "aarch64")]
impl NeonToken {
    /// Probes runtime `CpuCaps::neon` and yields a proof token when supported.
    #[inline(always)]
    #[must_use]
    pub fn try_new() -> Option<Self> {
        cpu_caps().neon.then_some(Self(()))
    }
}

/// Trait implemented by SIMD operations to select the widest hardware path once per invocation.
pub trait SimdDispatch<R>: Sized {
    /// Executes the 256-bit AVX2 path when runtime capability detection succeeds.
    #[cfg(target_arch = "x86_64")]
    fn run_avx2(self, token: Avx2Token) -> R;

    /// Executes the 128-bit SSE2 path when AVX2 is unavailable and SSE2 is supported.
    #[cfg(target_arch = "x86_64")]
    fn run_sse2(self, token: Sse2Token) -> R;

    /// Executes the 128-bit AArch64 NEON path when NEON is supported.
    #[cfg(target_arch = "aarch64")]
    fn run_neon(self, token: NeonToken) -> R;

    /// Executes the portable scalar/SWAR fallback path.
    fn run_scalar(self, token: ScalarToken) -> R;
}

/// Dispatches `op` onto the widest runtime-verified instruction set supported by this host.
#[inline]
pub fn dispatch_simd<R, D: SimdDispatch<R>>(op: D) -> R {
    #[cfg(target_arch = "x86_64")]
    {
        if let Some(token) = Avx2Token::try_new() {
            return op.run_avx2(token);
        }
        if let Some(token) = Sse2Token::try_new() {
            return op.run_sse2(token);
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if let Some(token) = NeonToken::try_new() {
            return op.run_neon(token);
        }
    }
    let _ = cpu_caps();
    op.run_scalar(ScalarToken::new())
}
