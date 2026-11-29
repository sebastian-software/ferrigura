// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/grouping/clusters.go.

use std::collections::HashSet;

use super::super::{
    Shape,
    leaf_clusters::{Arrangement, NODE_GAP},
    source_views::{
        ClusterView, GraphArena, SnapshotError, ViewId,
        cluster_discovery::{ClusterDiscovery, adjacent, charge_sort, guarded_ancestor, step},
    },
};
use crate::Error;
use crate::go_rand::GoRand;
use crate::limits::{Cancellation, WorkError, WorkGuard};

#[derive(Debug)]
enum StageError {
    Snapshot(SnapshotError),
    Mutation(Error),
}

impl From<SnapshotError> for StageError {
    fn from(error: SnapshotError) -> Self {
        Self::Snapshot(error)
    }
}

/// Executes AddClusters with the source engine's shared request guard.
/// The caller supplies the current top/right/bottom/left container padding.
pub(crate) fn add_clusters(
    arena: &mut GraphArena,
    view: ViewId,
    seed: i64,
    random: &mut GoRand,
    cancellation: Cancellation<'_>,
    work: &mut WorkGuard<'_>,
    padding: impl Fn(&GraphArena, ViewId, usize) -> [f64; 4],
) -> Result<(), Error> {
    arena
        .validate_source_view(view, cancellation, "AddClusters")
        .map_err(|error| error.into_layout_error())?;
    let order = arena.container_rdfs_order(view, None, || step(work))?;
    arena
        .topology_transaction(view, work, |arena, work| {
            add_clusters_guarded(arena, view, seed, random, &order, work, &padding)
                .map_err(StageError::Mutation)
        })
        .map_err(|error| match error {
            StageError::Snapshot(error) => error.into_layout_error(),
            StageError::Mutation(error) => error,
        })
}

fn add_clusters_guarded(
    arena: &mut GraphArena,
    view: ViewId,
    seed: i64,
    random: &mut GoRand,
    order: &[usize],
    work: &mut WorkGuard<'_>,
    padding: &impl Fn(&GraphArena, ViewId, usize) -> [f64; 4],
) -> Result<(), Error> {
    arena.clusters_mut(view).clear();
    let mut stage = Clustering {
        view,
        index: ClusterDiscovery::build(arena, view, order, work)?,
        reserved: reserve_ids(arena, view, work)?,
    };
    for container in order.iter().copied().map(Some).chain(std::iter::once(None)) {
        step(work)?;
        let mut local = GoRand::new(seed);
        let children = arena
            .containers(view)
            .get(&container)
            .cloned()
            .unwrap_or_default();
        for &node in &children {
            step(work)?;
            let Some((members, sequence)) = stage.select(arena, node, &children, work)? else {
                continue;
            };
            let mut fixed_size = false;
            for &member in &members {
                step(work)?;
                if arena.ordered_graph.nodes[member].shape == Shape::Circle {
                    fixed_size = true;
                    break;
                }
            }
            charge_kernel(members.len(), work)?;
            let average = average_size(arena, &members);
            let arrangement = if sequence || average[0] < average[1] {
                Arrangement::Row
            } else if average[0] > average[1] || local.float64() > 0.5 {
                Arrangement::Column
            } else {
                Arrangement::Row
            };
            let cluster = ClusterView {
                nodes: members,
                fixed_size,
                container,
                ..ClusterView::default()
            };
            if !stage.accept(arena, &cluster, arrangement, random, work)? {
                let flip = match arrangement {
                    Arrangement::Row => Arrangement::Column,
                    Arrangement::Column => Arrangement::Row,
                };
                stage.accept(arena, &cluster, flip, random, work)?;
            }
        }
        if let Some(container) = container {
            stage.refresh_estimate(arena, container, padding(arena, view, container), work)?;
        }
    }
    work.finish().map_err(WorkError::into_layout_error)
}

struct Clustering {
    view: ViewId,
    index: ClusterDiscovery,
    reserved: HashSet<i64>,
}

