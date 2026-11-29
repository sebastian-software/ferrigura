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
    cases.iter().map(observe).collect::<Result<Vec<_>, _>>()
}

fn scenario_arena(input: &SourceRoutingHierarchyScenario) -> Result<GraphArena, Error> {
    let mut arena: GraphArena = source_fixture(&input.graph)?;
    for levels in &input.levels {
        let hierarchy = HierarchyId(arena.hierarchy_records.len());
        for &(slot, _) in levels {
            let state = arena.node_state.get_mut(slot).ok_or(Error::InvalidGraph)?;
            state.hierarchy = Some(hierarchy);
        }
        let level_count = levels.iter().map(|&(_, level)| level).max().unwrap_or(0) + 1;
        arena.hierarchy_records.push(HierarchyView {
            levels: levels.iter().copied().collect(),
            level_count,
        });
    }
    Ok(arena)
}

fn observe(input: &SourceRoutingHierarchyScenario) -> Result<Observation, Error> {
    let arena = scenario_arena(input)?;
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

#[test]
fn original_hierarchy_scope_keeps_whole_or_local_lanes_by_extent_and_links() {
    use super::RoutingHierarchy;

    #[derive(Deserialize)]
    struct Witness {
        phase: usize,
        whole: Vec<i64>,
        input: SourceRoutingHierarchyScenario,
        expected: serde_json::Value,
    }

    let cases: Vec<Witness> = serde_json::from_str(include_str!("routing-lanes.json")).unwrap();
    assert_eq!(cases.len(), 4);
    for (phase, case) in (1..).zip(cases) {
        assert_eq!(case.phase, phase);
        assert_eq!(
            serde_json::to_value(observe(&case.input).unwrap()).unwrap(),
            case.expected,
            "phase {phase}"
        );
        let arena = scenario_arena(&case.input).unwrap();
        let view = arena.root();
        let mut stage = SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap();
        let mut work = SourceOvgBuild::new(Cancellation::None, Default::default(), &stage).unwrap();
        let membership = arena
            .source_routing_hierarchies(view, &mut work, &mut stage)
            .unwrap();
        let whole: Vec<_> = arena
            .view(view)
            .nodes
            .iter()
            .filter(|slot| {
                matches!(
                    membership.get(slot),
                    Some(RoutingHierarchy::Whole(HierarchyId(0)))
                )
            })
            .map(|&slot| arena.ordered_graph.nodes[slot].id)
            .collect();
        assert_eq!(whole, case.whole, "phase {phase}");
    }
}
