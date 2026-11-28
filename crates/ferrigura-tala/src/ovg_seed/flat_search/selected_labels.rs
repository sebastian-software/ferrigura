// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Ported from D2 TALA v0.10.0 at b463ea5d47272f4da6e1e08012dbb15a6a4dbcde.
// See internal/routing/selected_label_clearance.go.

use crate::{Error, NodeGeometry, Point};

use super::detours::paint::{
    corner_bounds, marker_bounds, overlaps, shaft_bounds, supports_marker,
};
use super::nudge_channels::safety::{Metrics, count_text_occlusions_with_bodies, inspect};
use super::shortcut::{length, orthogonal};
use super::{OrdinaryEdge, PositionedText, Rectangle, TextOwner, step};

mod lanes;
use lanes::{loop_corners, port_lanes};

const MAX_OBJECTS: usize = 32;
const MAX_POINTS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectedNodeText {
    pub area: Rectangle,
    pub outside: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectedRouteLabels {
    pub main: bool,
    pub endpoints: [bool; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SelectedRouteText {
    pub main: Option<Rectangle>,
    pub endpoints: [Option<Rectangle>; 2],
}

#[derive(Clone, Copy)]
struct Ink {
    area: Rectangle,
    text: bool,
}

impl Ink {
    const fn body(area: Rectangle) -> Self {
        Self { area, text: false }
    }

    const fn text(area: Rectangle) -> Self {
        Self { area, text: true }
    }
}

/// Moves suitably positioned attachment lanes to clear painted text on a
/// selected flat rectangular layout. `edge_text` evaluates retained label
/// positions for each trial path, including the main caption's paint padding.
/// Call `selected_routes_are_safe` after all selected-route stages to verify
/// their combined geometry.
/// # Errors
/// Returns an invalid graph for mismatched bodies, captions, or routes and
/// propagates errors from label positioning. Mutations publish atomically.
pub fn refine_ordinary_label_routes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    paths: &mut [Vec<Point>],
    node_text: &[Option<SelectedNodeText>],
    authored: &[SelectedRouteLabels],
    edge_text: impl Fn(usize, &[Point], &mut usize) -> Result<SelectedRouteText, Error>,
    work: &mut usize,
) -> Result<(), Error> {
    if nodes.len() > MAX_OBJECTS
        || edges.len() > MAX_OBJECTS
        || paths.len() > MAX_OBJECTS
        || paths.iter().map(Vec::len).sum::<usize>() > MAX_POINTS
    {
        return Ok(());
    }
    let drawing = Drawing {
        nodes,
        edges,
        node_text,
        authored,
        edge_text,
    };
    match drawing.refine(paths, work) {
        Err(Error::WorkLimit) => Ok(()),
        result => result,
    }
}

/// Inspects selected-route metrics that may veto later optional refinements.
/// Positioned text here uses its measured box without the edge-caption
/// paint padding used during trial geometry.
/// # Errors
/// Returns invalid graph for an inconsistent inventory or a work limit.
pub fn selected_routes_are_safe(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    before: &[Vec<Point>],
    after: &[Vec<Point>],
    node_text: &[Option<SelectedNodeText>],
    edge_text: impl Fn(usize, &[Point], &mut usize) -> Result<SelectedRouteText, Error>,
    work: &mut usize,
) -> Result<bool, Error> {
    selected_routes_are_safe_with_bodies(
        nodes,
        edges,
        before,
        after,
        (node_text, |_| true),
        edge_text,
        work,
    )
}

pub(crate) fn selected_routes_are_safe_with_bodies(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    before: &[Vec<Point>],
    after: &[Vec<Point>],
    (node_text, rectangular): (&[Option<SelectedNodeText>], impl Fn(usize) -> bool + Copy),
    edge_text: impl Fn(usize, &[Point], &mut usize) -> Result<SelectedRouteText, Error>,
    work: &mut usize,
) -> Result<bool, Error> {
    if before.len() != edges.len() || after.len() != edges.len() || node_text.len() != nodes.len() {
        return Err(Error::InvalidGraph);
    }
    if before == after {
        return Ok(true);
    }
    let mut base = Vec::new();
    for (owner, text) in node_text.iter().enumerate() {
        if let Some(text) = text {
            base.push(PositionedText {
                owner: TextOwner::Node(owner),
                area: text.area,
            });
        }
    }
    let mut metrics = |paths: &[Vec<Point>]| -> Result<(Metrics, usize), Error> {
        let mut texts = base.clone();
        for (index, path) in paths.iter().enumerate() {
            let label = edge_text(index, path, work)?;
            texts.extend(
                label
                    .main
                    .into_iter()
                    .chain(label.endpoints.into_iter().flatten())
                    .map(|area| PositionedText {
                        owner: TextOwner::Edge(index),
                        area,
                    }),
            );
        }
        Ok((
            inspect(nodes, edges, paths, rectangular, work)?,
            count_text_occlusions_with_bodies(nodes, edges, paths, &texts, rectangular, work)?,
        ))
    };
    let (after, after_text) = metrics(after)?;
    let (before, before_text) = metrics(before)?;
    Ok(after.crossings <= before.crossings
        && after.interior_crossings <= before.interior_crossings
        && after.obstructions <= before.obstructions
        && after_text <= before_text)
}

struct Drawing<'a, F> {
    nodes: &'a [NodeGeometry],
    edges: &'a [OrdinaryEdge],
    node_text: &'a [Option<SelectedNodeText>],
    authored: &'a [SelectedRouteLabels],
    edge_text: F,
}

impl<F> Drawing<'_, F>
where
    F: Fn(usize, &[Point], &mut usize) -> Result<SelectedRouteText, Error>,
{
    fn refine(&self, paths: &mut [Vec<Point>], work: &mut usize) -> Result<(), Error> {
        if self.nodes.len() != self.node_text.len()
            || paths.len() != self.edges.len()
            || self.authored.len() != self.edges.len()
            || self
                .edges
                .iter()
                .flat_map(|edge| edge.owners)
                .any(|node| node >= self.nodes.len())
        {
            return Err(Error::InvalidGraph);
        }
        let mut has_labels = self.node_text.iter().flatten().any(|text| text.outside);
        for (index, (edge, path)) in self.edges.iter().zip(paths.iter()).enumerate() {
            step(work)?;
            if edge.invisible || !orthogonal(path) || !supports_marker(edge) {
                return Ok(());
            }
            let labels = self.authored[index];
            has_labels |= labels.endpoints.into_iter().any(|present| present)
                || (edge.owners[0] == edge.owners[1] && labels.main);
        }
        if !has_labels {
            return Ok(());
        }

        let mut node_ink = Vec::new();
        for (node, text) in self.nodes.iter().zip(self.node_text) {
            step(work)?;
            node_ink.push(Ink::body(Rectangle::from(node)));
            if let Some(text) = text {
                node_ink.push(Ink::text(text.area));
            }
        }
        let mut paint = Vec::with_capacity(paths.len());
        let mut text = Vec::with_capacity(paths.len());
        for (edge, path) in paths.iter().enumerate() {
            step(work)?;
            let current_text = (self.edge_text)(edge, path, work)?;
            text.push(current_text);
            paint.push(edge_ink(&self.edges[edge], path, current_text, work)?);
        }

        let mut staged = paths.to_vec();
        for repair_loops in [true, false] {
            for index in 0..staged.len() {
                step(work)?;
                let owners = self.edges[index].owners;
                if (owners[0] == owners[1]) != repair_loops {
                    continue;
                }
                let candidates = if repair_loops {
                    loop_corners(
                        self.nodes,
                        self.edges,
                        self.authored[index],
                        index,
                        &staged[index],
                    )
                } else {
                    port_lanes(
                        self.nodes,
                        self.edges,
                        self.node_text,
                        &text,
                        index,
                        &staged[index],
                        work,
                    )?
                };
                if candidates.is_empty() {
                    continue;
                }
                let mut obstacles = node_ink.clone();
                for (other, paint) in paint.iter().enumerate() {
                    if other != index {
                        obstacles.extend_from_slice(paint);
                    }
                }
                let mut best_gain = 0;
                let mut best_length = f64::INFINITY;
                let mut best = None;
                for candidate in candidates {
                    step(work)?;
                    let candidate_text = (self.edge_text)(index, &candidate, work)?;
                    let candidate_ink =
                        edge_ink(&self.edges[index], &candidate, candidate_text, work)?;
                    let Some(gain) =
                        text_clearance_gain(&paint[index], &candidate_ink, &obstacles, work)?
                    else {
                        continue;
                    };
                    let trial_length = length(&candidate);
                    if gain > 0
                        && (gain > best_gain || (gain == best_gain && trial_length < best_length))
                    {
                        best_gain = gain;
                        best_length = trial_length;
                        best = Some((candidate, candidate_text, candidate_ink));
                    }
                }
                if let Some((path, new_text, new_ink)) = best {
                    staged[index] = path;
                    text[index] = new_text;
                    paint[index] = new_ink;
                }
            }
        }
        paths.clone_from_slice(&staged);
        Ok(())
    }
}

fn edge_ink(
    edge: &OrdinaryEdge,
    path: &[Point],
    text: SelectedRouteText,
    work: &mut usize,
) -> Result<Vec<Ink>, Error> {
    let mut result = Vec::new();
    result.extend(
        text.main
            .into_iter()
            .chain(text.endpoints.into_iter().flatten())
            .map(Ink::text),
    );
    for (index, pair) in path.windows(2).enumerate() {
        step(work)?;
        result.push(Ink::body(shaft_bounds(pair)));
        if let Some(bounds) = corner_bounds(path, index + 1) {
            result.push(Ink::body(bounds));
        }
    }
    result.extend(
        marker_bounds(edge, path)
            .into_iter()
            .flatten()
            .map(Ink::body),
    );
    Ok(result)
}

fn text_clearance_gain(
    before: &[Ink],
    after: &[Ink],
    obstacles: &[Ink],
    work: &mut usize,
) -> Result<Option<usize>, Error> {
    if before.len() != after.len() {
        return Ok(None);
    }
    let mut gain = 0;
    for (index, (&new, &old)) in after.iter().zip(before).enumerate() {
        step(work)?;
        for (&other_new, &other_old) in after[..index].iter().zip(&before[..index]) {
            step(work)?;
            if (new.text || other_new.text)
                && overlap_area(new.area, other_new.area) > overlap_area(old.area, other_old.area)
            {
                return Ok(None);
            }
        }
        if new.area == old.area {
            continue;
        }
        for obstacle in obstacles {
            step(work)?;
            let was = overlap_area(old.area, obstacle.area);
            let now = overlap_area(new.area, obstacle.area);
            if now > was {
                return Ok(None);
            }
            if was > 0.0 && now == 0.0 && (new.text || obstacle.text) {
                gain += 1;
            }
        }
    }
    Ok(Some(gain))
}

fn overlap_area(first: Rectangle, second: Rectangle) -> f64 {
    if !overlaps(first, second) {
        return 0.0;
    }
    let x = (first.x + first.width).min(second.x + second.width) - first.x.max(second.x);
    let y = (first.y + first.height).min(second.y + second.height) - first.y.max(second.y);
    x * y
}

#[cfg(test)]
mod tests;