impl Clustering {
    fn select(
        &self,
        arena: &GraphArena,
        node: usize,
        children: &[usize],
        work: &mut WorkGuard<'_>,
    ) -> Result<Option<(Vec<usize>, bool)>, Error> {
        let info = self.index.infos.get(&node).ok_or(Error::InvalidGraph)?;
        if info.no_clustering || arena.node_state[node].cluster.is_some() {
            return Ok(None);
        }
        for &edge in &arena.ordered_graph.nodes[node].incident_edges {
            step(work)?;
            let connected = adjacent(&arena.ordered_graph.edges[edge], node);
            if arena.node_state[connected].is_cluster_vessel {
                return Ok(None);
            }
        }
        if info.to_table_column {
            return Ok(None);
        }
        let mut members = vec![node];
        let mut sequence = false;
        for &sibling in children {
            step(work)?;
            if sibling == node
                || arena.ordered_graph.nodes[sibling].shape != arena.ordered_graph.nodes[node].shape
                || arena.node_state[sibling].is_sequence_step
                    != arena.node_state[node].is_sequence_step
            {
                continue;
            }
            let other = self.index.infos.get(&sibling).ok_or(Error::InvalidGraph)?;
            if other.no_clustering
                || other.to_table_column
                || arena.node_state[sibling].cluster.is_some()
            {
                continue;
            }
            if 4.0 * other.estimated_width < info.estimated_width
                || 4.0 * info.estimated_width < other.estimated_width
                || 4.0 * other.estimated_height < info.estimated_height
                || 4.0 * info.estimated_height < other.estimated_height
            {
                continue;
            }
            if info.neighbors.is_empty() || info.neighbors.len() != other.neighbors.len() {
                continue;
            }
            let mut match_neighbors = true;
            for neighbor in &info.neighbors {
                step(work)?;
                sequence |= neighbor.is_some_and(|slot| arena.node_state[slot].sequence.is_some());
                if !other.neighbor_set.contains(neighbor) {
                    match_neighbors = false;
                    break;
                }
            }
            if match_neighbors && info.signature.matches(&other.signature) {
                members.push(sibling);
            }
        }
        Ok((members.len() > 1).then_some((members, sequence)))
    }

    fn accept(
        &mut self,
        arena: &mut GraphArena,
        candidate: &ClusterView,
        arrangement: Arrangement,
        random: &mut GoRand,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        for &node in &candidate.nodes {
            step(work)?;
            for &edge in &arena.ordered_graph.nodes[node].incident_edges {
                step(work)?;
                let parent = adjacent(&arena.ordered_graph.edges[edge], node);
                if guarded_ancestor(arena, node, parent, work)? {
                    return Ok(false);
                }
            }
        }
        let mut id = i64::try_from(random.int63()).map_err(|_| Error::InvalidGraph)?;
        loop {
            step(work)?;
            if !self.reserved.contains(&id) {
                break;
            }
            id = if id == i64::MAX { 0 } else { id + 1 };
        }
        let edges = self.index.incident_edges(&candidate.nodes, work)?;
        charge_kernel(candidate.nodes.len(), work)?;
        let cluster = arena.install_cluster(
            self.view,
            id,
            ClusterView {
                nodes: candidate.nodes.clone(),
                arrangement: Some(arrangement),
                desired_arrangement: Some(arrangement),
                container: candidate.container,
                fixed_size: candidate.fixed_size,
                padding: cluster_padding(arena, &candidate.nodes, arrangement),
                ..ClusterView::default()
            },
        )?;
        step(work)?;
        arena.abduct_cluster_edges(cluster, &edges, work)?;
        let record = &arena.cluster_records[cluster.0];
        let vessel = record.vessel.ok_or(Error::InvalidGraph)?;
        self.index
            .refresh_after_abduction(arena, self.view, vessel, &edges, work)?;
        self.reserved.insert(id);
        for &node in &record.nodes {
            step(work)?;
            self.reserved.insert(arena.ordered_graph.nodes[node].id);
        }
        Ok(true)
    }

