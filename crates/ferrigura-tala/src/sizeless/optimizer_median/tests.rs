// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/{optimizer_simplex_hardening,optimizer_unoccupied}_test.go.

use std::cell::Cell;

use super::*;
use crate::go_rand::fixture_legacy::LegacyRand;
use crate::limits::{CancelReason, Cancellation, MAX_OPTIMIZATION_WORK_UNITS};

#[test]
fn optimizer_median_singleton_coordinates_and_work_match_the_source() {
    let mut input = neighbor(1, [1.25, -2.75], [4.0, 8.0]);
    for (mode, expected) in [
        (Mode::Sizeless, [1.25 + 0.5, -2.75 + 0.5]),
        (
            Mode::Sized(3.0),
            [(1.25 + 4.0 / 2.0) / 3.0, (-2.75 + 8.0 / 2.0) / 3.0],
        ),
    ] {
        let mut guard = OptimizationWorkGuard::new(Cancellation::None, "test", 1).unwrap();
        let actual = median([Some(input)].into_iter(), mode, &mut guard).unwrap();
        assert_eq!(bits(actual), expected.map(f64::to_bits));
        assert_eq!(guard.used(), 1);
    }
    input.origin.x = f64::NAN;
    let mut guard = OptimizationWorkGuard::new(Cancellation::None, "test", 1).unwrap();
    let actual = median([Some(input)].into_iter(), Mode::Sizeless, &mut guard).unwrap();
    assert!(actual.x.is_nan());
    assert_eq!(actual.y.to_bits(), (-2.75_f64 + 0.5).to_bits());

    let mut guard = OptimizationWorkGuard::new(Cancellation::None, "test", 1).unwrap();
    guard.step().unwrap();
    let result = median([Some(input)].into_iter(), Mode::Sizeless, &mut guard).unwrap_err();
    assert_eq!(result.into_layout_error(), Error::WorkLimit);
    assert_eq!(guard.used(), 1);
}

#[test]
fn optimizer_median_singleton_retains_source_error_and_polling_order() {
    let input = neighbor(1, [10.0, 15.0], [20.0, 30.0]);
    let remaining = Cell::new(2);
    let cancel = || match remaining.get() {
        0 => Some(CancelReason::Cancelled),
        n => {
            remaining.set(n - 1);
            None
        }
    };
    let mut guard = OptimizationWorkGuard::new(
        Cancellation::Poll(&cancel),
        "test",
        MAX_OPTIMIZATION_WORK_UNITS,
    )
    .unwrap();
    let err = median([Some(input)].into_iter(), Mode::Sized(0.0), &mut guard).unwrap_err();
    assert_eq!(err.to_string(), "test: context canceled");
    assert_eq!(err.into_layout_error(), Error::Cancelled);
    assert_eq!(guard.used(), 1);

    remaining.set(1);
    let mut guard = OptimizationWorkGuard::new(
        Cancellation::Poll(&cancel),
        "test",
        MAX_OPTIMIZATION_WORK_UNITS,
    )
    .unwrap();
    let err = median([None].into_iter(), Mode::Sizeless, &mut guard).unwrap_err();
    assert_eq!(
        err.to_string(),
        "TALA test cannot compute a median with an unpositioned neighbor"
    );
    assert_eq!(guard.used(), 1);
}

