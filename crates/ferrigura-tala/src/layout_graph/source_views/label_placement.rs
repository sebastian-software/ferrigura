// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{placement,guard}.go.

use super::{GraphArena, ViewId};
use crate::labeling::{LabelWork, PADDING};
use crate::quality::{
    Box,
    labels::{covers, overlaps},
    routes::box_crosses_line,
};
use crate::{Error, Point};

mod nodes;
pub(super) mod proof;

const STAGE: &str = "PlaceLabels";

struct LabelPlacement<'a> {
    arena: &'a GraphArena,
    view: ViewId,
}

impl LabelPlacement<'_> {
    fn route(&self, slot: usize) -> &[Point] {
        self.arena.edge_routes.get(&slot).map_or(&[], Vec::as_slice)
    }

    fn terminal_obstacles(
        &self,
        placed: &mut Vec<Box>,
        work: &mut LabelWork<'_>,
    ) -> Result<(), Error> {
        for &edge in &self.arena.view(self.view).edges {
            work.add(1)?;
            if let Some(terminal) = self.arena.edge_endpoint_labels.get(&edge) {
                for (endpoint, size) in terminal.size.iter().enumerate() {
                    if size.is_none() {
                        continue;
                    }
                    for _ in 0..3 {
                        work.add(self.route(edge).len())?;
                    }
                    let box_value = self
                        .arena
                        .source_terminal_caption_box(edge, endpoint)?
                        .ok_or(Error::InvalidGraph)?;
                    work.finish()?;
                    placed.push(box_value);
                }
            }
        }
        Ok(())
    }

    fn reserve_edge_caption(&self, slot: usize, work: &mut LabelWork<'_>) -> Result<Box, Error> {
        let measured = self.arena.ordered_graph.edges[slot]
            .label
            .as_ref()
            .ok_or(Error::InvalidGraph)?;
        for _ in 0..2 {
            work.add(self.route(slot).len())?;
        }
        let point = self
            .arena
            .source_route_label_top_left(slot)?
            .ok_or(Error::InvalidGraph)?;
        work.finish()?;
        Ok(Box {
            x: point.x,
            y: point.y,
            width: measured.width,
            height: measured.height,
        })
    }

    fn route_hits(
        &self,
        body: Box,
        routes: impl IntoIterator<Item = usize>,
        padding: f64,
        work: &mut LabelWork<'_>,
    ) -> Result<usize, Error> {
        let mut count = 0;
        for slot in routes {
            work.add(1)?;
            for leg in self.route(slot).windows(2) {
                work.add(1)?;
                count += usize::from(box_crosses_line(body, leg[0], leg[1], padding));
            }
        }
        Ok(count)
    }
}

fn obstacle_hits(
    body: Box,
    obstacles: &[Box],
    padding: f64,
    partial: bool,
    work: &mut LabelWork<'_>,
) -> Result<usize, Error> {
    let mut count = 0;
    for &obstacle in obstacles {
        work.add(1)?;
        count +=
            usize::from(overlaps(body, obstacle, padding) && !(partial && covers(obstacle, body)));
    }
    Ok(count)
}

fn padded(body: Box, amount: f64) -> Box {
    Box {
        x: body.x - amount,
        y: body.y - amount,
        width: body.width + 2.0 * amount,
        height: body.height + 2.0 * amount,
    }
}
