// SPDX-License-Identifier: MPL-2.0
// Ported from D2 TALA b463ea5, internal/proximity/common_uncle.go.

use std::collections::HashMap;
use std::sync::Arc;

use crate::Error;
use crate::layout_graph::{LayoutGraph, tree_preprocess::TreePreprocess};

type Siblings = Arc<[usize]>;

pub(super) fn common_uncle_siblings(
    graph: &LayoutGraph,
    topology: &TreePreprocess,
    work: &mut usize,
) -> Result<Vec<Option<Siblings>>, Error> {
    let mut result = vec![None::<Siblings>; graph.nodes.len()];
    let mut discovery = HashMap::new();
    for slot in topology
        .container_order()
        .into_iter()
        .filter(|&slot| slot != 0)
    {
        let parent = graph.nodes[slot - 1].parent;
        let mut groups = HashMap::<usize, Vec<usize>>::new();
        for &child in &topology.containers[slot] {
            for &edge in &topology.incident[child] {
                *work = work.checked_sub(1).ok_or(Error::WorkLimit)?;
                let edge = &graph.edges[edge];
                let peer = if edge.from == child {
                    edge.to
                } else {
                    edge.from
                };
                if graph.nodes[peer].parent != parent {
                    continue;
                }
                let first_seen = discovery.len();
                discovery.entry(peer).or_insert(first_seen);
                let siblings = groups.entry(peer).or_default();
                if siblings.last() != Some(&child) {
                    siblings.push(child);
                }
            }
        }
        let mut order = groups.into_iter().collect::<Vec<_>>();
        order.sort_unstable_by_key(|(peer, _)| discovery[peer]);
        for (_, siblings) in order {
            if siblings.len() < 2 {
                continue;
            }
            let siblings = Siblings::from(siblings);
            for &member in siblings.iter() {
                if result[member]
                    .as_ref()
                    .is_none_or(|group| group.len() < siblings.len())
                {
                    result[member] = Some(Arc::clone(&siblings));
                }
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edge, Graph, Node};

    fn siblings(parents: &[Option<usize>], edges: &[(usize, usize)]) -> Vec<Vec<usize>> {
        let author = Graph {
            direction: None,
            nodes: parents
                .iter()
                .enumerate()
                .map(|(index, parent)| Node {
                    id: index.to_string(),
                    parent_id: parent.map(|parent| parent.to_string()),
                    direction: None,
                    is_group: parents.contains(&Some(index)),
                    shape: "rect".to_owned(),
                    width: 80.0,
                    height: 60.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: edges
                .iter()
                .enumerate()
                .map(|(index, &(source, target))| Edge {
                    id: index.to_string(),
                    source: source.to_string(),
                    target: target.to_string(),
                    source_arrow: false,
                    target_arrow: false,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
        };
        let graph = LayoutGraph::translate(&author).unwrap();
        let topology = TreePreprocess::from_authored(&graph);
        let mut work = usize::MAX;
        let actual = common_uncle_siblings(&graph, &topology, &mut work).unwrap();
        let mut groups = vec![Vec::new(); graph.nodes.len()];
        for (node, members) in graph.nodes.iter().zip(actual) {
            if let Some(members) = members {
                groups[node.input_index] = members
                    .iter()
                    .map(|&sibling| graph.nodes[sibling].input_index)
                    .collect();
            }
        }
        groups
    }

    #[test]
    fn equal_uncle_groups_keep_the_first_global_discovery() {
        let got = siblings(
            &[None, None, None, None, Some(1), Some(0), Some(0), Some(0)],
            &[(4, 2), (5, 3), (5, 2), (5, 3), (6, 3), (7, 2)],
        );
        assert_eq!(
            got,
            [
                vec![],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![5, 7],
                vec![5, 6],
                vec![5, 7]
            ]
        );
    }

    #[test]
    fn common_uncle_siblings_use_the_largest_group() {
        let got = siblings(
            &[None, Some(0), Some(0), Some(0), None],
            &[(1, 4), (2, 4), (3, 4)],
        );
        assert_eq!(
            got,
            [vec![], vec![1, 2, 3], vec![1, 2, 3], vec![1, 2, 3], vec![]]
        );
    }
}
