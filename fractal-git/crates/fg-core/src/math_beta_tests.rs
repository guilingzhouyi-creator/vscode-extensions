//! Unit tests for `fg_core::math_beta` special functions and intervals.

use super::{
    beta_quantile, ln_gamma, regularized_incomplete_beta, wilson_score_interval, Z_SCORE_95,
};
use std::f64::consts::PI;

#[test]
fn ln_gamma_matches_exact_identities() {
    assert!(ln_gamma(1.0).abs() < 1e-13);
    assert!(ln_gamma(2.0).abs() < 1e-13);
    assert!((ln_gamma(5.0) - 24.0_f64.ln()).abs() < 1e-12);
    assert!((ln_gamma(0.5) - PI.sqrt().ln()).abs() < 1e-12);
    assert!(ln_gamma(0.0).is_nan());
    assert!(ln_gamma(-1.5).is_nan());
    assert!(ln_gamma(f64::NAN).is_nan());
}

#[test]
fn incomplete_beta_satisfies_symmetry_and_closed_forms() {
    for &(a, b, x) in &[
        (0.5, 0.5, 0.37),
        (2.5, 5.5, 0.18),
        (50.5, 0.5, 0.94),
        (0.5, 50.5, 0.06),
    ] {
        let lhs = regularized_incomplete_beta(x, a, b);
        let rhs = 1.0 - regularized_incomplete_beta(1.0 - x, b, a);
        assert!((lhs - rhs).abs() < 1e-12, "a={a}, b={b}, x={x}");
    }
    assert!((regularized_incomplete_beta(0.3, 1.0, 4.0) - (1.0 - 0.7_f64.powi(4))).abs() < 1e-12);
    assert!((regularized_incomplete_beta(0.4, 3.0, 1.0) - 0.4_f64.powi(3)).abs() < 1e-12);
}

#[test]
fn beta_quantile_inverts_cdf_across_skewed_boundaries() {
    let pairs = [
        (0.5, 0.5),
        (50.5, 0.5),
        (0.5, 50.5),
        (10.5, 2.5),
        (100.5, 0.5),
    ];
    let probs = [0.025, 0.1, 0.5, 0.9, 0.975];
    for (a, b) in pairs {
        for p in probs {
            let q = beta_quantile(p, a, b);
            let recovered = regularized_incomplete_beta(q, a, b);
            assert!(
                (recovered - p).abs() < 1e-10,
                "a={a}, b={b}, p={p}, q={q}, recovered={recovered}"
            );
        }
    }
}

#[test]
fn wilson_interval_preserves_monotonicity_and_bounds() {
    let (empty_lo, empty_hi) = wilson_score_interval(0, 0, Z_SCORE_95);
    assert_eq!((empty_lo, empty_hi), (0.0, 1.0));

    let (lo_10, hi_10) = wilson_score_interval(10, 10, Z_SCORE_95);
    let (lo_100, hi_100) = wilson_score_interval(100, 100, Z_SCORE_95);
    assert!(lo_10 > 0.70 && hi_10 == 1.0);
    assert!(lo_100 > lo_10 && hi_100 == 1.0);
}
