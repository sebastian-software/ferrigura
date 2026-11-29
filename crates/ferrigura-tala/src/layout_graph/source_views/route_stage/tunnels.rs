// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/tunnel.go and layoutgraph/node.go.

use super::{GraphArena, SourceRouteGuard, ViewId};
use crate::layout_graph::geometry::{go_max, go_min};
use crate::node_shape::step_wedge_width;
use crate::{Error, geometry::Box};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

#[cfg(test)]
mod tests;

pub(super) const TUNNEL_SPACING: f64 = 40.0;

/// The source range scan accepts the OVG build guard or the route-stage guard.
pub(crate) trait TunnelWork {
    fn step(&mut self) -> Result<(), Error>;
    fn checkpoint(&self) -> Result<(), Error>;
}

impl TunnelWork for SourceRouteGuard<'_> {
    fn step(&mut self) -> Result<(), Error> {
        Self::step(self)
    }
    fn checkpoint(&self) -> Result<(), Error> {
        self.finish()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TunnelSpan {
    pub(crate) start: f64,
    pub(crate) end: f64,
}

pub(crate) struct TunnelRanges {
    pub(crate) horizontal: bool,
    pub(crate) spans: Vec<TunnelSpan>,
}

impl GraphArena {
    /// Finds free intervals in the overlap of two bodies, charging the
    /// supplied source guard in traversal order. None distinguishes the
    /// upstream nil result from an empty but visible set of intervals.
    pub(crate) fn source_tunnel_ranges(
        &self,
        view: ViewId,
        [first, second]: [usize; 2],
        filter_short: bool,
        work: &mut impl TunnelWork,
    ) -> Result<Option<TunnelRanges>, Error> {
        let first_box = self.node_box(first)?.ok_or(Error::InvalidGraph)?;
        let second_box = self.node_box(second)?.ok_or(Error::InvalidGraph)?;
        work.step()?;
        let horizontal = visible(first_box, second_box, true);
        if !horizontal {
            work.step()?;
            if !visible(first_box, second_box, false) {
                return Ok(None);
            }
        }
        let [first_along, first_across] = sides(first_box, horizontal);
        let [second_along, second_across] = sides(second_box, horizontal);
        let blocker_overlap = TunnelSpan {
            start: go_max(first_across.start, second_across.start),
            end: go_min(first_across.end, second_across.end),
        };
        let overlap = if horizontal {
            blocker_overlap
        } else {
            TunnelSpan {
                start: blocker_overlap.start,
                end: go_min(
                    first_across.end - self.sequence_tunnel_wedge(first, first_box.width),
                    second_across.end - self.sequence_tunnel_wedge(second, second_box.width),
                ),
            }
        };
        work.step()?;
        let mut ranges = vec![overlap];
        for &obstacle in &self.view(view).nodes {
            work.step()?;
            if obstacle == first || obstacle == second {
                continue;
            }
            let mut shares_ancestry = false;
            for (descendant, ancestor) in [
                (obstacle, first),
                (first, obstacle),
                (obstacle, second),
                (second, obstacle),
            ] {
                shares_ancestry |=
                    self.is_source_route_descendant_with(descendant, ancestor, || work.step())?;
            }
            if shares_ancestry {
                continue;
            }
            let body = self.node_box(obstacle)?.ok_or(Error::InvalidGraph)?;
            let [along, across] = sides(body, horizontal);
            let entirely_between = (first_along.end <= along.start
                && along.end <= second_along.start)
                || (second_along.end <= along.start && along.end <= first_along.start);
            if entirely_between
                && across.start <= blocker_overlap.start
                && across.end >= blocker_overlap.end
            {
                return Ok(None);
            }
            if !(first_along.start < along.start && along.start < second_along.start
                || second_along.start < along.start && along.start < first_along.start)
            {
                continue;
            }
            let mut retained = Vec::new();
            for range in ranges {
                work.step()?;
                retained.extend(cut_range(range, across).into_iter().flatten());
            }
            ranges = Vec::new();
            work.checkpoint()?;
            for span in retained {
                work.step()?;
                if !filter_short || span.end - span.start >= TUNNEL_SPACING {
                    ranges.push(span);
                }
            }
        }
        Ok(Some(TunnelRanges {
            horizontal,
            spans: ranges,
        }))
    }

    fn sequence_tunnel_wedge(&self, node: usize, width: f64) -> f64 {
        self.node_state[node].sequence.map_or(0.0, |sequence| {
            if self.sequence_records[sequence.0].nodes.last().copied() == Some(node) {
                0.0
            } else {
                step_wedge_width(width)
            }
        })
    }
}

fn visible(first: Box, second: Box, horizontal: bool) -> bool {
    let [_, first] = sides(first, horizontal);
    let [_, second] = sides(second, horizontal);
    !(first.start > second.end + 0.0 || first.end + 0.0 < second.start)
}

fn sides(body: Box, horizontal: bool) -> [TunnelSpan; 2] {
    let x = TunnelSpan {
        start: body.x,
        end: body.right(),
    };
    let y = TunnelSpan {
        start: body.y,
        end: body.bottom(),
    };
    if horizontal { [x, y] } else { [y, x] }
}

fn cut_range(range: TunnelSpan, obstacle: TunnelSpan) -> [Option<TunnelSpan>; 2] {
    if obstacle.start <= range.start && obstacle.end >= range.end {
        [None, None]
    } else if obstacle.start > range.start && obstacle.end < range.end {
        [
            Some(TunnelSpan {
                start: range.start,
                end: obstacle.start,
            }),
            Some(TunnelSpan {
                start: obstacle.end,
                end: range.end,
            }),
        ]
    } else if obstacle.start <= range.start
        && obstacle.end < range.end
        && obstacle.end > range.start
    {
        [
            Some(TunnelSpan {
                start: obstacle.end,
                end: range.end,
            }),
            None,
        ]
    } else if obstacle.start > range.start
        && obstacle.end >= range.end
        && obstacle.start < range.end
    {
        [
            Some(TunnelSpan {
                start: range.start,
                end: obstacle.start,
            }),
            None,
        ]
    } else {
        [Some(range), None]
    }
}
