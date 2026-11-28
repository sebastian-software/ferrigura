// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/placementcost/edge_length.go.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use super::node_scorer::ScoringChecks;
use super::{Bounds, IncidentEdge, measured_center};
use crate::sizeless::{FrameAbduction, RelativeBody};
use crate::{Error, NodeGeometry, Point, valid_dimension};

mod symmetry;

#[derive(Deserialize)]
pub struct FrameDescendant {
    pub owner: usize,
    pub parent: i64,
    pub body: RelativeBody,
    pub neighbors: Vec<i64>,
}

#[derive(Clone, Copy)]
pub(super) struct Body {
    frame: usize,
    relative: Option<RelativeBody>,
}

impl Body {
    fn center(self, frames: &[NodeGeometry]) -> Point {
        let frame = &frames[self.frame];
        self.relative.map_or_else(
            || measured_center(frame),
            |body| Point {
                x: frame.x + body.position.x + body.width / 2.0,
                y: frame.y + body.position.y + body.height / 2.0,
            },
        )
    }

    pub(super) fn bounds(self, frames: &[NodeGeometry]) -> Bounds {
        let frame = &frames[self.frame];
        if let Some(body) = self.relative {
            let left = frame.x + body.position.x;
            let top = frame.y + body.position.y;
            Bounds {
                left,
                top,
                right: left + body.width,
                bottom: top + body.height,
            }
        } else {
            Bounds::from(frame)
        }
    }
}

pub(super) struct FrameConnection {
    start: Body,
    end: Body,
    endpoint_ids: [i64; 2],
    obstruction_groups: Vec<Vec<Option<Body>>>,
    abductions_scanned: usize,
    rebound: bool,
}

impl FrameConnection {
    pub(super) fn obstacle_bodies(&self) -> impl Iterator<Item = Body> + '_ {
        self.obstruction_groups.iter().flatten().flatten().copied()
    }

    pub(super) fn endpoint_ids(&self) -> [i64; 2] {
        self.endpoint_ids
    }

    pub(super) fn bounds(&self, positions: &[NodeGeometry]) -> (Bounds, Bounds) {
        (self.start.bounds(positions), self.end.bounds(positions))
    }

    pub(super) fn obstacles<'a>(
        &'a self,
        positions: &'a [NodeGeometry],
        checks: ScoringChecks<'a>,
    ) -> impl Iterator<Item = Result<Bounds, Error>> + 'a {
        self.obstruction_groups
            .iter()
            .enumerate()
            .flat_map(move |(group, rows)| {
                checks.obstacles(group, rows.iter().copied(), move |body| {
                    body.map(|body| body.bounds(positions))
                })
            })
    }

    pub(super) fn abductions_scanned(&self) -> usize {
        self.abductions_scanned
    }

    pub(super) fn rebound(&self) -> bool {
        self.rebound
    }
}

pub(super) struct RemovedConnection {
    slot: usize,
    neighbor: i64,
    connection: FrameConnection,
}

pub(super) struct FrameCosts {
    connections: Vec<Vec<FrameConnection>>,
    frames: Vec<bool>,
    frame_ids: Vec<i64>,
    topology: Topology,
    ancestry: HashMap<i64, Vec<i64>>,
    adjacency: HashMap<i64, Vec<i64>>,
    abductions: Vec<Abduction>,
    restored: bool,
}

struct Abduction {
    current: [i64; 2],
    original: [Option<i64>; 2],
}

impl FrameCosts {
    pub(super) fn travels_with(&self, body: Body, node: usize) -> bool {
        body.frame == node
            || self.restored
                && self.ancestry[&self.frame_ids[body.frame]].contains(&self.frame_ids[node])
    }

