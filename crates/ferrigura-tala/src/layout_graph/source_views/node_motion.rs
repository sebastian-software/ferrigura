// SPDX-License-Identifier: MPL-2.0
// Source: pinned D2 TALA b463ea5, internal/layoutgraph/node.go.

use super::GraphArena;
use crate::{Error, Point};

impl GraphArena {
    /// Moves the body and each distinct descendant resolved through its owner.
    /// The owner view supplies authored containers and hidden vessel members.
    pub(crate) fn move_node_with_children(
        &mut self,
        node: usize,
        delta: Point,
    ) -> Result<(), Error> {
        self.move_node_with_children_by(node, delta, |arena, slot, delta| {
            arena
                .translate_node_position(slot, delta)
                .expect("checked position");
        })
    }

    /// The source translates the live point, including any other node that
    /// shares that point. Ordinary graph nodes each own their point.
    pub(super) fn translate_node_position(
        &mut self,
        node: usize,
        delta: Point,
    ) -> Result<(), Error> {
        let state = &mut self.node_state[node];
        let alias = state.position_alias();
        let position = state.top_left.as_mut().ok_or(Error::InvalidGraph)?;
        position.x += delta.x;
        position.y += delta.y;
        let moved = *position;
        if let Some(alias) = alias {
            self.publish_shared_position(alias, moved);
        }
        Ok(())
    }

    pub(super) fn publish_shared_position(&mut self, alias: usize, point: Point) {
        for state in &mut self.node_state {
            if state.position_alias() == Some(alias) {
                state.top_left = Some(point);
            }
        }
    }

    pub(super) fn move_node_with_children_by(
        &mut self,
        node: usize,
        delta: Point,
        mut translate: impl FnMut(&mut Self, usize, Point),
    ) -> Result<(), Error> {
        if delta.x == 0.0 && delta.y == 0.0 {
            return Ok(());
        }
        let owner = self.node_state[node].graph.ok_or(Error::InvalidGraph)?;
        let descendants = self.all_descendants(owner, Some(node), true);
        let affected = std::iter::once(node).chain(descendants.iter().copied());
        if affected
            .clone()
            .any(|slot| self.node_state[slot].top_left.is_none())
        {
            return Err(Error::InvalidGraph);
        }
        for slot in affected {
            translate(self, slot, delta);
        }
        Ok(())
    }

    /// Uses the same subtract-then-translate calculation as the Go movement
    /// stage, including its early return when the target is already occupied.
    pub(crate) fn move_node_to(&mut self, node: usize, to: Point) -> Result<(), Error> {
        let from = self.node_state[node].top_left.ok_or(Error::InvalidGraph)?;
        self.move_node_with_children(
            node,
            Point {
                x: to.x - from.x,
                y: to.y - from.y,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ClusterId, ClusterView, SequenceId, SequenceView, tests::arena};
    use super::*;

    #[test]
    fn moves_container_and_hidden_group_members_using_the_live_owner() {
        let mut arena = arena(8, &[]);
        let original = arena.root();
        let owner = arena.new_view();
        arena.view_mut(owner).nodes = vec![0];
        arena.node_state[0].graph = Some(owner);
        arena.node_state[0].is_container = true;
        arena.node_state[1].is_cluster_vessel = true;
        arena.node_state[3].is_container = true;
        arena.containers_mut(owner).insert(Some(0), vec![1, 2]);
        arena.containers_mut(owner).insert(Some(3), vec![6]);
        arena.containers_mut(original).insert(Some(0), vec![7]);

        arena.cluster_records.push(ClusterView {
            vessel: Some(1),
            nodes: vec![3, 4].into(),
            ..ClusterView::default()
        });
        arena.clusters_mut(owner).insert(1, ClusterId(0));
        arena.sequence_records.push(SequenceView {
            vessel: Some(2),
            nodes: vec![5].into(),
            owner: Some(owner),
            ..SequenceView::default()
        });
        arena.sequences_mut(owner).insert(2, SequenceId(0));
        for (slot, state) in arena.node_state.iter_mut().enumerate() {
            let coordinate = f64::from(u32::try_from(slot).unwrap());
            state.top_left = Some(Point {
                x: coordinate * 10.25,
                y: coordinate * 6.5,
            });
        }

        arena
            .move_node_with_children(0, Point { x: -8.75, y: 12.5 })
            .unwrap();
        arena.move_node_to(0, Point { x: 17.75, y: -3.25 }).unwrap();
        assert_eq!(
            arena
                .node_state
                .iter()
                .map(|node| node.top_left.map(|point| [point.x, point.y]))
                .collect::<Vec<_>>(),
            [
                [17.75, -3.25],
                [28.0, 3.25],
                [38.25, 9.75],
                [48.5, 16.25],
                [58.75, 22.75],
                [69.0, 29.25],
                [79.25, 35.75],
                [71.75, 45.5],
            ]
            .map(Some)
        );
    }

    #[test]
    fn source_move_preserves_fractional_offsets_for_parent_and_child() {
        let mut arena = arena(2, &[]);
        let root = arena.root();
        arena.node_state[0].is_container = true;
        arena.containers_mut(root).insert(Some(0), vec![1]);
        arena.node_state[0].top_left = Some(Point { x: 10.0, y: 10.0 });
        arena.node_state[1].top_left = Some(Point { x: 15.0, y: 15.0 });

        arena
            .move_node_with_children(0, Point { x: 0.5, y: 1.25 })
            .unwrap();
        assert_eq!(
            arena.node_state[0].top_left,
            Some(Point { x: 10.5, y: 11.25 })
        );
        assert_eq!(
            arena.node_state[1].top_left,
            Some(Point { x: 15.5, y: 16.25 })
        );
    }

    #[test]
    fn zero_displacement_leaves_an_unplaced_shape_untouched() {
        let mut arena = arena(1, &[]);
        arena.node_state[0].graph = None;
        arena.node_state[0].top_left = None;
        arena
            .move_node_with_children(0, Point { x: -0.0, y: 0.0 })
            .unwrap();
        assert_eq!(arena.node_state[0].top_left, None);
    }
}
