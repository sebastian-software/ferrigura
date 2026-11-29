// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn table_port_indices_include_adjacent_sides_in_pinned_order() {
    use super::super::slingshot::Orientation::*;
    let table = PortShape::Table(5);
    for (orientation, expected) in [
        (Top, &([0, 1, 2])[..]),
        (Left, &[3, 4, 5, 6, 7]),
        (Bottom, &[8, 9, 10]),
        (Right, &[11, 12, 13, 14, 15]),
        (TopLeft, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (TopRight, &[0, 1, 2, 11, 12, 13, 14, 15]),
        (BottomLeft, &[8, 9, 10, 3, 4, 5, 6, 7]),
        (BottomRight, &[8, 9, 10, 11, 12, 13, 14, 15]),
    ] {
        assert_eq!(
            table.port_indices(orientation).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn table_without_rows_retains_the_pinned_four_side_indices() {
    use super::super::slingshot::Orientation::*;
    let table = PortShape::Table(0);
    for (orientation, expected) in [
        (Top, &([0, 1, 2])[..]),
        (Left, &[3]),
        (Bottom, &[4, 5, 6]),
        (Right, &[7]),
    ] {
        assert_eq!(
            table.port_indices(orientation).collect::<Vec<_>>(),
            expected
        );
    }
}
