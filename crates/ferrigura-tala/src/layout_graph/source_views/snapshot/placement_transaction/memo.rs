// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/container_memo.go.

use super::commit::{Batch, ContextPoll, may_interact};
use super::containers::FixedOrigins;
use super::{Box, GraphArena, PlacementTransaction, WorkGuard, charge, finish};
use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::limits::Cancellation;
use crate::{Error, Point};

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;

type Geometry = Option<[u64; 4]>;

#[derive(Default)]
pub(super) struct ContainerMemo {
    wraps: FastHashMap<usize, Wrap>,
    checks: FastHashMap<usize, Check>,
    reference_nodes: Vec<usize>,
    reference_geometry: Vec<Geometry>,
    valid_reference: bool,
    #[cfg(test)]
    hits: [usize; 4],
}

struct Wrap {
    input: Vec<(usize, Geometry)>,
    output: [u64; 4],
}

struct Check {
    geometry: Geometry,
    parent: Geometry,
    children: Vec<Geometry>,
    units: CheckUnits,
}

#[derive(Clone, Copy)]
struct CheckUnits {
    base: i64,
    evaluated: i64,
    edges: i64,
}

impl CheckUnits {
    fn total(self) -> i64 {
        self.base + self.evaluated * self.edges
    }
}

impl ContainerMemo {
    pub(super) fn wrap(&mut self, arena: &mut GraphArena, node: usize) -> Result<(), Error> {
        if !arena.node_state[node].is_container {
            return Ok(());
        }
        let owner = arena.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let children = arena
            .containers(owner)
            .get(&Some(node))
            .map_or(&[][..], Vec::as_slice);
        let input = || {
            std::iter::once(node)
                .chain(children.iter().copied())
                .map(|slot| (slot, geometry(arena, slot)))
        };
        if let Some(previous) = self.wraps.get(&node)
            && previous.input.len() == children.len() + 1
            && previous.input.iter().copied().eq(input())
        {
            #[cfg(test)]
            {
                self.hits[3] += 1;
            }
            let [x, y, width, height] = previous.output.map(f64::from_bits);
            arena.node_state[node].top_left = Some(Point { x, y });
            arena.ordered_graph.nodes[node].width = width;
            arena.ordered_graph.nodes[node].height = height;
            return Ok(());
        }
        let input = input().collect::<Vec<_>>();
        self.wraps.remove(&node);
        arena.wrap_container_children(node)?;
        if let Some(output) = geometry(arena, node)
            && input.iter().all(|(_, body)| body.is_some())
        {
            self.wraps.insert(node, Wrap { input, output });
        }
        Ok(())
    }

