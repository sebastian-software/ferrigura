// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn tala_font_sizes_match_d2_adapter_contract() {
    assert_eq!(FONT_SIZES, [13, 14, 16, 20, 24, 28, 32]);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Geometry {
    dimensions: [f64; 2],
    font: Option<i32>,
    label: Option<[f64; 2]>,
}

#[derive(Default)]
struct Constraints {
    aspect_ratio_one: bool,
    table_or_class: bool,
    has_fixed_geometry: bool,
}

fn prescale(input: Geometry, constraints: Constraints, adjacent: &[usize]) -> Geometry {
    let [mut width, mut height] = input.dimensions;
    let mut font = input.font;
    let mut label = input.label.map(|[width, height]| Label {
        text: String::new(),
        width,
        height,
    });
    Node {
        width: &mut width,
        height: &mut height,
        aspect_ratio_one: constraints.aspect_ratio_one,
        table_or_class: constraints.table_or_class,
        has_fixed_geometry: constraints.has_fixed_geometry,
        font_size: &mut font,
        label: label.as_mut(),
    }
    .apply(0, adjacent.iter().copied());
    Geometry {
        dimensions: [width, height],
        font,
        label: label.map(|label| [label.width, label.height]),
    }
}

#[test]
fn pinned_prescale_font_and_label_geometry() {
    let authored = Geometry {
        dimensions: [16.0, 33.0],
        label: Some([17.2, 9.25]),
        ..Geometry::default()
    };
    let automatic = Geometry {
        dimensions: [86.5, 55.0],
        font: Some(16),
        ..authored
    };
    let rounded = Geometry {
        dimensions: [89.5, 100.0],
        font: Some(16),
        label: Some([14.25, 8.0]),
    };
    for (input, adjacent, expected) in [
        (
            authored,
            [1, 1, 1, 1].as_slice(),
            Geometry {
                dimensions: [200.0, 200.0],
                ..authored
            },
        ),
        (
            automatic,
            &[1, 1, 1, 1],
            Geometry {
                dimensions: [200.0, 200.0],
                font: Some(32),
                label: Some([35.0, 19.0]),
            },
        ),
        (
            rounded,
            &[1, 1],
            Geometry {
                dimensions: [125.0, 125.0],
                font: Some(20),
                label: Some([18.0, 10.0]),
            },
        ),
    ] {
        assert_eq!(prescale(input, Constraints::default(), adjacent), expected);
    }
}

#[test]
fn pinned_prescale_port_demand_and_constraints() {
    let square = Constraints {
        aspect_ratio_one: true,
        ..Constraints::default()
    };
    let round_fixed = Constraints {
        aspect_ratio_one: true,
        has_fixed_geometry: true,
        ..Constraints::default()
    };
    let desired = Constraints {
        has_fixed_geometry: true,
        ..Constraints::default()
    };
    let columns = Constraints {
        table_or_class: true,
        ..Constraints::default()
    };
    for (name, dimensions, constraints, adjacent, expected) in [
        (
            "real square",
            [30.0, 31.0],
            square,
            [1, 1].as_slice(),
            [120.0, 120.0],
        ),
        (
            "round before fixed skip",
            [30.0, 38.2],
            round_fixed,
            &[1, 1],
            [38.2, 38.2],
        ),
        (
            "desired width or height",
            [31.2, 27.4],
            desired,
            &[1, 1],
            [31.2, 27.4],
        ),
        (
            "table or class",
            [22.5, 29.1],
            columns,
            &[1, 1],
            [22.5, 29.1],
        ),
        (
            "self-loops only",
            [17.5, 19.4],
            Constraints::default(),
            &[0, 0],
            [40.0, 40.0],
        ),
        (
            "one external and self-loop",
            [17.5, 19.4],
            Constraints::default(),
            &[0, 1],
            [17.5, 19.4],
        ),
        (
            "many individual neighbors",
            [45.2, 70.8],
            Constraints::default(),
            &[1, 2, 3, 4, 5, 6, 7, 8, 9],
            [160.0, 160.0],
        ),
        (
            "no incidence",
            [17.5, 19.4],
            Constraints::default(),
            &[],
            [17.5, 19.4],
        ),
    ] {
        let input = Geometry {
            dimensions,
            ..Geometry::default()
        };
        assert_eq!(
            prescale(input, constraints, adjacent).dimensions,
            expected,
            "{name}"
        );
    }
}
