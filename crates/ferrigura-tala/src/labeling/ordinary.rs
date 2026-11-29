// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{placement,edge_placement,guard}.go.

#[cfg(any(test, feature = "oracle-probes"))]
use std::collections::HashMap;

#[cfg(any(test, feature = "oracle-probes"))]
use super::guard::is_descendant_of;
#[cfg(any(test, feature = "oracle-probes"))]
use super::{LabelCandidate, LabelSelection, MAX_WORK, NodeObstacle, Scenario};
#[cfg(any(test, feature = "oracle-probes"))]
use super::{LabelWork, PADDING};
#[cfg(any(test, feature = "oracle-probes"))]
use super::{best_clear_pair, overlaps, select_with_budget, unlocked};
#[cfg(any(test, feature = "oracle-probes"))]
use crate::compound::EdgeCaptionLocation;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::geometry::Box;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::labeling::guarded_shared_obstacles;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::layout_graph::{Label, LayoutGraph, RoutingCluster};
#[cfg(any(test, feature = "oracle-probes"))]
use crate::limits::{Cancellation, MAX_POSITIONED_ROUTE_POINTS, sort_checked};
#[cfg(any(test, feature = "oracle-probes"))]
use crate::node_shape::PortShape;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::route_output::{LAYOUT_STROKE_WIDTH, RoutedLabel, guarded_route_length};
#[cfg(any(test, feature = "oracle-probes"))]
use crate::{Error, Point};

pub(super) mod clusters;
#[cfg(any(test, feature = "oracle-probes"))]
mod node_captions;
#[cfg(any(test, feature = "oracle-probes"))]
mod selected;
#[cfg(any(test, feature = "oracle-probes"))]
use clusters::ClusterCaptions;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use node_captions::initialized_caption;
#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) use selected::place_new_edges;

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) struct OrdinaryLabels {
    /// Caption boxes in the positioned node coordinate frame, in node order.
    pub node_boxes: Vec<Option<Box>>,
    /// Whether each positioned caption is outside its node body.
    pub node_label_outside: Vec<bool>,
    node_captions: Vec<Option<node_captions::NodeCaption>>,
    /// Resolved anchor and metrics in input edge order.
    pub edge_labels: Vec<Option<RoutedLabel>>,
    /// Edge-label boxes use layout-time stroke width and original position.
    pub edge_boxes: Vec<Option<Box>>,
}

#[cfg(any(test, feature = "oracle-probes"))]
impl OrdinaryLabels {
    /// Recomputes each retained caption at the normalized body. The
    /// reference rounds each inside content box in its current frame.
    pub(crate) fn node_boxes_for(&self, nodes: impl IntoIterator<Item = Box>) -> Vec<Option<Box>> {
        self.node_captions
            .iter()
            .zip(nodes)
            .map(|(caption, body)| caption.map(|caption| caption.bounds(body)))
            .collect()
    }
}

/// Places movable node captions and edge labels on ordinary flat flowcharts.
/// Node inputs follow authored order. Edges and paths share caller order
/// and remain in layout-time orientation.
#[cfg(test)]
fn place_ordinary(
    nodes: &[Box],
    node_labels: &[Option<&Label>],
    paths: &[Vec<Point>],
    edge_labels: &[Option<&Label>],
    fixed_labels: &[Option<RoutedLabel>],
) -> Result<OrdinaryLabels, Error> {
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK)?;
    place(
        Geometry {
            nodes,
            paths,
            shapes: None,
        },
        node_labels,
        edge_labels,
        fixed_labels,
        None,
        &mut work,
    )
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) fn place_shaped_ordinary(
    nodes: &[Box],
    shapes: &[PortShape],
    node_labels: &[Option<&Label>],
    paths: &[Vec<Point>],
    edge_labels: &[Option<&Label>],
    fixed_labels: &[Option<RoutedLabel>],
) -> Result<OrdinaryLabels, Error> {
    let mut work = LabelWork::new(Cancellation::None, MAX_WORK)?;
    place(
        Geometry {
            nodes,
            paths,
            shapes: Some(shapes),
        },
        node_labels,
        edge_labels,
        fixed_labels,
        None,
        &mut work,
    )
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(crate) fn place_compound(
    graph: &LayoutGraph,
    nodes: &[Box],
    paths: &[Vec<Point>],
    clusters: &[RoutingCluster],
    cancellation: Cancellation<'_>,
) -> Result<OrdinaryLabels, Error> {
    let mut work = LabelWork::new(cancellation, MAX_WORK)?;
    if graph.edges.iter().any(|edge| edge.from == edge.to) {
        return Err(Error::UnsupportedGraph);
    }
    let node_labels = graph
        .nodes
        .iter()
        .map(|node| node.label.as_ref())
        .collect::<Vec<_>>();
    let edge_labels = graph
        .edges
        .iter()
        .map(|edge| edge.label.as_ref())
        .collect::<Vec<_>>();
    let shapes: Vec<PortShape> = graph.nodes.iter().map(|node| node.shape.into()).collect();
    place(
        Geometry {
            nodes,
            paths,
            shapes: Some(&shapes),
        },
        &node_labels,
        &edge_labels,
        &vec![None; paths.len()],
        Some(Topology { graph, clusters }),
        &mut work,
    )
}

#[cfg(any(test, feature = "oracle-probes"))]
#[derive(Clone, Copy)]
struct Topology<'a> {
    graph: &'a LayoutGraph,
    clusters: &'a [RoutingCluster],
}

