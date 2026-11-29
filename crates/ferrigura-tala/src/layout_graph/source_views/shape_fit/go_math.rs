// SPDX-License-Identifier: BSD-3-Clause
// Copyright 2009, 2011 The Go Authors. All rights reserved.
// Adapted from Go 1.27.4 src/math/{atan,atan2,sin}.go. See LICENSE-GO.
// Coefficients and approximation from the Cephes Math Library Release 2.8,
// copyright 1984, 1987, 1989, 1992, 2000 by Stephen L. Moshier.
// This material may be used freely without support or guarantee.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use super::shape_mul_add;

const FOUR_OVER_PI: f64 = 2.0 * std::f64::consts::FRAC_2_PI;
const REDUCE_PI_4: [f64; 3] = [
    f64::from_bits(0x3fe9_21fb_4000_0000),
    f64::from_bits(0x3e64_442d_0000_0000),
    f64::from_bits(0x3ce8_4698_98cc_5170),
];
const SIN: [f64; 6] = [
    f64::from_bits(0x3de5_d8fd_1fd1_9ccd),
    f64::from_bits(0xbe5a_e5e5_a929_1f5d),
    f64::from_bits(0x3ec7_1de3_567d_48a1),
    f64::from_bits(0xbf2a_01a0_19bf_df03),
    f64::from_bits(0x3f81_1111_1110_f7d0),
    f64::from_bits(0xbfc5_5555_5555_5548),
];
const COS: [f64; 6] = [
    f64::from_bits(0xbda8_fa49_a086_1a9b),
    f64::from_bits(0x3e21_ee9d_7b4e_3f05),
    f64::from_bits(0xbe92_7e4f_7eac_4bc6),
    f64::from_bits(0x3efa_01a0_19c8_44f5),
    f64::from_bits(0xbf56_c16c_16c1_4f91),
    f64::from_bits(0x3fa5_5555_5555_554b),
];
const ATAN_NUMERATOR: [f64; 5] = [
    -0.875_060_860_003_190_4,
    -16.157_537_187_333_652,
    -75.008_557_923_147_05,
    -122.886_668_449_013_61,
    -64.850_219_049_420_25,
];
const ATAN_DENOMINATOR: [f64; 5] = [
    24.858_464_901_423_062,
    165.027_009_831_698_85,
    432.881_060_491_290_27,
    485.390_399_635_913_7,
    194.550_657_148_261_4,
];
const FRAC_PI_2_TAIL: f64 = 6.123_233_995_736_766e-17;

/// Go's sine and cosine of `float64(float32(math.Atan2(y, x)))`.
/// The input angle is bounded by pi rounded to f32, so the large-angle
/// reduction in the general Go sine/cosine entry points is unnecessary.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn source_oval_direction(y: f64, x: f64) -> [f64; 2] {
    let angle = f64::from(atan2(y, x) as f32);
    if angle == 0.0 {
        return [angle, 1.0];
    }
    if angle.is_nan() {
        return [f64::NAN; 2];
    }

    let magnitude = angle.abs();
    // This bounded angle's octant is in 0..=4.
    #[allow(clippy::cast_sign_loss)]
    let octant = (magnitude * FOUR_OVER_PI) as u8;
    let octant = octant + (octant & 1);
    let segment = f64::from(octant);
    let reduced = REDUCE_PI_4.into_iter().fold(magnitude, |residual, part| {
        shape_mul_add(-segment, part, residual)
    });
    let squared = reduced * reduced;
    let sin = shape_mul_add(reduced * squared, polynomial(&SIN, squared), reduced);
    let cos = shape_mul_add(
        squared * squared,
        polynomial(&COS, squared),
        shape_mul_add(-0.5, squared, 1.0),
    );

    let opposite = octant > 3;
    let local = octant & 3;
    let [sine, cosine] = if local == 1 || local == 2 {
        [cos, sin]
    } else {
        [sin, cos]
    };
    [
        if (angle < 0.0) ^ opposite {
            -sine
        } else {
            sine
        },
        if opposite ^ (local > 1) {
            -cosine
        } else {
            cosine
        },
    ]
}

pub(in crate::layout_graph::source_views) fn atan2(y: f64, x: f64) -> f64 {
    if y.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    if y == 0.0 {
        return if x.is_sign_negative() { PI } else { 0.0 }.copysign(y);
    }
    if x == 0.0 {
        return FRAC_PI_2.copysign(y);
    }
    if x.is_infinite() {
        return match (x.is_sign_positive(), y.is_infinite()) {
            (true, true) => FRAC_PI_4,
            (true, false) => 0.0,
            (false, true) => 3.0 * FRAC_PI_4,
            (false, false) => PI,
        }
        .copysign(y);
    }
    if y.is_infinite() {
        return FRAC_PI_2.copysign(y);
    }
    let ratio = y / x;
    let theta = atan_positive(ratio.abs()).copysign(ratio);
    if x < 0.0 {
        if theta <= 0.0 { theta + PI } else { theta - PI }
    } else {
        theta
    }
}

fn atan_positive(x: f64) -> f64 {
    if x <= 0.66 {
        atan_polynomial(x)
    } else if x > 2.414_213_562_373_095 {
        FRAC_PI_2 - atan_polynomial(1.0 / x) + FRAC_PI_2_TAIL
    } else {
        FRAC_PI_4 + atan_polynomial((x - 1.0) / (x + 1.0)) + 0.5 * FRAC_PI_2_TAIL
    }
}

fn atan_polynomial(x: f64) -> f64 {
    let squared = x * x;
    let numerator = squared * polynomial(&ATAN_NUMERATOR, squared);
    let [constant, coefficients @ ..] = ATAN_DENOMINATOR;
    let denominator = coefficients
        .into_iter()
        .fold(shape_mul_add(x, x, constant), |value, coefficient| {
            shape_mul_add(value, squared, coefficient)
        });
    shape_mul_add(x, numerator / denominator, x)
}

fn polynomial<const N: usize>(coefficients: &[f64; N], argument: f64) -> f64 {
    let (first, rest) = coefficients.split_first().expect("nonempty approximation");
    rest.iter().fold(*first, |value, coefficient| {
        shape_mul_add(value, argument, *coefficient)
    })
}
