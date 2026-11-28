// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{placement,edge_placement,guard}.go.

use std::collections::HashMap;

use super::{LabelCandidate, LabelSelection, MAX_WORK, NodeObstacle, PADDING, Scenario};
use super::{overlaps, select_with_budget, shared_obstacles, spend};
use crate::layout_graph::{Label, LayoutGraph};
use crate::ovg_seed::PortShape;
use crate::ovg_seed::flat_search::RoutingCluster;
use crate::quality::Box;
use crate::route_output::{LAYOUT_STROKE_WIDTH, RoutedLabel, route_length};
use crate::{Error, Point};

pub(super) mod clusters;
mod node_captions;
use clusters::ClusterCaptions;
#[cfg(test)]
pub(crate) use node_captions::Alignment as CaptionAlignment;
pub(crate) use node_captions::{Position as CaptionPosition, initialized_caption};

const MAX_REPAIR_WORK: u32 = MAX_WORK / 100;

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
    place(
        nodes,
        node_labels,
        paths,
        edge_labels,
        fixed_labels,
        None,
        None,
    )
}

pub(crate) fn place_shaped_ordinary(
    nodes: &[Box],
    shapes: &[PortShape],
    node_labels: &[Option<&Label>],
    paths: &[Vec<Point>],
    edge_labels: &[Option<&Label>],
    fixed_labels: &[Option<RoutedLabel>],
) -> Result<OrdinaryLabels, Error> {
    place(
        nodes,
        node_labels,
        paths,
        edge_labels,
        fixed_labels,
        None,
        Some(shapes),
    )
}

pub(crate) fn place_compound(
    graph: &LayoutGraph,
    nodes: &[Box],
    paths: &[Vec<Point>],
    clusters: &[RoutingCluster],
) -> Result<OrdinaryLabels, Error> {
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
        nodes,
        &node_labels,
        paths,
        &edge_labels,
        &vec![None; paths.len()],
        Some(Topology { graph, clusters }),
        Some(&shapes),
    )
}

#[derive(Clone, Copy)]
struct Topology<'a> {
    graph: &'a LayoutGraph,
    clusters: &'a [RoutingCluster],
}

fn place(
    nodes: &[Box],
    node_labels: &[Option<&Label>],
    paths: &[Vec<Point>],
    edge_labels: &[Option<&Label>],
    fixed_labels: &[Option<RoutedLabel>],
    topology: Option<Topology<'_>>,
    shapes: Option<&[PortShape]>,
) -> Result<OrdinaryLabels, Error> {
    if nodes.len() != node_labels.len()
        || shapes.is_some_and(|shapes| shapes.len() != nodes.len())
        || paths.len() != edge_labels.len()
        || paths.len() != fixed_labels.len()
        || nodes.iter().any(|body| !body.valid())
        || node_labels
            .iter()
            .chain(edge_labels)
            .flatten()
            .any(|label| {
                !label.width.is_finite()
                    || !label.height.is_finite()
                    || label.width < 0.0
                    || label.height < 0.0
            })
        || paths
            .iter()
            .any(|path| path.len() < 2 || path.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()))
    {
        return Err(Error::InvalidGraph);
    }
    let graph = topology.map(|topology| topology.graph);
    let edge_boxes = fixed_labels
        .iter()
        .zip(paths)
        .map(|(label, path)| {
            label.and_then(|label| {
                label.top_left(path, LAYOUT_STROKE_WIDTH).map(|point| Box {
                    x: point.x,
                    y: point.y,
                    width: label.width,
                    height: label.height,
                })
            })
        })
        .collect::<Vec<_>>();
    let mut remaining = MAX_WORK;
    let reserved = edge_boxes.iter().flatten().copied().collect::<Vec<_>>();
    let node_captions = node_captions::place(
        nodes,
        node_labels,
        paths,
        &reserved,
        &mut remaining,
        graph,
        shapes,
    )?;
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
    let order = placement_order(paths, edge_labels, fixed_labels, &mut remaining)?;
    if order.is_empty() {
        return Ok(result);
    }
    let groups = topology.map_or([].as_slice(), |topology| topology.clusters);
    let membership = crate::compound::cluster_membership(nodes.len(), groups)?;
    let clusters = (!groups.is_empty())
        .then(|| ClusterCaptions::new(groups, &membership, nodes, &result.node_captions));
    let mut placement = Placement {
        paths,
        edge_labels,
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
        shared: shared_obstacles(paths)?,
        obstacles: result
            .edge_boxes
            .iter()
            .chain(&result.node_boxes)
            .flatten()
            .copied()
            .collect(),
        candidates: Vec::new(),
    };
    let (fixed, collisions) = placement.greedy(&mut remaining)?;
    let mut repair = remaining.min(MAX_REPAIR_WORK);
    placement.repair(fixed, collisions, &mut repair)?;
    for (edge, candidate) in placement.order.into_iter().zip(placement.candidates) {
        result.edge_labels[edge] = Some(RoutedLabel {
            anchor: candidate.anchor,
            percentage: candidate.percentage,
            width: candidate.body.width,
            height: candidate.body.height,
        });
        result.edge_boxes[edge] = Some(candidate.body);
    }
    Ok(result)
}

