//! The `node` module (V8 13.6, Node 24's fdlibm) against Node on the samples in `tests/data/node`,
//! taken from a probe run of a million inputs per function.
//!
//! The fdlibm functions fuse multiply-adds where the target has them, matching the samples bit for
//! bit on those targets (`CONTRACTS`). On targets without FMA contraction, the same samples are
//! verified within 2 ULPs (with exact NaN, infinity, and signed-zero handling). `pow` is the
//! platform's `pow` in V8 by default, so it is checked bit for bit on macOS and within 2 ULPs
//! elsewhere. `hypot` is V8's plain arithmetic, the same everywhere.

mod support;

use ferrigura_jsmath::{CONTRACTS, node};
use support::{check_binary, check_binary_within_ulps, check_unary, check_unary_within_ulps};

fn check_fused_unary(name: &str, text: &str, function: fn(f64) -> f64) {
    if CONTRACTS {
        check_unary(name, text, function);
    } else {
        check_unary_within_ulps(name, text, function, 2);
    }
}

fn check_fused_binary(name: &str, text: &str, function: fn(f64, f64) -> f64) {
    if CONTRACTS {
        check_binary(name, text, function);
    } else {
        check_binary_within_ulps(name, text, function, 2);
    }
}

#[test]
fn sin_matches_node() {
    check_fused_unary("sin", include_str!("data/node/sin.txt"), node::sin);
}

#[test]
fn cos_matches_node() {
    check_fused_unary("cos", include_str!("data/node/cos.txt"), node::cos);
}

#[test]
fn tan_matches_node() {
    check_fused_unary("tan", include_str!("data/node/tan.txt"), node::tan);
}

#[test]
fn asin_matches_node() {
    check_fused_unary("asin", include_str!("data/node/asin.txt"), node::asin);
}

#[test]
fn acos_matches_node() {
    check_fused_unary("acos", include_str!("data/node/acos.txt"), node::acos);
}

#[test]
fn atan_matches_node() {
    check_fused_unary("atan", include_str!("data/node/atan.txt"), node::atan);
}

#[test]
fn log_matches_node() {
    check_fused_unary("log", include_str!("data/node/log.txt"), node::log);
}

#[test]
fn log10_matches_node() {
    check_fused_unary("log10", include_str!("data/node/log10.txt"), node::log10);
}

#[test]
fn atan2_matches_node() {
    check_fused_binary("atan2", include_str!("data/node/atan2.txt"), node::atan2);
}

#[test]
fn pow_matches_node() {
    if cfg!(target_os = "macos") {
        check_binary("pow", include_str!("data/node/pow.txt"), node::pow);
    } else {
        check_binary_within_ulps("pow", include_str!("data/node/pow.txt"), node::pow, 2);
    }
}

#[test]
fn hypot_matches_node() {
    check_binary("hypot", include_str!("data/node/hypot.txt"), node::hypot);
}