    /// A successful check pays in one aggregate Add. A bad container or an
    /// incomplete input leaves the stepped pass to determine the first error.
    pub(super) fn check(
        &mut self,
        transaction: &PlacementTransaction,
        arena: &GraphArena,
        poll: &mut ContextPoll<'_>,
        work: &mut WorkGuard<'_>,
    ) -> Result<bool, Error> {
        let nodes = &arena.view(transaction.view).nodes;
        let reference_usable = self.valid_reference && self.reference_nodes == *nodes;
        let dirty = if reference_usable {
            nodes
                .iter()
                .enumerate()
                .filter_map(|(index, &node)| {
                    (geometry(arena, node) != self.reference_geometry[index]).then_some(index)
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut updated = Vec::new();
        let mut amount = 0;
        let mut origins = FixedOrigins::default();
        let containers = arena.containers(transaction.view);
        for &node in containers.keys().flatten() {
            let body = geometry(arena, node);
            let Some(area) = bounds(body) else { continue };
            let parent = arena
                .owning_container(node)
                .and_then(|slot| geometry(arena, slot));
            let child_slots = containers.get(&Some(node)).map_or(&[][..], Vec::as_slice);
            let children = || {
                child_slots
                    .iter()
                    .copied()
                    .filter(|_| {
                        !transaction.options.ignore_container_escape
                            && arena.node_state[node].is_container
                            && arena.node_state[node].cluster.is_none()
                    })
                    .map(|slot| geometry(arena, slot))
            };
            let units = if let Some(prior) = self.checks.get(&node).filter(|prior| {
                reference_usable
                    && prior.geometry == body
                    && prior.parent == parent
                    && prior.children.iter().copied().eq(children())
            }) {
                if dirty.iter().all(|&index| {
                    outside(area, self.reference_geometry[index])
                        && outside(area, geometry(arena, nodes[index]))
                }) {
                    #[cfg(test)]
                    {
                        self.hits[0] += 1;
                    }
                    amount += prior.units.total();
                    continue;
                }
                let Ok(Some(units)) = rescan(
                    transaction,
                    arena,
                    nodes,
                    node,
                    area,
                    prior.units,
                    &dirty,
                    &self.reference_geometry,
                ) else {
                    return Ok(false);
                };
                #[cfg(test)]
                {
                    self.hits[1] += 1;
                }
                units
            } else {
                #[cfg(test)]
                {
                    self.hits[2] += 1;
                }
                let Ok(Some(units)) =
                    count_check(transaction, arena, nodes, node, area, &mut origins)
                else {
                    return Ok(false);
                };
                units
            };
            amount += units.total();
            updated.push((
                node,
                Check {
                    geometry: body,
                    parent,
                    children: children().collect(),
                    units,
                },
            ));
        }

        charge(work, amount + containers.len() as i64)?;
        poll.skip(containers.len())?;
        finish(work)?;

        self.checks.retain(|&node, _| {
            containers.contains_key(&Some(node)) && geometry(arena, node).is_some()
        });
        self.checks.extend(updated);
        if reference_usable {
            for index in dirty {
                self.reference_geometry[index] = geometry(arena, nodes[index]);
            }
        } else {
            self.reference_nodes.clone_from(nodes);
            self.reference_geometry = nodes.iter().map(|&node| geometry(arena, node)).collect();
        }
        self.valid_reference = true;
        Ok(true)
    }
}

fn count_check(
    transaction: &PlacementTransaction,
    arena: &GraphArena,
    nodes: &[usize],
    node: usize,
    area: Box,
    origins: &mut FixedOrigins,
) -> Result<Option<CheckUnits>, Error> {
    let mut work = counting_guard();
    let mut batch = Batch::new(&mut work);
    if transaction.bad_structure(arena, node, area, origins.get(arena, node), &mut batch)? {
        return Ok(None);
    }
    let mut base = batch.units;
    if arena.node_state[node].cluster.is_some() {
        return Ok(Some(CheckUnits {
            base,
            evaluated: 0,
            edges: 0,
        }));
    }
    let (mut exceptions, listed) = transaction.container_exceptions(arena, node, &mut work)?;
    transaction.extend_existing_near(node, &mut exceptions);
    base += work.used() + listed as i64 + nodes.len() as i64;
    let edges = arena.ordered_graph.nodes[node].incident_edges.len() as i64;
    let mut evaluated = 0;
    for &other in nodes {
        if let Some(bounds) = evaluated_bounds(arena, node, area, other, &exceptions)? {
            if bad_pair(arena, node, area, other, bounds, edges)? {
                return Ok(None);
            }
            evaluated += 1;
        }
    }
    Ok(Some(CheckUnits {
        base,
        evaluated,
        edges,
    }))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The changed entries and previous positioned bits are paired with the current container check."
)]
fn rescan(
    transaction: &PlacementTransaction,
    arena: &GraphArena,
    nodes: &[usize],
    node: usize,
    area: Box,
    mut units: CheckUnits,
    dirty: &[usize],
    previous: &[Geometry],
) -> Result<Option<CheckUnits>, Error> {
    if arena.node_state[node].cluster.is_some()
        || units.edges != arena.ordered_graph.nodes[node].incident_edges.len() as i64
    {
        return Err(Error::InvalidGraph);
    }
    let (mut exceptions, _) =
        transaction.container_exceptions(arena, node, &mut counting_guard())?;
    transaction.extend_existing_near(node, &mut exceptions);
    for &index in dirty {
        let other = nodes[index];
        if other == node || exceptions.contains(&other) {
            continue;
        }
        if !outside(area, previous[index]) {
            units.evaluated -= 1;
        }
        if let Some(bounds) = evaluated_bounds(arena, node, area, other, &exceptions)? {
            if bad_pair(arena, node, area, other, bounds, units.edges)? {
                return Ok(None);
            }
            units.evaluated += 1;
        }
    }
    Ok(Some(units))
}

fn evaluated_bounds(
    arena: &GraphArena,
    node: usize,
    area: Box,
    other: usize,
    exceptions: &FastHashSet<usize>,
) -> Result<Option<Box>, Error> {
    if other == node || exceptions.contains(&other) {
        return Ok(None);
    }
    Ok(arena
        .node_box(other)?
        .filter(|&bounds| may_interact(area, bounds)))
}

fn bad_pair(
    arena: &GraphArena,
    node: usize,
    area: Box,
    other: usize,
    bounds: Box,
    edges: i64,
) -> Result<bool, Error> {
    let mut units = 0;
    let gap = arena.node_gap_counted(
        node,
        other,
        Point {
            x: area.x,
            y: area.y,
        },
        &mut units,
    )? as f64;
    if units != edges {
        return Err(Error::InvalidGraph);
    }
    Ok(area.x < bounds.right() + gap
        && area.right() + gap > bounds.x
        && area.y < bounds.bottom() + gap
        && area.bottom() + gap > bounds.y)
}

fn counting_guard() -> WorkGuard<'static> {
    WorkGuard::new(Cancellation::None, "ContainerMemoUnits", i64::MAX).expect("unlimited counter")
}

fn geometry(arena: &GraphArena, node: usize) -> Geometry {
    let position = arena.node_state[node].top_left?;
    let body = &arena.ordered_graph.nodes[node];
    Some([position.x, position.y, body.width, body.height].map(f64::to_bits))
}

fn bounds(geometry: Geometry) -> Option<Box> {
    let [x, y, width, height] = geometry?.map(f64::from_bits);
    Some(Box {
        x,
        y,
        width,
        height,
    })
}

fn outside(area: Box, other: Geometry) -> bool {
    bounds(other).is_none_or(|other| !may_interact(area, other))
}

#[cfg(test)]
mod tests {
    use super::super::PlacementTransactionOptions;
    use super::*;
    use crate::layout_graph::source_views::{PlacementCandidate, tests::arena};