    fn refresh_estimate(
        &mut self,
        arena: &GraphArena,
        container: usize,
        [top, right, bottom, left]: [f64; 4],
        work: &mut WorkGuard<'_>,
    ) -> Result<(), Error> {
        let mut children_width = 0.0;
        let mut children_height = 0.0;
        for &child in arena
            .containers(self.view)
            .get(&Some(container))
            .into_iter()
            .flatten()
        {
            step(work)?;
            let body = &arena.ordered_graph.nodes[child];
            let (width, height) = self
                .index
                .infos
                .get(&child)
                .map_or((body.width, body.height), |info| {
                    (info.estimated_width, info.estimated_height)
                });
            children_width += width;
            children_height += height;
        }
        let info = self
            .index
            .infos
            .get_mut(&container)
            .ok_or(Error::InvalidGraph)?;
        let body = &arena.ordered_graph.nodes[container];
        info.estimated_width = body.width.max(children_width + left + right);
        info.estimated_height = body.height.max(children_height + top + bottom);
        work.finish().map_err(WorkError::into_layout_error)
    }
}

fn reserve_ids(
    arena: &GraphArena,
    view: ViewId,
    work: &mut WorkGuard<'_>,
) -> Result<HashSet<i64>, Error> {
    let mut ids = HashSet::new();
    let node_id = |slot: usize| arena.ordered_graph.nodes[slot].id;
    for &node in &arena.view(view).nodes {
        step(work)?;
        ids.insert(node_id(node));
    }
    let mut sequences: Vec<_> = arena.sequences(view).iter().collect();
    sequences.sort_unstable_by_key(|&(&slot, _)| node_id(slot));
    for (&vessel, &sequence) in sequences {
        step(work)?;
        ids.insert(node_id(vessel));
        for &member in &arena.sequence_records[sequence.0].nodes {
            step(work)?;
            ids.insert(node_id(member));
        }
    }
    let mut forest: Vec<_> = arena.trees(view).iter().collect();
    forest.sort_unstable_by_key(|&(&sentinel, _)| sentinel.map_or(0, node_id));
    let mut seen = HashSet::new();
    for (&sentinel, roots) in forest {
        step(work)?;
        if let Some(node) = sentinel {
            ids.insert(node_id(node));
        }
        let mut pending = roots.clone();
        while let Some(tree) = pending.pop() {
            step(work)?;
            if seen.insert(tree) {
                let record = &arena.tree_records[tree.0];
                ids.insert(node_id(record.node));
                pending.extend(record.children.iter().copied());
            }
        }
    }
    Ok(ids)
}

fn charge_kernel(count: usize, work: &mut WorkGuard<'_>) -> Result<(), Error> {
    for _ in 0..count {
        for _ in 0..count {
            step(work)?;
        }
    }
    charge_sort(count, work)?;
    work.finish().map_err(WorkError::into_layout_error)
}

fn average_size(arena: &GraphArena, nodes: &[usize]) -> [f64; 2] {
    let mut totals = [0.0; 2];
    for &node in nodes {
        let body = &arena.ordered_graph.nodes[node];
        totals[0] += body.width;
        totals[1] += body.height;
    }
    let count = f64::from(u32::try_from(nodes.len()).expect("source graph node bound"));
    totals.map(|total| (total / count).round())
}

