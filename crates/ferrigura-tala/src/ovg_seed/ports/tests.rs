use super::*;

#[test]
fn step_midpoints_follow_the_wedge_at_the_exact_threshold() {
    let ports = relative_ports(PortShape::Step, 35.0, 60.0);
    assert_eq!(ports[0].points[1][0], 0.25);
    assert_eq!(ports[1].points[1][0], 0.5);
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