    pub(super) fn new(
        adjacency: &[Vec<IncidentEdge>],
        order: &[usize],
        frame_ids: &[i64],
        descendants: &[FrameDescendant],
        abductions: &[FrameAbduction],
    ) -> Result<Self, Error> {
        let mut topology = Topology {
            children: HashMap::new(),
            nodes: HashMap::new(),
        };
        let mut frames = vec![false; frame_ids.len()];
        for &frame in order {
            let id = frame_ids[frame];
            topology.children.entry(None).or_default().push(id);
            if topology
                .nodes
                .insert(
                    id,
                    (
                        None,
                        Body {
                            frame,
                            relative: None,
                        },
                    ),
                )
                .is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }
        for child in descendants {
            let body = child.body;
            if child.owner >= frames.len()
                || !body.position.x.is_finite()
                || !body.position.y.is_finite()
                || !valid_dimension(body.width)
                || !valid_dimension(body.height)
            {
                return Err(Error::InvalidGraph);
            }
            frames[child.owner] = true;
            topology
                .children
                .entry(Some(child.parent))
                .or_default()
                .push(body.id);
            if topology
                .nodes
                .insert(
                    body.id,
                    (
                        Some(child.parent),
                        Body {
                            frame: child.owner,
                            relative: Some(body),
                        },
                    ),
                )
                .is_some()
            {
                return Err(Error::InvalidGraph);
            }
        }
        if topology.nodes.iter().any(|(&id, (parent, b))| {
            parent.is_some() && !topology.valid_owner(id, frame_ids[b.frame])
        }) {
            return Err(Error::InvalidGraph);
        }

        let connections = build_connections(adjacency, frame_ids, &topology, abductions)?;
        let adjacency: HashMap<_, Vec<_>> = adjacency
            .iter()
            .zip(frame_ids)
            .map(|(edges, &id)| {
                (
                    id,
                    edges.iter().map(|edge| frame_ids[edge.neighbor]).collect(),
                )
            })
            .chain(
                descendants
                    .iter()
                    .map(|child| (child.body.id, child.neighbors.clone())),
            )
            .collect();
        if adjacency
            .values()
            .flatten()
            .any(|id| !topology.nodes.contains_key(id))
        {
            return Err(Error::InvalidGraph);
        }
        let ancestry = topology
            .nodes
            .keys()
            .map(|&id| (id, topology.ancestry(id)))
            .collect();
        let abductions = abductions
            .iter()
            .map(|a| Abduction {
                current: [frame_ids[a.from], frame_ids[a.to]],
                original: [
                    a.original_from.map(|body| body.id),
                    a.original_to.map(|body| body.id),
                ],
            })
            .collect();
        Ok(Self {
            connections,
            frames,
            frame_ids: frame_ids.to_vec(),
            topology,
            ancestry,
            adjacency,
            abductions,
            restored: false,
        })
    }

    pub(super) fn positioned(
        adjacency: &[Vec<IncidentEdge>],
        order: &[usize],
        ids: &[i64],
        parents: &[Option<usize>],
    ) -> Result<Self, Error> {
        let mut topology = Topology {
            children: HashMap::new(),
            nodes: HashMap::new(),
        };
        for &frame in order {
            let id = ids[frame];
            let parent = parents[frame].map(|slot| ids[slot]);
            topology.children.entry(parent).or_default().push(id);
            topology.nodes.insert(
                id,
                (
                    parent,
                    Body {
                        frame,
                        relative: None,
                    },
                ),
            );
        }
        let frames = ids
            .iter()
            .map(|id| topology.children.contains_key(&Some(*id)))
            .collect();
        let connections = build_connections(adjacency, ids, &topology, &[])?;
        let adjacency = adjacency
            .iter()
            .zip(ids)
            .map(|(edges, &id)| (id, edges.iter().map(|edge| ids[edge.neighbor]).collect()))
            .collect();
        let ancestry = ids.iter().map(|&id| (id, topology.ancestry(id))).collect();
        Ok(Self {
            connections,
            frames,
            frame_ids: ids.to_vec(),
            topology,
            ancestry,
            adjacency,
            abductions: Vec::new(),
            restored: true,
        })
    }

    pub(super) fn add_positioned_term_reads(&self, frame: usize, reads: &mut Vec<usize>) {
        for edge in &self.connections[frame] {
            reads.extend([edge.start.frame, edge.end.frame]);
        }
        self.add_positioned_symmetry_reads(frame, reads);
    }

    pub(super) fn restored(&self) -> bool {
        self.restored
    }

    pub(super) fn flow_peer(
        &self,
        node: usize,
        slot: usize,
        positions: &[NodeGeometry],
    ) -> Option<(i64, Point)> {
        let edge = self.connection(node, slot);
        let [from, to] = edge.endpoint_ids;
        if from != self.frame_ids[node] || self.parent(node) != self.topology.nodes[&to].0 {
            return None;
        }
        Some((to, edge.end.center(positions)))
    }

    pub(super) fn parent(&self, node: usize) -> Option<i64> {
        self.topology.nodes[&self.frame_ids[node]].0
    }

    pub(super) fn sibling_frames(&self, a: usize, b: usize) -> bool {
        self.contains_frame(a)
            && self.contains_frame(b)
            && self.topology.nodes[&self.frame_ids[a]].0
                == self.topology.nodes[&self.frame_ids[b]].0
    }

