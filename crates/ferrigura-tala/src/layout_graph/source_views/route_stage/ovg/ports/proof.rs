// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::{D2ShapeKind, SourceOvg, SourceOvgBuild, SourceRouteGuard};
use crate::fast_hash::FastHashMap;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::route_stage::ovg::OvgBuildLimits;
use crate::limits::Cancellation;
use crate::{Error, Point};

#[derive(Deserialize)]
pub struct SourceOvgPortsScenario {
    graph: TreePreprocessInput,
    inside: Vec<usize>,
    shapes: Vec<(usize, String, usize)>,
    node_limit: u64,
    work_limit: u64,
    #[serde(default)]
    intersection_limit: Option<u64>,
    #[serde(default)]
    invisible: Vec<usize>,
    #[serde(default)]
    edge_fill: bool,
    #[serde(default)]
    boundary: bool,
    merge: Option<MergeInventory>,
}

#[derive(Deserialize)]
struct MergeInventory {
    inside: Vec<usize>,
    points: Vec<Point>,
}

#[derive(Serialize)]
struct VertexRecord([String; 2], Vec<(i64, u8, bool)>);

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    points: Vec<VertexRecord>,
    ports: Vec<(i64, Vec<usize>)>,
    work: [u64; 4],
}

/// Observes metered source OVG shape ports and canonical vertex ownership.
/// # Errors
/// Returns an error for malformed diagnostic inputs.
pub fn source_ovg_ports_checkpoints(
    cases: Vec<SourceOvgPortsScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceOvgPortsScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    for (slot, kind, columns) in input.shapes {
        let state = arena.node_state.get_mut(slot).ok_or(Error::InvalidGraph)?;
        state.source_shape = Some(D2ShapeKind::from_type_name(&kind).ok_or(Error::InvalidGraph)?);
        state.table_columns = columns;
    }
    for slot in input.invisible {
        let state = arena.node_state.get_mut(slot).ok_or(Error::InvalidGraph)?;
        state.invisible = true;
    }
    let mut ovg = SourceOvg::new(input.inside);
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX)?;
    let limits = OvgBuildLimits::default();
    let mut work = SourceOvgBuild::new(
        Cancellation::None,
        OvgBuildLimits {
            nodes: input.node_limit,
            work: input.work_limit,
            candidates: input.intersection_limit.unwrap_or(limits.candidates),
            ..limits
        },
        &stage,
    )?;
    let root = arena.root();
    let result = (|| {
        ovg.add_ports(&arena, root, &mut work, &mut stage)?;
        let mut merged = None;
        if let Some(merge) = input.merge {
            let mut other = SourceOvg::new(merge.inside);
            other.add_ports(&arena, root, &mut work, &mut stage)?;
            for point in merge.points {
                other.add_point(point, &mut work, &mut stage)?;
            }
            ovg.merge_ports(&arena, &other, &mut work, &mut stage)?;
            merged = Some(other);
        }
        if input.intersection_limit.is_some() {
            ovg.add_intersections(&arena, root, &mut work, &mut stage)?;
        }
        if let Some(other) = merged {
            ovg.merge_non_ports(&other, &mut work, &mut stage)?;
        }
        if input.edge_fill {
            ovg.add_edge_nodes(&arena, root, &FastHashMap::default(), &mut work, &mut stage)?;
        }
        if input.boundary {
            let corners = ovg.bounds(&arena, &mut work, &mut stage)?;
            ovg.add_boundary_layers(&arena, root, corners, &mut work, &mut stage)?;
            ovg.add_corners(&arena, root, corners, &mut work, &mut stage)?;
        }
        Ok(())
    })();
    let status = match result {
        Ok(()) => "ok",
        Err(Error::WorkLimit) => "limit",
        Err(error) => return Err(error),
    };
    let id = |slot| {
        arena
            .ordered_graph
            .nodes
            .get(slot)
            .map(|node: &crate::layout_graph::LayoutNode| node.id)
            .ok_or(Error::InvalidGraph)
    };
    let mut ports = ovg
        .ports
        .into_iter()
        .map(|(node, ports)| Ok((id(node)?, ports)))
        .collect::<Result<Vec<_>, Error>>()?;
    ports.sort_unstable_by_key(|record| record.0);
    let points = ovg
        .vertices
        .into_iter()
        .map(|vertex| {
            let mut owners = vertex
                .owners
                .into_iter()
                .map(|owner| Ok((id(owner.node)?, owner.sides, owner.center)))
                .collect::<Result<Vec<_>, Error>>()?;
            owners.sort_unstable_by_key(|owner| owner.0);
            Ok(VertexRecord(
                [vertex.point.x, vertex.point.y].map(|v| format!("{:016x}", v.to_bits())),
                owners,
            ))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Ok(Observation {
        status,
        points,
        ports,
        work: work.usage(),
    })
}
