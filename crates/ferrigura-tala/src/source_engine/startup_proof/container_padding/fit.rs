// SPDX-License-Identifier: MPL-2.0
// Live-Go checkpoint for measured graph fitting after Prepare.

use serde::{Deserialize, Serialize};

use super::ContainerPaddingScenario;
use crate::layout_graph::bounds::bounding_box_values;
use crate::layout_graph::{
    Arrangement,
    source_views::{ClusterId, ClusterView, GraphArena, SequenceId, SequenceView, ViewId},
};
use crate::source_engine::preprocess;
use crate::{Error, Point};

/// Prepared authored graph, current placements, and the packed contents view.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FitGraphScenario {
    fixture: ContainerPaddingScenario,
    frame: usize,
    contents: Vec<usize>,
    positions: Vec<Option<Point>>,
    loop_offsets: Vec<Option<[f64; 4]>>,
    padding: Option<[f64; 4]>,
    nested_group: Option<NestedGroup>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NestedGroup {
    kind: GroupKind,
    members: Vec<usize>,
    padding: f64,
    fixed_size: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum GroupKind {
    Row,
    Column,
    Sequence,
}

impl NestedGroup {
    fn install(self, arena: &mut GraphArena, view: ViewId, vessel: usize) -> Result<(), Error> {
        if self
            .members
            .iter()
            .any(|&slot| slot == vessel || slot >= arena.node_state.len())
        {
            return Err(Error::InvalidGraph);
        }
        match self.kind {
            GroupKind::Row | GroupKind::Column => {
                let cluster = ClusterId(arena.cluster_records.len());
                for &node in &self.members {
                    arena.node_state[node].cluster = Some(cluster);
                }
                arena.node_state[vessel].is_cluster_vessel = true;
                arena.cluster_records.push(ClusterView {
                    vessel: Some(vessel),
                    nodes: self.members.into(),
                    arrangement: Some(match self.kind {
                        GroupKind::Row => Arrangement::Row,
                        _ => Arrangement::Column,
                    }),
                    padding: self.padding,
                    fixed_size: self.fixed_size,
                    ..ClusterView::default()
                });
                arena.clusters_mut(view).insert(vessel, cluster);
            }
            GroupKind::Sequence => {
                let sequence = SequenceId(arena.sequence_records.len());
                for &node in &self.members {
                    arena.node_state[node].sequence = Some(sequence);
                }
                arena.sequence_records.push(SequenceView {
                    vessel: Some(vessel),
                    nodes: self.members.into(),
                    owner: Some(view),
                    ..SequenceView::default()
                });
                arena.sequences_mut(view).insert(vessel, sequence);
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FitGraphObservation {
    failed: bool,
    bounds: Option<[String; 4]>,
    regular_bounds: Option<[String; 4]>,
    dimensions: [String; 2],
    frame_position: Option<[String; 2]>,
    inside: Option<[String; 2]>,
    nested_failed: bool,
    nested_positions: Vec<Option<[String; 2]>>,
    nested_dimensions: Option<Vec<[String; 2]>>,
}

impl FitGraphScenario {
    fn run(self) -> Result<FitGraphObservation, Error> {
        let (mut arena, _) = self.fixture.into_measured()?;
        let source = arena.root();
        let count = arena.node_state.len();
        if self.frame >= count
            || self.contents.iter().any(|&slot| slot >= count)
            || self.positions.len() != count
            || self.loop_offsets.len() != count
        {
            return Err(Error::InvalidGraph);
        }
        for (state, position) in arena.node_state.iter_mut().zip(self.positions) {
            state.top_left = position;
        }
        preprocess::apply_to_view(&mut arena, source)?;
        for (state, loop_offsets) in arena.node_state.iter_mut().zip(self.loop_offsets) {
            state.loop_offsets = loop_offsets;
        }
        let contents = arena.new_view();
        arena.copy_entities_from(contents, source);
        arena.view_mut(contents).nodes = self.contents;
        let padding = self
            .padding
            .unwrap_or_else(|| arena.container_padding(source, Some(self.frame), false));
        let nodes = &arena.view(contents).nodes;
        let regular_bounds = bounding_box_values(nodes, |slot| arena.bounds_node(slot))
            .ok()
            .map(|(min, max)| [min.x, min.y, max.x, max.y].map(bits));
        let fit_bounds = arena.frame_fit_bounds(self.frame, nodes).ok();
        let bounds = fit_bounds.map(|[min, max]| [min.x, min.y, max.x, max.y].map(bits));
        let failed = arena.fit_to_graph(self.frame, contents, padding).is_err();
        let frame = &arena.ordered_graph.nodes[self.frame];
        let dimensions = [frame.width, frame.height];
        let origin = arena.node_state[self.frame].top_left;
        let inside = origin
            .zip(fit_bounds)
            .filter(|_| !failed)
            .map(|(origin, [min, max])| {
                arena.source_shape_kind(self.frame).inside_placement(
                    origin,
                    dimensions,
                    [max.x - min.x, max.y - min.y],
                    padding,
                )
            });
        arena.view_mut(contents).nodes = vec![self.frame];
        let grouped = self.nested_group.is_some();
        if let Some(group) = self.nested_group {
            group.install(&mut arena, contents, self.frame)?;
        }
        let nested_failed = arena.sync_nested_geometry(contents).is_err();
        let point_bits = |point: Point| [point.x, point.y].map(bits);
        Ok(FitGraphObservation {
            failed,
            bounds,
            regular_bounds,
            dimensions: dimensions.map(bits),
            frame_position: origin.map(point_bits),
            inside: inside.map(point_bits),
            nested_failed,
            nested_positions: arena
                .node_state
                .iter()
                .map(|state| state.top_left.map(point_bits))
                .collect(),
            nested_dimensions: grouped.then(|| {
                arena
                    .ordered_graph
                    .nodes
                    .iter()
                    .map(|node| [node.width, node.height].map(bits))
                    .collect()
            }),
        })
    }
}

fn bits(value: f64) -> String {
    let bits = if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        value.to_bits()
    };
    format!("{bits:016x}")
}

/// Captures the fitted body and its source bounds at the packed-view boundary.
/// # Errors
/// Rejects invalid fixture node references or incompatible measured fields.
pub fn fit_graph_checkpoints(input: Vec<FitGraphScenario>) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(FitGraphScenario::run)
        .collect::<Result<Vec<_>, _>>()
}
