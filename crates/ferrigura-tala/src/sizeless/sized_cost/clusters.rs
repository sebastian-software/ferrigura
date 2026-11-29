// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/{cluster,edge_length}.go.

use super::{Bounds, opposite};
use crate::layout_graph::Arrangement;
use crate::{NodeGeometry, Point};

/// One ordinary cluster endpoint restored for placement scoring. The vessel
/// owns movement, obstacles and the baseline edge distance.
#[derive(Clone, Copy)]
pub(crate) struct ClusterLink {
    pub member: i64,
    pub vessel: usize,
    pub arrangement: Arrangement,
    pub member_offset: Point,
    pub member_width: f64,
    pub member_height: f64,
    pub other_external: Option<usize>,
}

#[cfg(any(test, feature = "oracle-probes"))]
#[derive(Clone, Copy, PartialEq)]
pub(in crate::sizeless) struct ClusterScoringGeometry {
    vessel: usize,
    member: i64,
    arrangement: Arrangement,
    geometry: [u64; 4],
    other_external: Option<usize>,
}

impl ClusterLink {
    #[cfg(any(test, feature = "oracle-probes"))]
    pub(super) fn scoring_geometry(self) -> ClusterScoringGeometry {
        ClusterScoringGeometry {
            vessel: self.vessel,
            member: self.member,
            arrangement: self.arrangement,
            geometry: [
                self.member_offset.x,
                self.member_offset.y,
                self.member_width,
                self.member_height,
            ]
            .map(f64::to_bits),
            other_external: self.other_external,
        }
    }

    pub(in crate::sizeless) fn member_geometry(self, vessel: &NodeGeometry) -> NodeGeometry {
        NodeGeometry {
            id: self.member.to_string(),
            x: vessel.x + self.member_offset.x,
            y: vessel.y + self.member_offset.y,
            width: self.member_width,
            height: self.member_height,
        }
    }

    pub(super) fn member_bounds(self, vessel: Bounds) -> Bounds {
        let left = vessel.left + self.member_offset.x;
        let top = vessel.top + self.member_offset.y;
        Bounds {
            left,
            top,
            right: left + self.member_width,
            bottom: top + self.member_height,
        }
    }

    pub(super) fn endpoints(self, node: usize, first: Bounds, second: Bounds) -> [Bounds; 2] {
        if node == self.vessel {
            [self.member_bounds(first), second]
        } else {
            [first, self.member_bounds(second)]
        }
    }

    pub(super) fn penalized_distance(
        self,
        node: usize,
        [first, second]: [Bounds; 2],
        relative: i32,
        nodes: &[NodeGeometry],
        turn_cost: f64,
        mut distance: f64,
    ) -> f64 {
        let [vessel, external] = if node == self.vessel {
            [first, second]
        } else {
            [second, first]
        };
        let direction = vessel.direction_relative_to(external);
        let side = self.side(direction);
        if match self.arrangement {
            Arrangement::Row => matches!(relative, -2 | 2),
            Arrangement::Column => matches!(relative, 0 | 4),
        } {
            distance += 2.0 * turn_cost;
        }
        if let Some(other) = self.other_external
            && side != 0
            && self.side(vessel.direction_relative_to(Bounds::from(&nodes[other]))) == side
        {
            distance += turn_cost;
        }
        let a = vessel.center();
        let b = external.center();
        distance
            + match (self.arrangement, direction) {
                (Arrangement::Row, Some(0 | 4)) => (a.x - b.x).abs(),
                (Arrangement::Column, Some(-2 | 2)) => (a.y - b.y).abs(),
                _ => turn_cost,
            }
    }

    fn side(self, relative: Option<i32>) -> i32 {
        match (self.arrangement, relative) {
            (Arrangement::Row, Some(-1..=1)) | (Arrangement::Column, Some(-3..=-1)) => -1,
            (Arrangement::Row, Some(-3 | 3 | 4)) | (Arrangement::Column, Some(1..=3)) => 1,
            _ => 0,
        }
    }
}

pub(super) fn route_segment(first: Bounds, second: Bounds, relative: i32) -> [Point; 2] {
    let a = first.center();
    let b = second.center();
    match relative {
        -1..=1 => [
            Point {
                x: a.x,
                y: first.bottom,
            },
            Point {
                x: b.x,
                y: second.top,
            },
        ],
        -3 | 3 | 4 => [
            Point {
                x: a.x,
                y: first.top,
            },
            Point {
                x: b.x,
                y: second.bottom,
            },
        ],
        -2 => [
            Point {
                x: first.right,
                y: a.y,
            },
            Point {
                x: second.left,
                y: b.y,
            },
        ],
        2 => [
            Point {
                x: first.left,
                y: a.y,
            },
            Point {
                x: second.right,
                y: b.y,
            },
        ],
        _ => unreachable!("only compass orientations have a route segment"),
    }
}

pub(super) fn coalesce_direction(relative: i32, outgoing: bool, desired: i32) -> i32 {
    let compass = if outgoing {
        opposite(relative)
    } else {
        relative
    };
    let compass = match (desired, compass) {
        (-2, -3 | -1) | (2, 1 | 3) | (0, -1 | 1) | (4, -3 | 3) => desired,
        _ => compass,
    };
    if outgoing { opposite(compass) } else { compass }
}