    // Hub re-search removes spokes only from the hub's incidence. Its
    // connection bounds and symmetry neighbors must use the same ordered view.
    pub(super) fn remove_connections(
        &mut self,
        node: usize,
        slots: &[usize],
    ) -> Vec<RemovedConnection> {
        let adjacent = self
            .adjacency
            .get_mut(&self.frame_ids[node])
            .expect("frame incidence");
        let connections = &mut self.connections[node];
        slots
            .iter()
            .rev()
            .map(|&slot| RemovedConnection {
                slot,
                neighbor: adjacent.remove(slot),
                connection: connections.remove(slot),
            })
            .collect()
    }

    pub(super) fn restore_connections(&mut self, node: usize, removed: Vec<RemovedConnection>) {
        let adjacent = self
            .adjacency
            .get_mut(&self.frame_ids[node])
            .expect("frame incidence");
        let connections = &mut self.connections[node];
        for RemovedConnection {
            slot,
            neighbor,
            connection,
        } in removed.into_iter().rev()
        {
            adjacent.insert(slot, neighbor);
            connections.insert(slot, connection);
        }
    }

    pub(super) fn connection(&self, node: usize, incident: usize) -> &FrameConnection {
        &self.connections[node][incident]
    }

    pub(super) fn contains_frame(&self, node: usize) -> bool {
        self.frames[node]
    }
}

fn build_connections(
    adjacency: &[Vec<IncidentEdge>],
    frame_ids: &[i64],
    topology: &Topology,
    abductions: &[FrameAbduction],
) -> Result<Vec<Vec<FrameConnection>>, Error> {
    adjacency
        .iter()
        .enumerate()
        .map(|(node, incident)| {
            let mut used = vec![false; abductions.len()];
            incident
                .iter()
                .map(|edge| {
                    let other = edge.neighbor;
                    let [mut start, mut end] = [frame_ids[node], frame_ids[other]];
                    let mut rebound = false;
                    let mut scanned = 0;
                    for (index, (used, abduction)) in used.iter_mut().zip(abductions).enumerate() {
                        scanned = index + 1;
                        if *used {
                            continue;
                        }
                        let (from, to) = if (abduction.from, abduction.to) == (node, other) {
                            (abduction.original_from, abduction.original_to)
                        } else if (abduction.from, abduction.to) == (other, node) {
                            (abduction.original_to, abduction.original_from)
                        } else {
                            continue;
                        };
                        *used = true;
                        rebound = from.is_some() || to.is_some();
                        if let Some(from) = from {
                            start = from.id;
                        }
                        if let Some(to) = to {
                            end = to.id;
                        }
                        break;
                    }
                    Ok(FrameConnection {
                        start: topology.nodes.get(&start).ok_or(Error::InvalidGraph)?.1,
                        end: topology.nodes.get(&end).ok_or(Error::InvalidGraph)?.1,
                        endpoint_ids: [start, end],
                        obstruction_groups: topology.obstruction_groups(start, end),
                        abductions_scanned: scanned,
                        rebound,
                    })
                })
                .collect::<Result<_, Error>>()
        })
        .collect::<Result<_, Error>>()
}

struct Topology {
    children: HashMap<Option<i64>, Vec<i64>>,
    nodes: HashMap<i64, (Option<i64>, Body)>,
}

impl Topology {
    fn valid_owner(&self, id: i64, frame: i64) -> bool {
        let mut seen = HashSet::new();
        let mut parent = Some(id);
        while let Some(node) = parent {
            if node == frame {
                return true;
            }
            if !seen.insert(node) {
                return false;
            }
            parent = self.nodes.get(&node).and_then(|(parent, _)| *parent);
        }
        false
    }

    fn ancestry(&self, id: i64) -> Vec<i64> {
        let mut ancestry = vec![id];
        let mut node = id;
        while let Some(parent) = self.nodes[&node].0 {
            ancestry.push(parent);
            node = parent;
        }
        ancestry
    }

    fn obstruction_groups(&self, a: i64, b: i64) -> Vec<Vec<Option<Body>>> {
        let ancestry = [self.ancestry(a), self.ancestry(b)];
        let shared = ancestry[0]
            .iter()
            .find(|id| ancestry[1].contains(id))
            .copied();
        let mut selected = Vec::new();
        let mut seen = HashSet::new();
        for id in [a, b] {
            let mut parent = self.nodes[&id].0;
            loop {
                if !seen.insert(parent) {
                    break;
                }
                let siblings = self.children.get(&parent).map_or(&[][..], Vec::as_slice);
                selected.push(
                    siblings
                        .iter()
                        .map(|id| {
                            (!ancestry.iter().any(|parents| parents.contains(id)))
                                .then(|| self.nodes[id].1)
                        })
                        .collect(),
                );
                let Some(id) = parent else { break };
                parent = self.nodes[&id].0;
                if parent == shared {
                    break;
                }
            }
        }
        selected
    }
}
