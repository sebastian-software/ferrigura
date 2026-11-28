use super::*;

#[test]
fn step_midpoints_follow_the_wedge_at_the_exact_threshold() {
    let [top, left, ..] = relative_ports(PortShape::Step, 35.0, 60.0);
    assert_eq!(top.values().nth(1).unwrap()[0], 0.25);
    assert_eq!(left.values().nth(1).unwrap()[0], 0.5);
}

#[test]
fn positioned_port_order_coordinates_center_flags_and_mirrors_match_pinned_go() {
    use crate::go_rand::GoRand;

    let mut random = GoRand::new(1857);
    let mut draw = |n| f64::from(u32::try_from(random.int31n(n)).unwrap());
    let mut count = 0;
    let mut fingerprint = 14_695_981_039_346_656_037_u64;
    let mut add = |value: u64| fingerprint = (fingerprint ^ value).wrapping_mul(1_099_511_628_211);
    for trial in 0..243 {
        let x = (draw(1800) - 800.0) / 4.0;
        let y = (draw(2000) - 900.0) / 4.0;
        let mut width = (draw(1599) + 1.0) / 4.0;
        let mut height = (draw(1200) + 1.0) / 4.0;
        if trial % 3 == 0 {
            width = 34.75 + f64::from(trial % 5) / 4.0;
        }
        if trial % 7 == 0 {
            height = 47.75 + f64::from(trial % 5) / 4.0;
        }
        let node = NodeGeometry {
            id: String::new(),
            x,
            y,
            width,
            height,
        };
        for shape in [
            PortShape::Square,
            PortShape::Diamond,
            PortShape::Circle,
            PortShape::Oval,
            PortShape::Cylinder,
            PortShape::Hexagon,
            PortShape::Step,
        ] {
            for port in positioned_shape_ports(shape, &node) {
                for value in [port.point.x, port.point.y] {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let offset = ((value + 1_000_000.0) * 4.0) as u64;
                    add(offset);
                }
                add(u64::from(port.side.flag()));
                add(u64::from(port.center));
                add(port.mirror.map_or(0, |index| index as u64 + 1));
                count += 1;
            }
        }
    }
    assert_eq!(count, 17_982);
    assert_eq!(fingerprint, 0xe9ae_a9b1_df0f_5bef);
}

fn table_ports(columns: u16) -> [Vec<[f64; 2]>; 4] {
    relative_ports(PortShape::Table(columns), 100.0, 120.0).map(|group| group.values().collect())
}

#[test]
fn table_rows_follow_the_header_and_share_left_right_offsets() {
    let [top, left, bottom, right] = table_ports(4);
    assert_eq!(
        [top.len(), left.len(), bottom.len(), right.len()],
        [3, 4, 3, 4]
    );
    for ports in [left, right] {
        assert_eq!(
            ports.iter().map(|p| p[1]).collect::<Vec<_>>(),
            [0.3, 0.5, 0.7, 0.9]
        );
    }
}

#[test]
fn table_without_columns_has_two_header_ports() {
    let [top, left, bottom, right] = table_ports(0);
    assert_eq!(
        [top.len(), left.len(), bottom.len(), right.len()],
        [3, 1, 3, 1]
    );
    assert_eq!(left, [[0.0, 0.5]]);
    assert_eq!(right, [[1.0, 0.5]]);
}

#[test]
fn table_with_rows_has_no_center_ports() {
    assert_eq!(PortShape::Table(4).center_slots(), None);
    assert!(table_metadata(4).iter().all(|port| !port.center));
}

#[test]
fn table_without_rows_has_one_center_port_for_each_side() {
    assert_eq!(PortShape::Table(0).center_slots(), Some([1, 3, 5, 7]));
    assert_eq!(
        table_metadata(0)
            .iter()
            .enumerate()
            .filter_map(|(index, port)| port.center.then_some(index))
            .collect::<Vec<_>>(),
        [1, 3, 5, 7]
    );
}

#[test]
fn table_with_rows_has_no_mirrored_ports() {
    assert!(table_metadata(4).iter().all(|port| port.mirror.is_none()));
}

#[test]
fn table_without_rows_mirrors_opposite_center_ports() {
    let ports = table_metadata(0);
    for [source, opposite] in [[1, 5], [5, 1], [3, 7], [7, 3]] {
        assert_eq!(ports[source].mirror, Some(opposite));
    }
}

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

#[test]
fn table_columns_are_mutable_only_for_table_policies() {
    let mut table = PortShape::Table(0);
    assert_eq!(table.table_columns(), 0);
    table.set_table_columns(4);
    assert_eq!(table.table_columns(), 4);
    let mut circle = PortShape::Circle;
    circle.set_table_columns(4);
    assert_eq!(circle, PortShape::Circle);
    assert_eq!(circle.table_columns(), 0);
}

fn table_metadata(columns: u16) -> Vec<ShapePort> {
    let body = NodeGeometry {
        id: "table".into(),
        x: -29.25,
        y: 47.75,
        width: 117.5,
        height: 965.5,
    };
    positioned_shape_ports(PortShape::Table(columns), &body).collect()
}

#[test]
fn materialized_table_ports_and_direct_row_lookup_match_live_go() {
    let mut fingerprint = 14695981039346656037_u64;
    let mut add = |value| {
        fingerprint ^= value;
        fingerprint = fingerprint.wrapping_mul(1099511628211);
    };
    let columns = [
        0, 1, 4, 5, 7, 8, 9, 10, 16, 31, 32, 65, 100, 133, 149, 231, 997, 1024, 9999,
    ];
    let rectangle = NodeGeometry {
        id: "table".into(),
        x: -29.25,
        y: 47.75,
        width: 117.5,
        height: 965.5,
    };
    let mut count = 0;
    for columns in columns {
        add(u64::from(columns));
        let shape = PortShape::Table(columns);
        let mut row = [0_u16; 4];
        for (index, port) in positioned_shape_ports(shape, &rectangle).enumerate() {
            let side = port.side.flag().trailing_zeros() as usize;
            add(((port.point.x + 1000.0) * 4.0) as u64);
            add(((port.point.y + 1000.0) * 4.0) as u64);
            add(side as u64);
            add(port.mirror.map_or(0, |mirror| mirror as u64 + 1));
            if matches!(port.side, PortSide::Left | PortSide::Right) {
                assert_eq!(shape.table_port_index(port.side, row[side]), Some(index));
                assert_eq!(
                    positioned_table_column_port(shape, &rectangle, port.side, row[side]),
                    Some(port.point)
                );
                row[side] += 1;
            }
            count += 1;
        }
    }
    assert_eq!(count, 25758);
    assert_eq!(fingerprint, 0x16bb_cbce_f209_57f4);
}
