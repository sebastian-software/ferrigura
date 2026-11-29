// SPDX-License-Identifier: MPL-2.0

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{GraphArena, HierarchyId, SourceOvgBuild, SourceRouteGuard};
use crate::Error;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::layout_graph::source_views::HierarchyView;
use crate::limits::Cancellation;

#[derive(Deserialize)]
pub struct SourceRoutingHierarchyScenario {
    graph: TreePreprocessInput,
    levels: Vec<Vec<(usize, usize)>>,
}

#[derive(Serialize)]
struct Observation {
    groups: Vec<Vec<[i64; 2]>>,
    orthogonal: Vec<i64>,
    work: u64,
}

/// Observes ranked membership at the source OVG builder boundary.
/// # Errors
/// Returns an invalid fixture or work limit error.
pub fn source_routing_hierarchy_checkpoints(
    cases: Vec<SourceRoutingHierarchyScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceRoutingHierarchyScenario) -> Result<Observation, Error> {
    let mut arena: GraphArena = source_fixture(&input.graph)?;
    for levels in input.levels {
        let hierarchy = HierarchyId(arena.hierarchy_records.len());
        for &(slot, _) in &levels {
            let state = arena.node_state.get_mut(slot).ok_or(Error::InvalidGraph)?;
            state.hierarchy = Some(hierarchy);
        }
        let level_count = levels.iter().map(|&(_, level)| level).max().unwrap_or(0) + 1;
        arena.hierarchy_records.push(HierarchyView {
            levels: levels.into_iter().collect(),
            level_count,
        });
    }
    let root = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX)?;
    let mut work = SourceOvgBuild::new(Cancellation::None, Default::default(), &stage)?;
    let membership = arena.source_routing_hierarchies(root, &mut work, &mut stage)?;
    work.flush(&mut stage)?;
    let mut groups = Vec::new();
    let mut orthogonal = Vec::new();
    let mut seen = HashSet::new();
    for &slot in &arena.view(root).nodes {
        if let Some(group) = membership.get(&slot) {
            if seen.insert(*group) {
                let mut levels: Vec<_> = group
                    .levels(&arena, root)
                    .into_iter()
                    .map(|(node, level)| {
                        Ok([
                            arena.ordered_graph.nodes[node].id,
                            i64::try_from(level).map_err(|_| Error::InvalidGraph)?,
                        ])
                    })
                    .collect::<Result<_, Error>>()?;
                levels.sort_unstable();
                groups.push(levels);
            }
        } else {
            orthogonal.push(arena.ordered_graph.nodes[slot].id);
        }
    }
    Ok(Observation {
        groups,
        orthogonal,
        work: stage.used(),
    })
}
