//! The sample checks shared by the vector tests: the samples are the probe's (`tools/port/jsmath-probe.ts`),
//! one case per line, `x result` or `x y result`, in hexadecimal, with `#` comment lines.

/// The cases of a sample, as bit patterns.
pub fn cases(text: &str) -> Vec<Vec<u64>> {
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            line.split_whitespace()
                .map(|word| {
                    u64::from_str_radix(word.trim_start_matches("0x"), 16)
                        .unwrap_or_else(|error| panic!("bad word {word}: {error}"))
                })
                .collect()
        })
        .collect()
}

/// Whether a result matches the expected one: all bits, or both NaN.
fn matches(expected: u64, actual: u64) -> bool {
    expected == actual || (f64::from_bits(expected).is_nan() && f64::from_bits(actual).is_nan())
}

/// Whether a result matches the expected one within `max_ulps` ULPs, while keeping NaN,
/// infinities, and signed zeros exact.
#[allow(dead_code)]
fn matches_within_ulps(expected: u64, actual: u64, max_ulps: u64) -> bool {
    if matches(expected, actual) {
        return true;
    }
    let exp = f64::from_bits(expected);
    let act = f64::from_bits(actual);
    if !exp.is_finite() || !act.is_finite() || exp == 0.0 || act == 0.0 {
        return false;
    }
    if exp.is_sign_negative() != act.is_sign_negative() {
        return false;
    }
    expected.abs_diff(actual) <= max_ulps
}

pub fn check_unary(name: &str, text: &str, function: fn(f64) -> f64) {
    check_unary_with(name, text, function, matches);
}

#[allow(dead_code)]
pub fn check_unary_within_ulps(name: &str, text: &str, function: fn(f64) -> f64, max_ulps: u64) {
    check_unary_with(name, text, function, |expected, actual| {
        matches_within_ulps(expected, actual, max_ulps)
    });
}

fn check_unary_with(
    name: &str,
    text: &str,
    function: fn(f64) -> f64,
    ok: impl Fn(u64, u64) -> bool,
) {
    let rows = cases(text);
    let mut failures = Vec::new();
    for row in &rows {
        assert_eq!(
            row.len(),
            2,
            "{name}: a unary case has an input and a result"
        );
        let got = function(f64::from_bits(row[0])).to_bits();
        if !ok(row[1], got) {
            failures.push(format!(
                "x={:#018x}: expected {:#018x}, got {got:#018x}",
                row[0], row[1]
            ));
        }
    }
    assert!(
        rows.len() > 2000,
        "{name}: the sample has {} cases",
        rows.len()
    );
    assert!(
        failures.is_empty(),
        "{name}: {} of {} differ, first {:?}",
        failures.len(),
        rows.len(),
        failures.first()
    );
}

pub fn check_binary(name: &str, text: &str, function: fn(f64, f64) -> f64) {
    check_binary_with(name, text, function, matches);
}

#[allow(dead_code)]
pub fn check_binary_within_ulps(
    name: &str,
    text: &str,
    function: fn(f64, f64) -> f64,
    max_ulps: u64,
) {
    check_binary_with(name, text, function, |expected, actual| {
        matches_within_ulps(expected, actual, max_ulps)
    });
}

fn check_binary_with(
    name: &str,
    text: &str,
    function: fn(f64, f64) -> f64,
    ok: impl Fn(u64, u64) -> bool,
) {
    let rows = cases(text);
    let mut failures = Vec::new();
    for row in &rows {
        assert_eq!(
            row.len(),
            3,
            "{name}: a binary case has two inputs and a result"
        );
        let got = function(f64::from_bits(row[0]), f64::from_bits(row[1])).to_bits();
        if !ok(row[2], got) {
            failures.push(format!(
                "x={:#018x} y={:#018x}: expected {:#018x}, got {got:#018x}",
                row[0], row[1], row[2]
            ));
        }
    }
    assert!(
        rows.len() > 2000,
        "{name}: the sample has {} cases",
        rows.len()
    );
    assert!(
        failures.is_empty(),
        "{name}: {} of {} differ, first {:?}",
        failures.len(),
        rows.len(),
        failures.first()
    );
}