#[cfg(any(test, feature = "oracle-probes"))]
#[derive(Clone, Copy)]
struct Geometry<'a> {
    nodes: &'a [Box],
    paths: &'a [Vec<Point>],
    shapes: Option<&'a [PortShape]>,
}

#[cfg(any(test, feature = "oracle-probes"))]
impl Geometry<'_> {
    fn validate(self, work: &mut LabelWork<'_>) -> Result<(), Error> {
        let mut remaining_points = MAX_POSITIONED_ROUTE_POINTS;
        for path in self.paths {
            work.add(1)?;
            remaining_points = remaining_points
                .checked_sub(path.len())
                .ok_or(Error::WorkLimit)?;
        }
        for &body in self.nodes {
            work.add(1)?;
            if !body.valid() {
                return Err(Error::InvalidGraph);
            }
        }
        for path in self.paths {
            work.add(1)?;
            if path.len() < 2 {
                return Err(Error::InvalidGraph);
            }
            for point in path {
                work.add(1)?;
                if !point.x.is_finite() || !point.y.is_finite() {
                    return Err(Error::InvalidGraph);
                }
            }
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
fn place(
    geometry: Geometry<'_>,
    node_labels: &[Option<&Label>],
    edge_labels: &[Option<&Label>],
    fixed_labels: &[Option<RoutedLabel>],
    topology: Option<Topology<'_>>,
    work: &mut LabelWork<'_>,
) -> Result<OrdinaryLabels, Error> {
    let Geometry {
        nodes,
        paths,
        shapes,
    } = geometry;
    if nodes.len() != node_labels.len()
        || shapes.is_some_and(|shapes| shapes.len() != nodes.len())
        || paths.len() != edge_labels.len()
        || paths.len() != fixed_labels.len()
    {
        return Err(Error::InvalidGraph);
    }
    geometry.validate(work)?;
    for label in node_labels.iter().chain(edge_labels).flatten() {
        work.add(1)?;
        if !valid_size(label.width, label.height) {
            return Err(Error::InvalidGraph);
        }
    }
    for label in fixed_labels.iter().flatten() {
        work.add(1)?;
        if !valid_size(label.width, label.height) || !(0.0..=1.0).contains(&label.percentage) {
            return Err(Error::InvalidGraph);
        }
    }
    work.finish()?;
    let groups = topology.map_or([].as_slice(), |topology| topology.clusters);
    let membership = crate::compound::cluster_membership(nodes.len(), groups)?;
    let graph = topology.map(|topology| topology.graph);
    let mut edge_boxes = Vec::with_capacity(paths.len());
    for (label, path) in fixed_labels.iter().zip(paths) {
        let body = label
            .map(|label| reserved_label_box(label, path, work))
            .transpose()?;
        edge_boxes.push(body);
    }
    let reserved = edge_boxes.iter().flatten().copied().collect::<Vec<_>>();
    let node_captions =
        node_captions::place(nodes, node_labels, paths, &reserved, work, graph, shapes)?;
    let node_boxes = node_captions
        .iter()
        .map(|label| label.map(|label| label.area))
        .collect();
    let node_label_outside = node_captions
        .iter()
        .map(|label| label.is_some_and(node_captions::NodeCaption::outside))
        .collect();
    let mut result = OrdinaryLabels {
        node_boxes,
        node_label_outside,
        node_captions,
        edge_labels: fixed_labels.to_vec(),
        edge_boxes,
    };
    let order = placement_order(paths, edge_labels, fixed_labels, work)?;
    if order.is_empty() {
        work.finish()?;
        return Ok(result);
    }
    let outside_captions = (!groups.is_empty()).then(|| {
        result
            .node_boxes
            .iter()
            .zip(&result.node_label_outside)
            .map(|(&bounds, &outside)| bounds.filter(|_| outside))
            .collect::<Vec<_>>()
    });
    let clusters = outside_captions
        .as_ref()
        .map(|captions| ClusterCaptions::new(groups, &membership, nodes, captions));
    let placement = Placement {
        paths,
        edge_labels,
        previous: None,
        order,
        topology: graph,
        clusters,
        others: nodes
            .iter()
            .enumerate()
            .map(|(index, &body)| NodeObstacle {
                body,
                is_container: graph.is_some_and(|graph| !graph.nodes[index].children.is_empty()),
            })
            .collect(),
        shared: guarded_shared_obstacles(paths, || work.add(1))?,
        obstacles: result
            .edge_boxes
            .iter()
            .chain(&result.node_boxes)
            .flatten()
            .copied()
            .collect(),
        candidates: Vec::new(),
    };
    placement.commit(&mut result.edge_labels, &mut result.edge_boxes, work)?;
    Ok(result)
}

#[cfg(any(test, feature = "oracle-probes"))]
fn reserved_label_box(
    label: RoutedLabel,
    path: &[Point],
    work: &mut LabelWork<'_>,
) -> Result<Box, Error> {
    for _ in 0..2 {
        work.add(path.len())?;
    }
    let point = label
        .top_left(path, LAYOUT_STROKE_WIDTH)
        .ok_or(Error::InvalidGraph)?;
    work.finish()?;
    let rect = Box {
        x: point.x,
        y: point.y,
        width: label.width,
        height: label.height,
    };
    rect.valid().then_some(rect).ok_or(Error::InvalidGraph)
}

#[cfg(any(test, feature = "oracle-probes"))]
fn valid_size(width: f64, height: f64) -> bool {
    width.is_finite() && height.is_finite() && width >= 0.0 && height >= 0.0
}

#[cfg(any(test, feature = "oracle-probes"))]
fn placement_order(
    paths: &[Vec<Point>],
    labels: &[Option<&Label>],
    fixed: &[Option<RoutedLabel>],
    work: &mut LabelWork<'_>,
) -> Result<Vec<usize>, Error> {
    let selected = labels
        .iter()
        .zip(fixed)
        .enumerate()
        .filter_map(|(edge, (label, fixed))| (label.is_some() && fixed.is_none()).then_some(edge));
    order_selected(paths, selected, work)
}

#[cfg(any(test, feature = "oracle-probes"))]
fn order_selected(
    paths: &[Vec<Point>],
    selected: impl IntoIterator<Item = usize>,
    work: &mut LabelWork<'_>,
) -> Result<Vec<usize>, Error> {
    let mut order = Vec::new();
    for edge in selected {
        let path = &paths[edge];
        work.add(1)?;
        let length = guarded_route_length(path, || work.add(1))?;
        if !length.is_finite() || length == 0.0 {
            return Err(Error::InvalidGraph);
        }
        order.push((edge, path.len() == 2, length));
    }
    sort_checked(
        &mut order,
        |left, right| {
            left.1
                .cmp(&right.1)
                .then_with(|| left.2.total_cmp(&right.2))
                .is_lt()
        },
        || work.add(1),
    )?;
    work.finish()?;
    Ok(order.into_iter().map(|item| item.0).collect())
}

#[cfg(any(test, feature = "oracle-probes"))]
struct Placement<'a> {
    paths: &'a [Vec<Point>],
    edge_labels: &'a [Option<&'a Label>],
    previous: Option<&'a [Option<EdgeCaptionLocation>]>,
    order: Vec<usize>,
    topology: Option<&'a LayoutGraph>,
    clusters: Option<ClusterCaptions<'a>>,
    others: Vec<NodeObstacle>,
    shared: Vec<Box>,
    obstacles: Vec<Box>,
    candidates: Vec<LabelCandidate>,
}