fn cluster_padding(arena: &GraphArena, nodes: &[usize], arrangement: Arrangement) -> f64 {
    let axis = match arrangement {
        Arrangement::Row => 0,
        Arrangement::Column => 1,
    };
    let minimum = NODE_GAP.max(average_size(arena, nodes)[axis].ceil() * 0.1);
    let mut has_icon = false;
    let mut max_label = 0.0_f64;
    for &node in nodes {
        let body = &arena.ordered_graph.nodes[node];
        has_icon |= body.packing_decoration.icon_position.is_some();
        if let Some(label) = &body.label {
            max_label = max_label.max([label.width, label.height][axis]);
        }
    }
    if has_icon {
        minimum.max(10.0 + max_label)
    } else {
        minimum
    }
    .round()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Edge, Graph, Node, Point, layout_graph::LayoutGraph};

    fn graph() -> GraphArena {
        fixture(
            &[[0.0, 100.0], [80.0, 80.0], [80.0, 120.0]],
            &[[0, 1], [0, 2]],
        )
    }

    fn fixture(positions: &[[f64; 2]], edges: &[[usize; 2]]) -> GraphArena {
        let input = Graph {
            direction: None,
            nodes: (0..positions.len())
                .map(|slot| Node {
                    id: slot.to_string(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".into(),
                    width: 5.0,
                    height: 5.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: edges
                .iter()
                .enumerate()
                .map(|(slot, [source, target])| Edge {
                    id: slot.to_string(),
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
        let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
        for (slot, node) in arena.ordered_graph.nodes.iter_mut().enumerate() {
            node.id = i64::try_from(slot + 1).unwrap();
        }
        for (node, &[x, y]) in arena.node_state.iter_mut().zip(positions) {
            node.top_left = Some(Point { x, y });
        }
        arena
    }

    fn run(arena: &mut GraphArena, external_seed: i64) {
        let mut work =
            WorkGuard::new(Cancellation::None, "AddClustersTransactions", 1_000_000_000).unwrap();
        add_clusters(
            arena,
            arena.root(),
            1,
            &mut GoRand::new(external_seed),
            Cancellation::None,
            &mut work,
            |_, _, _| [60.0; 4],
        )
        .unwrap();
    }

    #[test]
    fn guarded_add_clusters_groups_interchangeable_siblings() {
        let mut graph = graph();
        run(&mut graph, 1);
        assert_eq!(graph.clusters(graph.root()).len(), 1);
        let cluster = graph.clusters(graph.root()).values().next().unwrap();
        let members = &graph.cluster_records[cluster.0].nodes;
        assert_eq!(members.len(), 2);
        assert!(members.contains(&1));
        assert!(members.contains(&2));
    }

    #[test]
    fn guarded_add_clusters_reserves_an_ordinary_id() {
        let mut graph = graph();
        let reserved = i64::try_from(GoRand::new(19).int63()).unwrap();
        graph.ordered_graph.nodes[0].id = reserved;
        run(&mut graph, 19);
        assert_eq!(graph.clusters(graph.root()).len(), 1);
        for &vessel in graph.clusters(graph.root()).keys() {
            assert_ne!(graph.ordered_graph.nodes[vessel].id, reserved);
        }
    }

    #[test]
    fn guarded_add_clusters_excludes_assigned_hierarchy_nodes() {
        use crate::layout_graph::source_views::{HierarchyId, HierarchyView};

        let mut graph = graph();
        let levels = (0..graph.node_state.len())
            .map(|slot| (slot, slot))
            .collect();
        graph.hierarchy_records.push(HierarchyView {
            levels,
            level_count: graph.node_state.len(),
        });
        for state in &mut graph.node_state {
            state.hierarchy = Some(HierarchyId(0));
        }
        run(&mut graph, 1);
        assert!(graph.clusters(graph.root()).is_empty());
    }

    #[test]
    fn guarded_add_clusters_keeps_the_external_rng_after_one_vessel_draw() {
        let mut arena = graph();
        let root = arena.root();
        let mut random = GoRand::new(19);
        let mut work =
            WorkGuard::new(Cancellation::None, "AddClustersTransactions", 1_000_000_000).unwrap();
        add_clusters(
            &mut arena,
            root,
            1,
            &mut random,
            Cancellation::None,
            &mut work,
            |_, _, _| [60.0; 4],
        )
        .unwrap();
        let mut reference = GoRand::new(19);
        reference.int63();
        assert_eq!(random.int63(), reference.int63());
    }

    #[test]
    fn cancelled_preflight_retains_the_existing_cluster_identity() {
        use crate::{layout_graph::source_views::ClusterId, limits::CancelReason};

        let mut arena = graph();
        let root = arena.root();
        arena.view_mut(root).nodes.clear();
        arena.view_mut(root).edges.clear();
        arena.containers_mut(root).clear();
        arena.cluster_records.push(ClusterView {
            vessel: Some(0),
            ..ClusterView::default()
        });
        arena.clusters_mut(root).insert(0, ClusterId(0));
        let record = std::ptr::from_ref(&arena.cluster_records[0]);
        let mut work =
            WorkGuard::new(Cancellation::None, "AddClustersTransactions", 1_000_000_000).unwrap();
        let mut random = GoRand::new(1);
        let next_before = random.peek_int63();
        assert!(matches!(
            add_clusters(
                &mut arena,
                root,
                1,
                &mut random,
                Cancellation::Signal(&|| Some(CancelReason::Cancelled)),
                &mut work,
                |_, _, _| [60.0; 4],
            ),
            Err(Error::Cancelled)
        ));
        assert_eq!(arena.clusters(root).get(&0), Some(&ClusterId(0)));
        assert_eq!(std::ptr::from_ref(&arena.cluster_records[0]), record);
        assert_eq!(work.used(), 0);
        assert_eq!(random.peek_int63(), next_before);
    }

    fn late_failure_graph() -> GraphArena {
        let mut graph = fixture(
            &[
                [0.0, 100.0],
                [80.0, 80.0],
                [80.0, 120.0],
                [1000.0, 100.0],
                [1000.0, 100.0],
                [1000.0, 100.0],
            ],
            &[[0, 1], [0, 2], [3, 4], [3, 5]],
        );
        let view = graph.root();
        let active = graph.view_mut(view);
        reserve_slack(&mut active.nodes, 3);
        reserve_slack(&mut active.edges, 3);
        reserve_slack(graph.containers_mut(view).get_mut(&None).unwrap(), 3);
        for node in &mut graph.ordered_graph.nodes {
            reserve_slack(&mut node.incident_edges, 2);
        }
        graph
    }

    fn reserve_slack<T>(list: &mut Vec<T>, slack: usize) {
        *list = std::mem::take(list).into_boxed_slice().into_vec();
        list.reserve_exact(slack);
    }

    fn run_budget(graph: &mut GraphArena, budget: i64, random: &mut GoRand) -> Result<(), Error> {
        let mut work =
            WorkGuard::new(Cancellation::None, "AddClustersTransactions", budget).unwrap();
        add_clusters(
            graph,
            graph.root(),
            1,
            random,
            Cancellation::None,
            &mut work,
            |_, _, _| [60.0; 4],
        )
    }

    fn slice_state(list: &Vec<usize>) -> (Vec<usize>, usize, *const usize) {
        (list.clone(), list.capacity(), list.as_ptr())
    }

    #[test]
    fn aggregate_cluster_budget_failure_restores_the_installed_stage() {
        let succeeds =
            |budget| run_budget(&mut late_failure_graph(), budget, &mut GoRand::new(1)).is_ok();
        let mut high = 1;
        while !succeeds(high) {
            high *= 2;
            assert!(high <= 1_000_000_000, "bounded source transaction");
        }
        let mut low = high / 2;
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            if succeeds(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }

        assert_eq!(high, 244, "pinned Go aggregate work boundary");

        let mut graph = late_failure_graph();
        let root = graph.root();
        let view = graph.view(root);
        let nodes = slice_state(&view.nodes);
        let edges = slice_state(&view.edges);
        let children = slice_state(&graph.containers(root)[&None]);
        let container_table = std::ptr::from_ref(graph.containers(root));
        let cluster_table = std::ptr::from_ref(graph.clusters(root));
        let graph_before = serde_json::to_value(&graph.ordered_graph).unwrap();
        let incidence = |graph: &GraphArena| {
            graph
                .ordered_graph
                .nodes
                .iter()
                .map(|node| slice_state(&node.incident_edges))
                .collect::<Vec<_>>()
        };
        let geometry = |graph: &GraphArena| {
            graph
                .node_state
                .iter()
                .map(|node| {
                    (
                        node.graph,
                        node.top_left,
                        node.cluster,
                        node.is_cluster_vessel,
                    )
                })
                .collect::<Vec<_>>()
        };
        let incident_before = incidence(&graph);
        let geometry_before = geometry(&graph);

        let mut random = GoRand::new(1);
        let initial_rng = random.peek_int63();
        assert!(matches!(
            run_budget(&mut graph, high - 1, &mut random),
            Err(Error::WorkLimit)
        ));
        assert_ne!(random.peek_int63(), initial_rng);
        assert_eq!(random.peek_int63(), 6_129_484_611_666_145_821);
        assert_eq!(slice_state(&graph.view(root).nodes), nodes);
        assert_eq!(slice_state(&graph.view(root).edges), edges);
        assert_eq!(slice_state(&graph.containers(root)[&None]), children);
        assert_eq!(std::ptr::from_ref(graph.containers(root)), container_table);
        assert_eq!(std::ptr::from_ref(graph.clusters(root)), cluster_table);
        assert!(graph.clusters(root).is_empty());
        assert!(graph.cluster_records.is_empty());
        assert_eq!(incidence(&graph), incident_before);
        assert_eq!(geometry(&graph), geometry_before);
        assert_eq!(
            serde_json::to_value(&graph.ordered_graph).unwrap(),
            graph_before
        );
    }
}
