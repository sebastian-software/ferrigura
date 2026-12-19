//! The crate's default functions against Chromium 151 (Playwright's), bit for bit, on the samples in
//! `tests/data/chromium`, taken from a probe run of a million inputs per function.
//!
//! `sin`, `cos`, `tan`, `asin`, `acos`, `log` and `log10` are correctly rounded in Chromium on every
//! probed input, and so are they here (see `src/correct.rs`): their results do not depend on the target.
//! `atan` and `atan2` are llvm-libc's, which fuse multiply-adds where the target has them, so their
//! samples are checked bit for bit on those targets (`CONTRACTS`) and within 2 ULPs elsewhere. `pow`
//! is the platform's `pow` in Chromium on macOS, where the samples were taken, so it is checked bit
//! for bit on macOS and within 2 ULPs elsewhere. `hypot` is V8's plain arithmetic, the same everywhere.

mod support;

use ferrigura_jsmath as jsmath;
use support::{check_binary, check_binary_within_ulps, check_unary, check_unary_within_ulps};

fn check_fused_unary(name: &str, text: &str, function: fn(f64) -> f64) {
    if jsmath::CONTRACTS {
        check_unary(name, text, function);
    } else {
        check_unary_within_ulps(name, text, function, 2);
    }
}

fn check_fused_binary(name: &str, text: &str, function: fn(f64, f64) -> f64) {
    if jsmath::CONTRACTS {
        check_binary(name, text, function);
    } else {
        check_binary_within_ulps(name, text, function, 2);
    }
}

#[test]
fn sin_matches_chromium() {
    check_unary("sin", include_str!("data/chromium/sin.txt"), jsmath::sin);
}

#[test]
fn cos_matches_chromium() {
    check_unary("cos", include_str!("data/chromium/cos.txt"), jsmath::cos);
}

#[test]
fn tan_matches_chromium() {
    check_unary("tan", include_str!("data/chromium/tan.txt"), jsmath::tan);
}

#[test]
fn asin_matches_chromium() {
    check_unary("asin", include_str!("data/chromium/asin.txt"), jsmath::asin);
}

#[test]
fn acos_matches_chromium() {
    check_unary("acos", include_str!("data/chromium/acos.txt"), jsmath::acos);
}

#[test]
fn log_matches_chromium() {
    check_unary("log", include_str!("data/chromium/log.txt"), jsmath::log);
}

#[test]
fn log10_matches_chromium() {
    check_unary(
        "log10",
        include_str!("data/chromium/log10.txt"),
        jsmath::log10,
    );
}

#[test]
fn atan_matches_chromium() {
    check_fused_unary("atan", include_str!("data/chromium/atan.txt"), jsmath::atan);
}

#[test]
fn atan2_matches_chromium() {
    check_fused_binary(
        "atan2",
        include_str!("data/chromium/atan2.txt"),
        jsmath::atan2,
    );
}

#[test]
fn pow_matches_chromium() {
    if cfg!(target_os = "macos") {
        check_binary("pow", include_str!("data/chromium/pow.txt"), jsmath::pow);
    } else {
        check_binary_within_ulps("pow", include_str!("data/chromium/pow.txt"), jsmath::pow, 2);
    }
}

#[test]
fn hypot_matches_chromium() {
    check_binary(
        "hypot",
        include_str!("data/chromium/hypot.txt"),
        jsmath::hypot,
    );
}