    fn framed_arena() -> GraphArena {
        let mut arena = arena(8, &[[0, 6], [3, 7], [1, 2]]);
        let view = arena.root();
        for (node, [x, y]) in [
            [0.0, 0.0],
            [70.0, 70.0],
            [260.0, 70.0],
            [1000.0, 0.0],
            [1070.0, 70.0],
            [1260.0, 70.0],
            [410.0, 250.0],
            [1500.0, 550.0],
        ]
        .into_iter()
        .enumerate()
        {
            arena.node_state[node].top_left = Some(Point { x, y });
        }
        arena.containers_mut(view).insert(None, vec![0, 3, 6, 7]);
        for (container, children) in [(0, [1, 2]), (3, [4, 5])] {
            arena.node_state[container].is_container = true;
            arena
                .containers_mut(view)
                .insert(Some(container), children.to_vec());
            for child in children {
                arena.ordered_graph.nodes[child].parent = Some(container);
            }
            arena.wrap_container_children(container).unwrap();
        }
        arena
    }

    #[test]
    fn source_container_memo_wrap_retains_entries_when_storage_grows() {
        for preset in [0, 1, 3] {
            let mut arena = arena(15, &[]);
            let root = arena.root();
            let frames = [0, 3, 6, 9, 12];
            arena.containers_mut(root).insert(None, frames.to_vec());
            for (column, frame) in frames.into_iter().enumerate() {
                let x = f64::from(u32::try_from(column * 1000).unwrap());
                arena.node_state[frame].top_left = Some(Point { x, y: 0.0 });
                arena.node_state[frame].is_container = true;
                let children = vec![frame + 1, frame + 2];
                arena
                    .containers_mut(root)
                    .insert(Some(frame), children.clone());
                arena.ordered_graph.nodes[frame]
                    .children
                    .clone_from(&children);
                for (index, child) in children.into_iter().enumerate() {
                    let offset = f64::from(u32::try_from(60 * index + 20).unwrap());
                    arena.node_state[child].top_left = Some(Point {
                        x: x + offset,
                        y: 40.0,
                    });
                    let body = &mut arena.ordered_graph.nodes[child];
                    body.width = 40.0;
                    body.height = 30.0;
                    body.parent = Some(frame);
                }
            }

            let mut memo = ContainerMemo {
                wraps: FastHashMap::with_capacity_and_hasher(preset, FastBuildHasher),
                ..ContainerMemo::default()
            };
            for index in 0..preset {
                memo.wraps.insert(
                    1000 + index,
                    Wrap {
                        input: Vec::new(),
                        output: [0; 4],
                    },
                );
            }
            let initial_capacity = memo.wraps.capacity();
            for (index, frame) in frames.into_iter().enumerate() {
                let prior = geometry(&arena, frame).unwrap();
                arena.wrap_container_children(frame).unwrap();
                let expected = geometry(&arena, frame).unwrap();
                let [x, y, width, height] = prior.map(f64::from_bits);
                let restore = |arena: &mut GraphArena| {
                    arena.node_state[frame].top_left = Some(Point { x, y });
                    arena.ordered_graph.nodes[frame].width = width;
                    arena.ordered_graph.nodes[frame].height = height;
                };
                restore(&mut arena);

                memo.wrap(&mut arena, frame).unwrap();
                assert_eq!(geometry(&arena, frame), Some(expected));
                let entry = &memo.wraps[&frame];
                assert_eq!(entry.input.len(), 3);
                assert_eq!(entry.input[0], (frame, Some(prior)));
                assert_eq!(memo.wraps.len(), preset + index + 1);
                let had_hits = memo.hits[3];
                restore(&mut arena);
                memo.wrap(&mut arena, frame).unwrap();
                assert_eq!(memo.hits[3], had_hits + 1);
                assert_eq!(geometry(&arena, frame), Some(expected));
                let [x, y, w, h] = expected;
                println!(
                    "FERRIGURA_MEMO_WRAP {preset} {index} {} {} {} {x:016x} {y:016x} {w:016x} {h:016x}",
                    arena.ordered_graph.nodes[frame].id,
                    memo.wraps.len(),
                    memo.hits[3],
                );
            }
            assert!(memo.wraps.capacity() > initial_capacity);
        }
    }

