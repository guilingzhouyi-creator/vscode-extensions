//! Module: fg-core — Exact Special Functions, Beta Quantiles & Binomial Intervals
//! File Path: crates/fg-core/src/math_beta.rs
//! Architecture Role: Pure-Rust zero-allocation special functions (`ln_gamma`, regularized
//!   incomplete Beta $I_x(a, b)$, inverse incomplete Beta quantile $I^{-1}_p(a, b)$, and
//!   Wilson score confidence intervals) powering exact Bayesian credible intervals.
//! Dependencies & Triggers: Paired with `crate::math`; zero external math crate dependencies.
//! Responsibilities: Compute machine-precision Beta posterior quantiles without normal-approx
//!   boundary clipping near $p \to 0$ or $p \to 1$.
//! Exit Semantics & Design Rationale: Stack-only IEEE-754 arithmetic guarantees deterministic
//!   cross-platform results with zero heap allocation (`FGT-PRF-001`, `FGT-COR-001`).

use std::f64::consts::{FRAC_PI_2, PI};

/// Two-sided 95% standard normal quantile ($\Phi^{-1}(0.975)$).
pub const Z_SCORE_95: f64 = 1.959_963_984_540_054;
/// One-sided 95% / two-sided 90% standard normal quantile ($\Phi^{-1}(0.95)$).
pub const Z_SCORE_90: f64 = 1.644_853_626_951_472_2;
/// Two-sided 99% standard normal quantile ($\Phi^{-1}(0.995)$).
pub const Z_SCORE_99: f64 = 2.575_829_303_548_900_4;

const CF_MAX_ITER: usize = 200;
const CF_EPS: f64 = 1e-13;
const CF_FPMIN: f64 = 1e-300;
const QUANTILE_MAX_ITER: usize = 64;
const QUANTILE_TOL: f64 = 1e-11;

const LANCZOS_G: f64 = 7.0;
const LANCZOS_COEFFS: [f64; 9] = [
    0.999_999_999_999_809_9,
    676.520_368_121_885_1,
    -1_259.139_216_722_402_8,
    771.323_428_777_653_1,
    -176.615_029_162_140_6,
    12.507_343_278_686_905,
    -0.138_571_095_265_720_12,
    9.984_369_578_019_572e-6,
    1.505_632_735_149_311_6e-7,
];

/// Computes $\ln\Gamma(x)$ via the 9-term Lanczos approximation ($g = 7$) with Euler
/// reflection for $x \in (0, 0.5)$. Returns `f64::NAN` for non-finite or non-positive inputs.
#[must_use]
pub fn ln_gamma(x: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        return f64::NAN;
    }
    if x < 0.5 {
        let sin_pi_x = (PI * x).sin();
        if sin_pi_x <= 0.0 || !sin_pi_x.is_finite() {
            return f64::NAN;
        }
        return (PI / sin_pi_x).ln() - ln_gamma(1.0 - x);
    }
    let shifted = x - 1.0;
    let mut series = LANCZOS_COEFFS[0];
    let mut idx = 1usize;
    while idx < LANCZOS_COEFFS.len() {
        series += LANCZOS_COEFFS[idx] / (shifted + (idx as f64));
        idx += 1;
    }
    let t = shifted + LANCZOS_G + 0.5;
    0.5 * (2.0 * PI).ln() + (shifted + 0.5) * t.ln() - t + series.ln()
}

