// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::go_rand::GoRand;
use crate::layout_graph::Arrangement;
use crate::layout_graph::source_sequences::{add_sequences, sequence_defining_edges};
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::{
    ClusterId, ClusterView, HerdAssignment, HerdId, SequenceId, SequenceView, SourceEdgeAbduction,
};
use crate::limits::Cancellation;

#[derive(Deserialize)]
pub struct CleanupGroupsScenario {
    graph: TreePreprocessInput,
    groups: Vec<Group>,
    herds: Vec<usize>,
}

#[derive(Deserialize)]
pub struct SequenceDefiningEdgesScenario {
    graph: TreePreprocessInput,
    step_slots: Vec<usize>,
    seed: i64,
    change_result_order: bool,
}

/// Runs source sequence discovery and Cleanup before validating omitted transitions.
/// # Errors
/// Returns an error for malformed diagnostic graphs and sequence stages.
pub fn sequence_defining_edges_checkpoints(
    cases: Vec<SequenceDefiningEdgesScenario>,
) -> Result<Vec<Vec<i64>>, Error> {
    cases.into_iter().map(observe_defining_edges).collect()
}

fn observe_defining_edges(input: SequenceDefiningEdgesScenario) -> Result<Vec<i64>, Error> {
    let fixture = || {
        let mut arena = source_fixture(&input.graph)?;
        for &slot in &input.step_slots {
            arena
                .node_state
                .get_mut(slot)
                .ok_or(Error::InvalidGraph)?
                .is_sequence_step = true;
        }
        Ok::<_, Error>(arena)
    };
    let original = fixture()?;
    let mut result = fixture()?;
    let root = result.root();
    let mut rng = GoRand::new(input.seed);
    add_sequences(&mut result, root, &mut rng, Cancellation::None)?;
    result.cleanup_source_groups(root)?;
    if input.change_result_order {
        let &sequence = result
            .sequences(root)
            .values()
            .next()
            .ok_or(Error::InvalidGraph)?;
        result.sequence_records[sequence.0].nodes.reverse();
    }
    let mut edges: Vec<_> = sequence_defining_edges(&original, &result, Cancellation::None)?
        .into_iter()
        .collect();
    edges.sort_unstable();
    Ok(edges)
}

