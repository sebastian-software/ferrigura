use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::*;
use crate::Graph;
use crate::go_rand::GoRand;

#[derive(Debug, Deserialize)]
pub struct CoreCapture {
    nodes: Vec<CoreNode>,
    edges: Vec<CoreEdge>,
    children: Vec<String>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct CoreNode {
    id: String,
    parent: Option<String>,
    position: Point,
    width: f64,
    height: f64,
    incident: Vec<String>,
    near: Vec<String>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct CoreEdge {
    id: String,
    source: String,
    target: String,
    hint: Option<Anchor>,
    percentage: f64,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct PlacedCapture {
    nodes: Vec<CoreNode>,
    edges: Vec<CoreEdge>,
    children: Vec<String>,
    attachments: Vec<AttachmentCapture>,
    trials: Vec<TrialCapture>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct AttachmentCapture {
    id: String,
    edge: String,
    orientation: Direction,
    hint: Option<Anchor>,
    percentage: f64,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct TrialCapture {
    sentinel: String,
    orientation: Direction,
    distance: f64,
    ratio: f64,
    positions: Vec<(String, Point)>,
}

/// Replays ordinary tree placement at the observed positioned-core boundary.
/// # Errors
/// Returns measured translation, invalid core and ordinary tree placement errors.
pub fn checkpoint(measured: &Graph, seed: i64, core: CoreCapture) -> Result<PlacedCapture, Error> {
    let mut graph = LayoutGraph::translate(measured)?;
    graph.prescale();
    let trees = graph.tree_preprocess()?;
    let mut rng = GoRand::new(seed);
    let mut component = ClusterWorkspace::collapse(&graph, &trees, &[], seed, &mut rng)?;
    core.apply(&graph, &mut component)?;
    let placed = place_ordinary_trees(&graph, &trees, &mut component, None, true)?;
    let edge_hints: HashMap<_, _> = placed
        .attachments
        .iter()
        .map(|placed| (placed.edge, (placed.hint, placed.percentage)))
        .collect();
    let id = |node| component.node(node).id.to_string();
    let edge_id = |edge: usize| graph.edges[edge].id.to_string();
    let nodes = component
        .nodes
        .iter()
        .map(|&endpoint| {
            let node = component.node(endpoint);
            Ok(CoreNode {
                id: id(endpoint),
                parent: node.parent.map(|parent| id(Endpoint::Node(parent))),
                position: node.position.ok_or(Error::InvalidGraph)?,
                width: node.width,
                height: node.height,
                incident: node.incident.iter().copied().map(edge_id).collect(),
                near: Vec::new(),
            })
        })
        .collect::<Result<_, Error>>()?;
    let edges = component
        .edges
        .iter()
        .map(|&edge| {
            let (source, target) = component.endpoints[edge];
            let (hint, percentage) = edge_hints.get(&edge).copied().unwrap_or((None, 0.0));
            CoreEdge {
                id: edge_id(edge),
                source: id(source),
                target: id(target),
                hint,
                percentage,
            }
        })
        .collect();
    let children = component.containers[0].iter().copied().map(id).collect();
    let attachments = placed
        .attachments
        .into_iter()
        .map(|value| AttachmentCapture {
            id: id(Endpoint::Node(value.node)),
            edge: edge_id(value.edge),
            orientation: value.orientation,
            hint: value.hint,
            percentage: value.percentage,
        })
        .collect();
    let trials = placed
        .trials
        .into_iter()
        .map(|trial| {
            let mut positions: Vec<_> = trial
                .members
                .into_iter()
                .map(|(node, point)| (id(Endpoint::Node(node)), point))
                .collect();
            positions.sort_by(|first, second| first.0.cmp(&second.0));
            TrialCapture {
                sentinel: id(Endpoint::Node(trial.sentinel)),
                orientation: trial.orientation,
                distance: trial.distance,
                ratio: trial.ratio,
                positions,
            }
        })
        .collect();
    Ok(PlacedCapture {
        nodes,
        edges,
        children,
        attachments,
        trials,
    })
}

impl CoreCapture {
    fn apply(self, graph: &LayoutGraph, component: &mut ClusterWorkspace) -> Result<(), Error> {
        let slots: HashMap<_, _> = component
            .nodes
            .iter()
            .map(|&slot| (component.node(slot).id.to_string(), slot))
            .collect();
        let edge_slots: HashMap<_, _> = component
            .edges
            .iter()
            .map(|&edge| (graph.edges[edge].id.to_string(), edge))
            .collect();
        let node_slot = |id: &str| slots.get(id).copied().ok_or(Error::InvalidGraph);
        let edge_slot = |id: &str| edge_slots.get(id).copied().ok_or(Error::InvalidGraph);
        if self.nodes.len() != slots.len() || self.edges.len() != edge_slots.len() {
            return Err(Error::InvalidGraph);
        }
        component.nodes.clear();
        for record in self.nodes {
            let slot = node_slot(&record.id)?;
            let node = component.node_mut(slot);
            if record.parent.is_some() || !record.near.is_empty() || !valid_core_body(&record) {
                return Err(Error::UnsupportedGraph);
            }
            let incidence = record
                .incident
                .iter()
                .map(|id| edge_slot(id))
                .collect::<Result<Vec<_>, _>>()?;
            if incidence != node.incident {
                return Err(Error::InvalidGraph);
            }
            node.position = Some(record.position);
            node.width = record.width;
            node.height = record.height;
            component.nodes.push(slot);
        }
        component.edges.clear();
        for record in self.edges {
            let slot = edge_slot(&record.id)?;
            if record.hint.is_some()
                || record.percentage != 0.0
                || component.endpoints[slot]
                    != (node_slot(&record.source)?, node_slot(&record.target)?)
            {
                return Err(Error::InvalidGraph);
            }
            component.edges.push(slot);
        }
        component.containers[0] = self
            .children
            .iter()
            .map(|id| node_slot(id))
            .collect::<Result<_, _>>()?;
        if component
            .nodes
            .iter()
            .copied()
            .collect::<HashSet<_>>()
            .len()
            != slots.len()
            || component
                .edges
                .iter()
                .copied()
                .collect::<HashSet<_>>()
                .len()
                != edge_slots.len()
            || component.containers[0]
                .iter()
                .copied()
                .collect::<HashSet<_>>()
                .len()
                != slots.len()
            || component.containers[0].len() != slots.len()
        {
            return Err(Error::InvalidGraph);
        }
        Ok(())
    }
}

fn valid_core_body(node: &CoreNode) -> bool {
    (Box {
        x: node.position.x,
        y: node.position.y,
        width: node.width,
        height: node.height,
    })
    .valid()
        && node.width > 0.0
        && node.height > 0.0
}