fn eval_beta_cf(a: f64, b: f64, x: f64) -> f64 {
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0_f64;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < CF_FPMIN {
        d = CF_FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;

    let mut m = 1usize;
    while m <= CF_MAX_ITER {
        let mf = m as f64;
        let m2 = 2.0 * mf;
        let aa_even = mf * (b - mf) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa_even * d;
        if d.abs() < CF_FPMIN {
            d = CF_FPMIN;
        }
        c = 1.0 + aa_even / c;
        if c.abs() < CF_FPMIN {
            c = CF_FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;

        let aa_odd = -(a + mf) * (qab + mf) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa_odd * d;
        if d.abs() < CF_FPMIN {
            d = CF_FPMIN;
        }
        c = 1.0 + aa_odd / c;
        if c.abs() < CF_FPMIN {
            c = CF_FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() <= CF_EPS {
            break;
        }
        m += 1;
    }
    h
}

/// Evaluates the regularized incomplete Beta function $I_x(a, b) = B(x; a, b) / B(a, b)$.
///
/// Returns `f64::NAN` if $x, a, b$ are non-finite or $a \le 0$ or $b \le 0$; clamps $x \le 0$ to `0.0`
/// and $x \ge 1$ to `1.0`.
#[must_use]
pub fn regularized_incomplete_beta(x: f64, a: f64, b: f64) -> f64 {
    if !x.is_finite() || !a.is_finite() || !b.is_finite() || a <= 0.0 || b <= 0.0 {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let log_prefix = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln();
    let bt = log_prefix.exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        (bt * eval_beta_cf(a, b, x) / a).clamp(0.0, 1.0)
    } else {
        (1.0 - bt * eval_beta_cf(b, a, 1.0 - x) / b).clamp(0.0, 1.0)
    }
}

fn initial_beta_quantile_guess(p: f64, a: f64, b: f64) -> f64 {
    if p < 0.5 && a < 1.0 {
        return p.powf(1.0 / a).clamp(1e-12, 1.0 - 1e-12);
    }
    if p > 0.5 && b < 1.0 {
        return (1.0 - (1.0 - p).powf(1.0 / b)).clamp(1e-12, 1.0 - 1e-12);
    }
    (a / (a + b)).clamp(1e-8, 1.0 - 1e-8)
}

/// Evaluates the exact inverse regularized incomplete Beta quantile $I^{-1}_p(a, b)$ using
/// analytical fast paths ($\text{Beta}(0.5, 0.5)$, $\text{Beta}(1, b)$, $\text{Beta}(a, 1)$)
/// and bracketed Newton-Raphson with bisection safeguard.
#[must_use]
pub fn beta_quantile(p: f64, a: f64, b: f64) -> f64 {
    if !p.is_finite() || !a.is_finite() || !b.is_finite() || a <= 0.0 || b <= 0.0 {
        return f64::NAN;
    }
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    if (a - 0.5).abs() < 1e-14 && (b - 0.5).abs() < 1e-14 {
        let s = (FRAC_PI_2 * p).sin();
        return (s * s).clamp(0.0, 1.0);
    }
    if (a - 1.0).abs() < 1e-14 {
        return (1.0 - (1.0 - p).powf(1.0 / b)).clamp(0.0, 1.0);
    }
    if (b - 1.0).abs() < 1e-14 {
        return p.powf(1.0 / a).clamp(0.0, 1.0);
    }

    let ln_beta = ln_gamma(a) + ln_gamma(b) - ln_gamma(a + b);
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut x = initial_beta_quantile_guess(p, a, b);

    let mut iter = 0usize;
    while iter < QUANTILE_MAX_ITER {
        let cdf = regularized_incomplete_beta(x, a, b);
        let diff = cdf - p;
        if diff.abs() <= QUANTILE_TOL {
            break;
        }
        if diff < 0.0 {
            lo = x;
        } else {
            hi = x;
        }
        let log_pdf = (a - 1.0) * x.ln() + (b - 1.0) * (1.0 - x).ln() - ln_beta;
        let pdf = log_pdf.exp();
        let next = if pdf.is_finite() && pdf > CF_FPMIN {
            let cand = x - diff / pdf;
            if cand > lo && cand < hi {
                cand
            } else {
                0.5 * (lo + hi)
            }
        } else {
            0.5 * (lo + hi)
        };
        if (hi - lo) <= QUANTILE_TOL && (next - x).abs() <= QUANTILE_TOL {
            x = next;
            break;
        }
        x = next;
        iter += 1;
    }
    x.clamp(0.0, 1.0)
}

/// Computes the exact Wilson score confidence interval `(lower, upper)` in `[0.0, 1.0]` for
/// discrete binomial `(passed, total)` trials at normal critical value `z`.
#[must_use]
pub fn wilson_score_interval(passed: u64, total: u64, z: f64) -> (f64, f64) {
    if total == 0 {
        return (0.0, 1.0);
    }
    let n = total as f64;
    let p_hat = (passed.min(total) as f64) / n;
    let safe_z = if z.is_finite() { z.abs() } else { Z_SCORE_95 };
    let z2 = safe_z * safe_z;
    let denom = 1.0 + z2 / n;
    let center = (p_hat + z2 / (2.0 * n)) / denom;
    let spread = (safe_z / denom)
        * ((p_hat * (1.0 - p_hat) + z2 / (4.0 * n)) / n)
            .max(0.0)
            .sqrt();
    let lower = if passed == 0 {
        0.0
    } else {
        (center - spread).clamp(0.0, 1.0)
    };
    let upper = if passed >= total {
        1.0
    } else {
        (center + spread).clamp(0.0, 1.0)
    };
    (lower, upper)
}

#[cfg(test)]
#[path = "math_beta_tests.rs"]
mod tests;