#[test]
fn optimizer_median_matches_all_legacy_samples_and_the_pinned_source() {
    let mut random = LegacyRand::new(29);
    let values = [
        0.0,
        -0.0,
        10.0,
        10.0,
        20.0,
        -5.0,
        7.5,
        f64::from_bits(0x7ff8_0000_0000_0001),
        f64::INFINITY,
    ];
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for trial in 0..20_000 {
        let count = 2 + pick(&mut random, 10);
        let mut pool = Vec::with_capacity(count);
        let mut nodes = Vec::with_capacity(count);
        let value = |random: &mut LegacyRand| values[pick(random, values.len())];
        for _ in 0..count {
            if !pool.is_empty() && random.intn(4) == 0 {
                nodes.push(pool[pick(&mut random, pool.len())]);
                continue;
            }
            let id = 1 + random.intn(6) as i64;
            let size = [value(&mut random), value(&mut random)];
            let origin = [value(&mut random), value(&mut random)];
            let body = (random.intn(200) != 0).then(|| neighbor(id, origin, size));
            pool.push(body);
            nodes.push(body);
        }
        let mode = if random.intn(2) == 0 {
            Mode::Sized(10.0)
        } else {
            Mode::Sizeless
        };
        let limit = if random.intn(4) == 0 {
            random.intn(40)
        } else {
            u64::MAX
        };
        let guards =
            || OptimizationWorkGuard::new(Cancellation::None, "LocalOptimize", limit).unwrap();
        let (mut current, mut legacy) = (guards(), guards());
        let actual = median(nodes.iter().copied(), mode, &mut current);
        let expected = legacy_median(&nodes, mode, &mut legacy);
        let describe = |result: Result<Point, MedianError>| {
            result.map_or_else(
                |err| ([0; 2], err.to_string()),
                |point| (bits(point), "<nil>".to_owned()),
            )
        };
        let actual = describe(actual);
        let expected = describe(expected);
        assert_eq!(actual, expected, "median sample {trial}");
        assert_eq!(current.used(), legacy.used(), "work sample {trial}");
        let ([x, y], diagnostic) = actual;
        for byte in [x, y, current.used()]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .chain(diagnostic.bytes())
            .chain(*b"\n")
        {
            digest = (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!(digest, 0x6971_f4f5_b0fb_5bfb);
}

fn legacy_median(
    neighbors: &[Option<Neighbor>],
    mode: Mode,
    guard: &mut OptimizationWorkGuard<'_>,
) -> Result<Point, MedianError> {
    let mut horizontal = Vec::with_capacity(neighbors.len());
    let mut vertical = Vec::with_capacity(neighbors.len());
    for &neighbor in neighbors {
        guard.step()?;
        let neighbor = neighbor.ok_or_else(|| MedianError {
            location: guard.location(),
            cause: MedianFailure::Invalid(InvalidInput::Unpositioned),
        })?;
        horizontal.push(neighbor);
        vertical.push(neighbor);
    }
    let mut coordinate = |mut nodes: Vec<Neighbor>, decompose: fn(Neighbor) -> [f64; 2]| {
        guard.add_sort(nodes.len() as i64)?;
        let key = |node| {
            let [origin, size] = decompose(node);
            if matches!(mode, Mode::Sized(_)) {
                origin + size / 2.0
            } else {
                origin
            }
        };
        // All inputs of the original legacy corpus are within Go's sort.Slice insertion range.
        for i in 1..nodes.len() {
            let value = nodes[i];
            let mut j = i;
            while j > 0 {
                let old = nodes[j - 1];
                let strictly_precedes = if key(value) == key(old) {
                    value.id < old.id
                } else {
                    key(value) < key(old)
                };
                if !strictly_precedes {
                    break;
                }
                nodes[j] = old;
                j -= 1;
            }
            nodes[j] = value;
        }
        let i = nodes.len() / 2;
        let [a, size_a] = decompose(nodes[i]);
        let [b, size_b] = decompose(nodes[i - 1]);
        let even = nodes.len().is_multiple_of(2);
        Ok::<_, MedianError>(match mode {
            Mode::Sized(cell) => {
                let centered = a + size_a / 2.0;
                (if even {
                    (centered + b + size_b / 2.0) / 2.0
                } else {
                    centered
                }) / cell
            }
            Mode::Sizeless => {
                let centered = a + 0.5;
                if even { (centered + b) / 2.0 } else { centered }
            }
        })
    };
    Ok(Point {
        x: coordinate(horizontal, |node| [node.origin.x, node.size.x])?,
        y: coordinate(vertical, |node| [node.origin.y, node.size.y])?,
    })
}

fn neighbor(id: i64, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> Neighbor {
    Neighbor {
        id,
        origin: Point { x, y },
        size: Point {
            x: width,
            y: height,
        },
    }
}

fn bits(point: Point) -> [u64; 2] {
    [point.x.to_bits(), point.y.to_bits()]
}

fn pick(random: &mut LegacyRand, length: usize) -> usize {
    usize::try_from(random.intn(length as u64)).unwrap()
}