#[derive(Deserialize)]
struct Group {
    vessel: usize,
    container: Option<usize>,
    members: Vec<usize>,
    abductions: Vec<Abduction>,
    kind: GroupKind,
    padding: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum GroupKind {
    Row,
    Column,
    Sequence,
}

#[derive(Deserialize)]
struct Abduction {
    edge: usize,
    from: Option<usize>,
    to: Option<usize>,
}

#[derive(Serialize)]
struct Node {
    parent: Option<i64>,
    owner: bool,
    position: Option<[String; 2]>,
    incident: Vec<i64>,
    nears: Vec<i64>,
    herd: bool,
    cluster: Option<i64>,
    sequence: Option<i64>,
    vessel: bool,
}

#[derive(Serialize)]
struct Observation {
    order: Vec<i64>,
    containers: Vec<(Option<i64>, Vec<i64>)>,
    edges: Vec<[i64; 3]>,
    nodes: Vec<Node>,
    clusters: Vec<i64>,
    sequences: Vec<i64>,
}

/// Observes source group cleanup on positioned raw graph fixtures.
/// # Errors
/// Returns an error for invalid diagnostic graphs or group geometry.
pub fn cleanup_groups_checkpoints(
    cases: Vec<CleanupGroupsScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: CleanupGroupsScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let root = arena.root();
    let count = arena.node_state.len();
    for node in input.herds {
        let state = arena.node_state.get_mut(node).ok_or(Error::InvalidGraph)?;
        state.herd = Some(HerdId(arena.herd_records.len()));
        arena.herd_records.push(HerdAssignment::default());
    }
    for group in input.groups {
        if group.vessel >= count
            || group.container.is_some_and(|node| node >= count)
            || group.members.iter().any(|&node| node >= count)
        {
            return Err(Error::InvalidGraph);
        }
        let abductions = group
            .abductions
            .into_iter()
            .map(|abduction| {
                let edge = arena
                    .ordered_graph
                    .edges
                    .get(abduction.edge)
                    .ok_or(Error::InvalidGraph)?;
                if [abduction.from, abduction.to]
                    .into_iter()
                    .flatten()
                    .any(|node| node >= count)
                {
                    return Err(Error::InvalidGraph);
                }
                Ok(SourceEdgeAbduction {
                    identity: SourceEdgeAbduction::new_identity(),
                    edge: abduction.edge,
                    original_from: abduction.from,
                    original_to: abduction.to,
                    current_from: Some(edge.from),
                    current_to: Some(edge.to),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let vessel = Some(group.vessel);
        let owner = Some(root);
        match group.kind {
            GroupKind::Sequence => {
                let id = SequenceId(arena.sequence_records.len());
                for &node in &group.members {
                    arena.node_state[node].sequence = Some(id);
                }
                arena.sequence_records.push(SequenceView {
                    vessel,
                    owner,
                    nodes: group.members.into(),
                    container: group.container,
                    abductions: abductions.into(),
                });
                arena.sequences_mut(root).insert(group.vessel, id);
            }
            GroupKind::Row | GroupKind::Column => {
                let id = ClusterId(arena.cluster_records.len());
                for &node in &group.members {
                    arena.node_state[node].cluster = Some(id);
                }
                let arrangement = match group.kind {
                    GroupKind::Row => Arrangement::Row,
                    _ => Arrangement::Column,
                };
                arena.cluster_records.push(ClusterView {
                    vessel,
                    owner,
                    nodes: group.members.into(),
                    container: group.container,
                    abductions: abductions.into(),
                    arrangement: Some(arrangement),
                    padding: group.padding,
                    ..Default::default()
                });
                arena.node_state[group.vessel].is_cluster_vessel = true;
                arena.clusters_mut(root).insert(group.vessel, id);
            }
        }
    }
    arena.cleanup_source_groups(root)?;
    let id = |node: usize| arena.ordered_graph.nodes[node].id;
    let edge_id = |edge: usize| arena.ordered_graph.edges[edge].id;
    let mut containers: Vec<_> = arena
        .containers(root)
        .iter()
        .map(|(&parent, members)| (parent.map(id), members.iter().copied().map(id).collect()))
        .collect();
    containers.sort_unstable_by_key(|(parent, _)| *parent);
    let nodes = arena
        .node_state
        .iter()
        .enumerate()
        .map(|(slot, state)| {
            let body = &arena.ordered_graph.nodes[slot];
            let mut nears: Vec<_> = state.nears.iter().copied().map(id).collect();
            nears.sort_unstable();
            Node {
                parent: body.parent.map(id),
                owner: state.graph == Some(root),
                position: state
                    .top_left
                    .map(|point| [point.x, point.y].map(|v| format!("{:016x}", v.to_bits()))),
                incident: body.incident_edges.iter().copied().map(edge_id).collect(),
                nears,
                herd: state.herd.is_some(),
                vessel: state.is_cluster_vessel,
                cluster: state
                    .cluster
                    .and_then(|record| arena.cluster_records[record.0].vessel)
                    .map(id),
                sequence: state
                    .sequence
                    .and_then(|record| arena.sequence_records[record.0].vessel)
                    .map(id),
            }
        })
        .collect();
    let mut clusters: Vec<_> = arena.clusters(root).keys().copied().map(id).collect();
    let mut sequences: Vec<_> = arena.sequences(root).keys().copied().map(id).collect();
    clusters.sort_unstable();
    sequences.sort_unstable();
    Ok(Observation {
        order: arena.view(root).nodes.iter().copied().map(id).collect(),
        containers,
        edges: arena
            .view(root)
            .edges
            .iter()
            .map(|&slot| {
                let edge = &arena.ordered_graph.edges[slot];
                [edge.id, id(edge.from), id(edge.to)]
            })
            .collect(),
        nodes,
        clusters,
        sequences,
    })
}
