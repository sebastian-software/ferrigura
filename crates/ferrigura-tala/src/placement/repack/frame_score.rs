// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/packing/score.go.

use crate::layout_graph::{LayoutGraph, Shape, pilot::compound_frame_padding};
use crate::limits::WorkGuard;
use crate::{Error, NodeGeometry};

use super::super::{COMPONENT_GAP, footprint, routed_inventory::spend};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum FrameScore {
    #[default]
    Plain,
    Desired {
        horizontal: bool,
        size: f64,
    },
    Reserved {
        horizontal: bool,
        size: f64,
    },
    Grid {
        width: f64,
        height: f64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub(super) struct Score {
    pub(super) decoration_body_overlaps: usize,
    pub(super) decoration_pairs: usize,
    excess_area: f64,
    footprint: f64,
}

impl Score {
    pub(super) const WORST: Self = Self {
        decoration_body_overlaps: usize::MAX,
        decoration_pairs: usize::MAX,
        excess_area: f64::INFINITY,
        footprint: f64::INFINITY,
    };

    pub(super) fn usable(self) -> bool {
        self.footprint < f64::INFINITY && self.excess_area < f64::INFINITY
    }
}

impl FrameScore {
    fn desired([width, height]: [Option<f64>; 2]) -> Self {
        match (width, height) {
            (Some(size), None) => Self::Desired {
                horizontal: true,
                size,
            },
            (None, Some(size)) => Self::Desired {
                horizontal: false,
                size,
            },
            _ => Self::Plain,
        }
    }

    pub(crate) fn for_container(
        graph: &LayoutGraph,
        root: usize,
        bodies: &[NodeGeometry],
        work: &mut WorkGuard<'_>,
    ) -> Result<Self, Error> {
        let container = &graph.nodes[root];
        let requested = [container.desired_width, container.desired_height];
        let desired = Self::desired(requested);
        if requested == [None, None]
            || container.shape != Shape::Square
            || container.children.len() < 2
        {
            return Ok(desired);
        }
        let both = requested.iter().all(Option::is_some);
        let first = &bodies[container.children[0]];
        let mut span = (container.children.len() - 1) as f64 * COMPONENT_GAP;
        for &slot in &container.children {
            spend(work, 1)?;
            let node = &graph.nodes[slot];
            let body = &bodies[slot];
            if node.shape != Shape::Square
                || !node.children.is_empty()
                || !node.incident_edges.is_empty()
                || node.fixed_top_left.is_some()
                || both && [body.width, body.height] != [first.width, first.height]
            {
                return Ok(desired);
            }
            span += if requested[0].is_some() {
                body.width
            } else {
                body.height
            };
        }
        let [left, top, right, bottom] = compound_frame_padding(graph, root, &bodies[root]);
        let [pad_x, pad_y] = [left + right, top + bottom];
        if let [Some(width), Some(height)] = requested {
            let [width, height] = [width - pad_x, height - pad_y];
            let columns = ((width + COMPONENT_GAP) / (first.width + COMPONENT_GAP)).floor();
            let rows = ((height + COMPONENT_GAP) / (first.height + COMPONENT_GAP)).floor();
            if columns >= 1.0 && rows >= 1.0 && columns * rows >= container.children.len() as f64 {
                return Ok(Self::Grid { width, height });
            }
        } else if let Self::Desired { horizontal, size } = desired {
            let available = size - if horizontal { pad_x } else { pad_y };
            if span <= available {
                return Ok(Self::Reserved {
                    horizontal,
                    size: available,
                });
            }
        }
        Ok(desired)
    }

    pub(super) fn score(self, mut width: f64, mut height: f64) -> Score {
        let mut excess_area = 0.0;
        let mut shortfall: f64 = 0.0;
        match self {
            Self::Plain => {}
            Self::Desired { horizontal, size } => {
                shortfall = (size - if horizontal { width } else { height }).max(0.0);
            }
            Self::Reserved { horizontal, size } => {
                let extent = if horizontal { &mut width } else { &mut height };
                *extent = extent.max(size);
            }
            Self::Grid {
                width: grid_width,
                height: grid_height,
            } => {
                excess_area =
                    width.max(grid_width) * height.max(grid_height) - grid_width * grid_height;
            }
        }
        Score {
            excess_area,
            footprint: footprint(width, height) + shortfall * shortfall * 0.5,
            ..Score::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_axis_and_grid_use_the_reference_frame_scores() {
        use crate::limits::{Cancellation, MAX_BIN_PACK_WORK_UNITS};
        use crate::placement::routed_inventory::tests::positioned;

        let (mut graph, layout) = positioned(
            &[
                ("container", None, [0.0, 0.0, 280.0, 230.0]),
                ("first", Some("container"), [60.0, 60.0, 20.0, 20.0]),
                ("second", Some("container"), [250.0, 100.0, 20.0, 20.0]),
            ],
            &[],
        );
        graph.nodes[0].desired_width = Some(280.0);
        let mut work =
            WorkGuard::new(Cancellation::None, "BinPack", MAX_BIN_PACK_WORK_UNITS).unwrap();
        let single = FrameScore::for_container(&graph, 0, &layout.nodes, &mut work).unwrap();
        assert_eq!(
            single,
            FrameScore::Reserved {
                horizontal: true,
                size: 160.0
            }
        );
        assert_eq!(
            single.score(210.0, 60.0),
            Score {
                excess_area: 0.0,
                footprint: 23_850.0,
                ..Score::default()
            }
        );

        graph.nodes[0].desired_height = Some(230.0);
        let grid = FrameScore::for_container(&graph, 0, &layout.nodes, &mut work).unwrap();
        assert_eq!(
            grid,
            FrameScore::Grid {
                width: 160.0,
                height: 110.0
            }
        );
        assert_eq!(
            grid.score(210.0, 60.0),
            Score {
                excess_area: 5_500.0,
                footprint: 23_850.0,
                ..Score::default()
            }
        );
    }

    #[test]
    fn guarded_frame_score_keeps_the_legacy_scalar_policy() {
        for (requested, penalty) in [
            ([None, None], 0.0),
            ([Some(300.0), None], 190.0),
            ([None, Some(250.0)], 180.0),
        ] {
            let (width, height) = (110.0_f64, 70.0_f64);
            let legacy =
                width * height + (width - height).powi(2) * 0.5_f64 + penalty * penalty * 0.5_f64;
            assert_eq!(
                FrameScore::desired(requested).score(width, height),
                Score {
                    excess_area: 0.0,
                    footprint: legacy,
                    ..Score::default()
                }
            );
        }
    }

    #[test]
    fn packing_score_orders_collision_and_frame_costs() {
        let with_collision = Score {
            decoration_body_overlaps: 1,
            footprint: 10.0,
            ..Score::default()
        };
        let clear = Score {
            excess_area: 1e19,
            footprint: 1e20,
            ..Score::default()
        };
        let within_frame = Score {
            footprint: 1e25,
            ..Score::default()
        };
        assert!(clear < with_collision);
        assert!(within_frame < clear);
        assert!(
            clear
                < Score {
                    decoration_pairs: 1,
                    ..Score::default()
                }
        );
    }
}