    #[test]
    fn stable_container_transactions_match_legacy_geometry_and_work() {
        compare_profiles(
            (true, Cancellation::Signal(&|| None)),
            (false, Cancellation::Signal(&|| None)),
            true,
        );
    }

    #[test]
    fn stable_signal_and_done_less_transactions_match() {
        compare_profiles(
            (true, Cancellation::Signal(&|| None)),
            (true, Cancellation::None),
            false,
        );
    }

    #[test]
    fn accepted_and_rejected_work_ignore_container_map_order() {
        for stable_structure in [false, true] {
            let mut expected = None;
            for _ in 0..12 {
                let mut arena = framed_arena();
                let view = arena.root();
                let cancellation = Cancellation::Signal(&|| None);
                let acquire =
                    || WorkGuard::new(cancellation, "Transaction", 1_000_000_000).unwrap();
                let mut transaction = arena
                    .begin_placement_transaction(
                        view,
                        PlacementTransactionOptions {
                            affect_containers: true,
                            stable_structure,
                            ..Default::default()
                        },
                        &mut acquire(),
                    )
                    .unwrap();
                let observed = [(6, [9.0, 13.0]), (6, [-200.0, -180.0]), (7, [0.0, 0.0])].map(
                    |(slot, [x, y])| {
                        let mut work = acquire();
                        let result = transaction
                            .commit(&mut arena, cancellation, &mut work, |arena, _| {
                                arena.move_node_with_children(slot, Point { x, y })?;
                                Ok(PlacementCandidate::Accepted)
                            })
                            .unwrap();
                        let units = work.used();
                        if result == PlacementCandidate::Accepted {
                            transaction.update_state(&mut arena, &mut work).unwrap();
                        }
                        (result, units)
                    },
                );
                assert!(
                    observed
                        .iter()
                        .any(|&(result, _)| result == PlacementCandidate::Accepted)
                );
                assert!(
                    observed
                        .iter()
                        .any(|&(result, _)| result == PlacementCandidate::Rejected)
                );
                assert_eq!(expected.get_or_insert(observed), &observed);
            }
        }
    }