#[cfg(any(test, feature = "oracle-probes"))]
impl Placement<'_> {
    fn obstacles_for(
        &self,
        graph: &LayoutGraph,
        route: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<(Vec<NodeObstacle>, Vec<NodeObstacle>), Error> {
        let edge = &graph.edges[route];
        let mut ancestors = Vec::new();
        let mut others = Vec::new();
        for (index, &body) in self.others.iter().enumerate() {
            work.add(1)?;
            let from = is_descendant_of(graph, edge.from, index, work)?;
            let to = is_descendant_of(graph, edge.to, index, work)?;
            let ancestor = index != edge.from && index != edge.to && (from || to);
            if ancestor {
                ancestors.push(body);
            } else {
                others.push(body);
            }
        }
        Ok((ancestors, others))
    }

    fn search(
        &self,
        index: usize,
        labels: &[Box],
        repair_conflicts: Option<u32>,
        work: &mut LabelWork<'_>,
    ) -> Result<LabelSelection, Error> {
        let route = self.order[index];
        let measured = self.edge_labels[route].ok_or(Error::InvalidGraph)?;
        for _ in self.paths {
            work.add(1)?;
        }
        let previous = self.previous.and_then(|locations| locations[route]);
        let obstacles;
        let (ancestors, others) = if let Some(graph) = self.topology {
            obstacles = self.obstacles_for(graph, route, work)?;
            (obstacles.0.as_slice(), obstacles.1.as_slice())
        } else {
            ([].as_slice(), self.others.as_slice())
        };
        let cluster = self
            .topology
            .zip(self.clusters.as_ref())
            .map(|(graph, clusters)| {
                clusters.for_route(
                    graph,
                    self.paths,
                    route,
                    !previous.is_some_and(|label| unlocked(label.anchor)),
                    work,
                )
            })
            .transpose()?
            .flatten();
        select_with_budget(
            Scenario {
                route,
                routes: super::LabelRoutes::Projected(self.paths),
                hint: previous.map(|label| label.anchor),
                percentage: previous.map_or(0.0, |label| label.percentage),
                width: measured.width,
                height: measured.height,
                ancestors,
                others,
                labels,
                shared: &self.shared,
                repair_conflicts,
                cluster: cluster.as_ref(),
            },
            work,
        )
    }

    fn commit(
        mut self,
        edge_labels: &mut [Option<RoutedLabel>],
        edge_boxes: &mut [Option<Box>],
        work: &mut LabelWork<'_>,
    ) -> Result<(), Error> {
        let (fixed, collisions) = self.greedy(work)?;
        if !collisions.is_empty() {
            work.restrict_repair();
            self.repair(fixed, collisions, work)?;
        }
        work.finish()?;
        for (edge, candidate) in self.order.into_iter().zip(self.candidates) {
            edge_labels[edge] = Some(RoutedLabel {
                anchor: candidate.anchor,
                percentage: candidate.percentage,
                width: candidate.body.width,
                height: candidate.body.height,
            });
            edge_boxes[edge] = Some(candidate.body);
        }
        Ok(())
    }

    fn greedy(&mut self, work: &mut LabelWork<'_>) -> Result<(usize, Vec<usize>), Error> {
        let fixed = self.obstacles.len();
        let mut collisions = Vec::new();
        for index in 0..self.order.len() {
            work.add(1)?;
            let candidate = self.search(index, &self.obstacles, None, work)?.best;
            self.candidates.push(candidate);
            self.obstacles.push(candidate.body);
            if candidate.conflicts != 0 {
                collisions.push(index);
            }
        }
        Ok((fixed, collisions))
    }

    fn repair(
        &mut self,
        fixed: usize,
        collisions: Vec<usize>,
        work: &mut LabelWork<'_>,
    ) -> Result<(), Error> {
        for index in collisions {
            match self.resolve(index, fixed, work) {
                Err(Error::WorkLimit) => break,
                result => result?,
            }
        }
        Ok(())
    }

    fn alternatives(
        &self,
        index: usize,
        partner: Option<usize>,
        conflicts: u32,
        fixed: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<LabelSelection, Error> {
        work.add(self.obstacles.len())?;
        let mut labels = Vec::new();
        let mut positions = Vec::new();
        for (position, &body) in self.obstacles.iter().enumerate() {
            if position != fixed + index && Some(position) != partner.map(|i| fixed + i) {
                labels.push(body);
                positions.push(position);
            }
        }
        let mut selection = self.search(index, &labels, Some(conflicts), work)?;
        for candidate in &mut selection.choices {
            candidate.blocker = candidate.blocker.map(|blocked| positions[blocked]);
        }
        Ok(selection)
    }

    fn resolve(
        &mut self,
        index: usize,
        fixed: usize,
        work: &mut LabelWork<'_>,
    ) -> Result<(), Error> {
        let selection = self.alternatives(index, None, 1, fixed, work)?;
        if selection.best.conflicts == 0 {
            self.update(index, fixed, selection.best);
            return Ok(());
        }
        if selection.choices.is_empty() {
            return Ok(());
        }
        let mut blocked = HashMap::<usize, Vec<LabelCandidate>>::new();
        for choice in selection.choices {
            if let Some(blocker) = choice.blocker {
                blocked.entry(blocker).or_default().push(choice);
            }
        }
        for partner in (0..self.order.len()).rev() {
            work.add(1)?;
            let Some(options) = blocked.get(&(fixed + partner)) else {
                continue;
            };
            let other = self.alternatives(partner, Some(index), 0, fixed, work)?;
            if let Some((next, previous)) = best_clear_pair(options, &other.choices, work)? {
                self.update(index, fixed, next);
                self.update(partner, fixed, previous);
                break;
            }
        }
        Ok(())
    }

    fn update(&mut self, index: usize, fixed: usize, candidate: LabelCandidate) {
        self.candidates[index] = candidate;
        self.obstacles[fixed + index] = candidate.body;
    }
}

#[cfg(test)]
mod tests;
