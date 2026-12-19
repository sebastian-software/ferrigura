//! Public edge-case tests for special IEEE 754 quadrants, Payne-Hanek cancellation, and
//! Table-Maker's Dilemma fast-path fallbacks.

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI};

use ferrigura_jsmath::{acos, cos, log10, node, sin, sin_cos, tan};

#[test]
fn node_atan2_covers_every_signed_zero_and_infinity_quadrant() {
    assert_eq!(node::atan2(0.0, -1.0).to_bits(), PI.to_bits());
    assert_eq!(node::atan2(-0.0, -1.0).to_bits(), (-PI).to_bits());
    assert_eq!(
        node::atan2(f64::NEG_INFINITY, f64::INFINITY).to_bits(),
        (-FRAC_PI_4).to_bits()
    );
    assert_eq!(
        node::atan2(f64::INFINITY, f64::NEG_INFINITY).to_bits(),
        (3.0 * FRAC_PI_4).to_bits()
    );
    assert_eq!(
        node::atan2(f64::NEG_INFINITY, f64::NEG_INFINITY).to_bits(),
        (-3.0 * FRAC_PI_4).to_bits()
    );
    assert_eq!(
        node::atan2(-1.0, f64::INFINITY).to_bits(),
        (-0.0_f64).to_bits()
    );
    assert_eq!(
        node::atan2(-1.0, f64::NEG_INFINITY).to_bits(),
        (-PI).to_bits()
    );
}

#[test]
fn payne_hanek_worst_case_double_agrees_with_correctly_rounded_trig() {
    // 6381956970095103 * 2^797: the IEEE 754 binary64 value closest to a large multiple of pi/2
    // (~61.5 bits of cancellation in rem_pio2).
    let x = f64::from_bits(0x7506_AC5B_262C_A1FF);
    let exact_sin = sin(x);
    let exact_cos = cos(x);
    let exact_tan = tan(x);
    assert!(
        (node::sin(x) - exact_sin).abs() <= exact_sin.abs() * 1e-15,
        "sin mismatch: {} vs {exact_sin}",
        node::sin(x)
    );
    assert!(
        (node::cos(x) - exact_cos).abs() <= exact_cos.abs() * 1e-15,
        "cos mismatch: {} vs {exact_cos}",
        node::cos(x)
    );
    assert!(
        (node::tan(x) - exact_tan).abs() <= exact_tan.abs() * 1e-15,
        "tan mismatch: {} vs {exact_tan}",
        node::tan(x)
    );
}

#[test]
fn fast_path_midpoint_fallbacks_preserve_exact_identities() {
    let cos_mid = FRAC_1_SQRT_2 * 2f64.powi(-26);
    assert_eq!(sin_cos(cos_mid), (sin(cos_mid), cos(cos_mid)));

    let sin_mid = 3.0_f64.cbrt() * 2f64.powi(-26);
    assert_eq!(sin_cos(sin_mid), (sin(sin_mid), cos(sin_mid)));

    let small_acos = f64::from_bits(0x3ca8_d313_198a_2e04);
    assert!((acos(small_acos) - (FRAC_PI_2 - small_acos)).abs() <= 1e-16);

    let log10_mid = f64::from_bits(0x3fef_effe_a22c_1501);
    assert!(log10(log10_mid) < 0.0 && (log10(log10_mid) + 0.000_849_343_865).abs() < 1e-9);
}
