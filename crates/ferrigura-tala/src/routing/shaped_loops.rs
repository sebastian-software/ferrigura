// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/loops/loops.go and internal/routing/trace.go.

use crate::node_shape::{PortSide, positioned_shape_ports};

use super::{NodeGeometry, Point, PortShape, SHARED_PORT_LOOP_GAP};

pub(super) fn corner_shape_loop(
    node: &NodeGeometry,
    shape: PortShape,
    sides: [PortSide; 2],
    [horizontal, vertical]: [f64; 2],
) -> [Point; 5] {
    let [from, to] = closest_ports(node, shape, sides);
    let bend = |mut port: Point, side| {
        match side {
            PortSide::Top => port.y = port.y - vertical - SHARED_PORT_LOOP_GAP,
            PortSide::Left => port.x = port.x - horizontal - SHARED_PORT_LOOP_GAP,
            PortSide::Bottom => port.y = port.y + vertical + SHARED_PORT_LOOP_GAP,
            PortSide::Right => port.x = port.x + horizontal + SHARED_PORT_LOOP_GAP,
        }
        port
    };
    let from_bend = bend(from, sides[0]);
    let to_bend = bend(to, sides[1]);
    let intersection = if matches!(sides[0], PortSide::Top | PortSide::Bottom) {
        Point {
            x: to_bend.x,
            y: from_bend.y,
        }
    } else {
        Point {
            x: from_bend.x,
            y: to_bend.y,
        }
    };
    [from, from_bend, intersection, to_bend, to]
}

fn closest_ports(node: &NodeGeometry, shape: PortShape, sides: [PortSide; 2]) -> [Point; 2] {
    let ports: Vec<_> = positioned_shape_ports(shape, node).collect();
    let mut minimum = f64::INFINITY;
    let mut closest = [Point { x: 0.0, y: 0.0 }; 2];
    for first in ports.iter().filter(|port| port.side == sides[0]) {
        for second in ports.iter().filter(|port| port.side == sides[1]) {
            let dx = first.point.x - second.point.x;
            let dy = first.point.y - second.point.y;
            let distance = (dx * dx + dy * dy).sqrt();
            if distance < minimum {
                closest = [first.point, second.point];
                minimum = distance;
            }
        }
    }
    closest
}