fn placement_order(
    paths: &[Vec<Point>],
    labels: &[Option<&Label>],
    fixed: &[Option<RoutedLabel>],
    remaining: &mut u32,
) -> Result<Vec<usize>, Error> {
    let mut order = Vec::new();
    for (edge, path) in paths.iter().enumerate() {
        if labels[edge].is_some() && fixed[edge].is_none() {
            spend(remaining, path.len())?;
            let length = route_length(path);
            if !length.is_finite() || length == 0.0 {
                return Err(Error::InvalidGraph);
            }
            order.push((edge, path.len() == 2, length));
        }
    }
    order.sort_by(|left, right| {
        left.1
            .cmp(&right.1)
            .then_with(|| left.2.total_cmp(&right.2))
    });
    Ok(order.into_iter().map(|item| item.0).collect())
}

struct Placement<'a> {
    paths: &'a [Vec<Point>],
    edge_labels: &'a [Option<&'a Label>],
    order: Vec<usize>,
    topology: Option<&'a LayoutGraph>,
    clusters: Option<ClusterCaptions<'a>>,
    others: Vec<NodeObstacle>,
    shared: Vec<Box>,
    obstacles: Vec<Box>,
    candidates: Vec<LabelCandidate>,
}

impl Placement<'_> {
    fn obstacles_for(
        &self,
        graph: &LayoutGraph,
        route: usize,
        remaining: &mut u32,
    ) -> Result<(Vec<NodeObstacle>, Vec<NodeObstacle>), Error> {
        let edge = &graph.edges[route];
        let mut ancestors = Vec::new();
        let mut others = Vec::new();
        for (index, &body) in self.others.iter().enumerate() {
            spend(remaining, 1)?;
            let ancestor = index != edge.from
                && index != edge.to
                && (graph.is_ancestor_of(index, edge.from) || graph.is_ancestor_of(index, edge.to));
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
        remaining: &mut u32,
    ) -> Result<LabelSelection, Error> {
        let route = self.order[index];
        let measured = self.edge_labels[route].ok_or(Error::InvalidGraph)?;
        let obstacles;
        let (ancestors, others) = if let Some(graph) = self.topology {
            obstacles = self.obstacles_for(graph, route, remaining)?;
            (obstacles.0.as_slice(), obstacles.1.as_slice())
        } else {
            ([].as_slice(), self.others.as_slice())
        };
        let cluster = self
            .topology
            .zip(self.clusters.as_ref())
            .map(|(graph, clusters)| clusters.for_route(graph, self.paths, route, remaining))
            .transpose()?
            .flatten();
        select_with_budget(
            Scenario {
                route,
                routes: self.paths,
                hint: None,
                percentage: 0.0,
                width: measured.width,
                height: measured.height,
                ancestors,
                others,
                labels,
                shared: &self.shared,
                repair_conflicts,
                cluster: cluster.as_ref(),
            },
            remaining,
        )
    }

    fn greedy(&mut self, remaining: &mut u32) -> Result<(usize, Vec<usize>), Error> {
        let fixed = self.obstacles.len();
        let mut collisions = Vec::new();
        for index in 0..self.order.len() {
            spend(remaining, 1)?;
            let candidate = self.search(index, &self.obstacles, None, remaining)?.best;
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
        remaining: &mut u32,
    ) -> Result<(), Error> {
        for index in collisions {
            match self.resolve(index, fixed, remaining) {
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
        remaining: &mut u32,
    ) -> Result<LabelSelection, Error> {
        spend(remaining, self.obstacles.len())?;
        let mut labels = Vec::new();
        let mut positions = Vec::new();
        for (position, &body) in self.obstacles.iter().enumerate() {
            if position != fixed + index && Some(position) != partner.map(|i| fixed + i) {
                labels.push(body);
                positions.push(position);
            }
        }
        let mut selection = self.search(index, &labels, Some(conflicts), remaining)?;
        for candidate in &mut selection.choices {
            candidate.blocker = candidate.blocker.map(|blocked| positions[blocked]);
        }
        Ok(selection)
    }

    fn resolve(&mut self, index: usize, fixed: usize, remaining: &mut u32) -> Result<(), Error> {
        let selection = self.alternatives(index, None, 1, fixed, remaining)?;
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
            spend(remaining, 1)?;
            let Some(options) = blocked.get(&(fixed + partner)) else {
                continue;
            };
            let other = self.alternatives(partner, Some(index), 0, fixed, remaining)?;
            if let Some((next, previous)) = best_clear_pair(options, &other.choices, remaining)? {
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

fn best_clear_pair(
    next: &[LabelCandidate],
    previous: &[LabelCandidate],
    remaining: &mut u32,
) -> Result<Option<(LabelCandidate, LabelCandidate)>, Error> {
    let mut best = None;
    let mut score = f64::INFINITY;
    for &old in previous {
        for &new in next {
            spend(remaining, 1)?;
            if overlaps(old.body, new.body, 0.0) {
                continue;
            }
            let combined = old.score + new.score + f64::from(overlaps(old.body, new.body, PADDING));
            if combined < score {
                score = combined;
                best = Some((new, old));
            }
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests;