    fn compare_profiles(
        first: (bool, Cancellation<'_>),
        second: (bool, Cancellation<'_>),
        compare_cache_hits: bool,
    ) {
        let setup = |(stable_structure, cancellation)| {
            let arena = framed_arena();
            let mut work = WorkGuard::new(cancellation, "Transaction", 1_000_000_000).unwrap();
            let transaction = arena
                .begin_placement_transaction(
                    arena.root(),
                    PlacementTransactionOptions {
                        affect_containers: true,
                        stable_structure,
                        ..Default::default()
                    },
                    &mut work,
                )
                .unwrap();
            (arena, transaction, cancellation)
        };
        let mut first = setup(first);
        let mut second = setup(second);
        let mut counts = [0; 2];
        for (slot, [x, y], refresh) in [
            (6, [0.0, 0.0], false),
            (6, [9.0, 13.0], true),
            (7, [20.0, 20.0], false),
            (1, [-5.0, -2.0], true),
            (6, [-200.0, -180.0], false),
            (7, [0.0, 0.0], true),
            (4, [3.0, 5.0], false),
        ] {
            let trial = |(arena, transaction, cancellation): &mut (
                GraphArena,
                PlacementTransaction,
                Cancellation<'_>,
            )| {
                let mut work = WorkGuard::new(*cancellation, "Transaction", 1_000_000_000).unwrap();
                let result = transaction
                    .commit(arena, *cancellation, &mut work, |arena, _| {
                        arena.move_node_with_children(slot, Point { x, y })?;
                        Ok(PlacementCandidate::Accepted)
                    })
                    .unwrap();
                let units = work.used();
                if result == PlacementCandidate::Accepted {
                    if refresh {
                        transaction.update_state(arena, &mut work).unwrap();
                    } else {
                        transaction.rollback(arena);
                    }
                }
                let positioned = (0..arena.node_state.len())
                    .map(|node| geometry(arena, node))
                    .collect::<Vec<_>>();
                (
                    result,
                    (result == PlacementCandidate::Accepted).then_some(units),
                    positioned,
                )
            };
            let observation = trial(&mut first);
            assert_eq!(observation, trial(&mut second));
            counts[usize::from(observation.0 == PlacementCandidate::Accepted)] += 1;
        }
        assert!(counts.iter().all(|&count| count > 0));
        let hits = first.1.memo.unwrap().hits;
        assert!(hits.iter().all(|&count| count > 0), "{hits:?}");
        if compare_cache_hits {
            assert!(second.1.memo.is_none());
        } else {
            let done_less = second.1.memo.unwrap().hits;
            assert_eq!(done_less[..3], [0, 0, 0]);
            assert!(done_less[3] > 0);
        }
    }
}
