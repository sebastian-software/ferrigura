// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_reparent.go.

use std::collections::{HashMap, HashSet};

use super::{Anchor, Board, BoardEdge, object_lookup_key};

#[derive(Default)]
pub(super) struct MovedPanels {
    pub(super) panels: HashMap<usize, Vec<Anchor>>,
    pub(super) wires: HashMap<usize, usize>,
}

pub(super) fn moved_panels(previous: &Board<'_>, current: &Board<'_>) -> MovedPanels {
    let index = |board: &Board<'_>| {
        let mut local = HashMap::with_capacity(board.nodes.len());
        let mut paths = HashSet::with_capacity(board.nodes.len());
        for (slot, n) in board.nodes.iter().enumerate() {
            local
                .entry(object_lookup_key(n.local).into_owned())
                .and_modify(|entry| *entry = None)
                .or_insert(Some(slot));
            paths.insert(n.identity.clone());
        }
        (local, paths)
    };
    let (old_local, old_paths) = index(previous);
    let (new_local, new_paths) = index(current);

    let mut moved = MovedPanels::default();
    let mut stack = current
        .root_children
        .iter()
        .rev()
        .copied()
        .collect::<Vec<_>>();
    while let Some(slot) = stack.pop() {
        let node = &current.nodes[slot];
        if !node.container {
            continue;
        }
        let local = object_lookup_key(node.local);
        if let Some(Some(old)) = old_local.get(local.as_ref()).copied()
            && previous.nodes[old].container
            && new_local.get(local.as_ref()) == Some(&Some(slot))
            && !old_paths.contains(&node.identity)
            && !new_paths.contains(&previous.nodes[old].identity)
            && let Some(pairs) = panel_objects(previous, current, old, slot)
            && let Some(wires) = panel_edges(previous, current, &pairs)
        {
            moved.panels.insert(slot, pairs);
            moved.wires.extend(wires);
            continue;
        }
        stack.extend(node.children.iter().rev().copied());
    }
    moved
}

fn panel_objects(
    previous: &Board<'_>,
    current: &Board<'_>,
    old: usize,
    node: usize,
) -> Option<Vec<Anchor>> {
    let mut pending = vec![(old, node)];
    let mut pairs = Vec::new();
    while let Some((old, node)) = pending.pop() {
        let before = &previous.nodes[old];
        let after = &current.nodes[node];
        if before.shape != after.shape
            || before.label != after.label
            || before.label_size != after.label_size
            || before.decoration != after.decoration
            || before.children.len() != after.children.len()
            || !after.container && before.body[2..] != after.body[2..]
        {
            return None;
        }
        pairs.push(Anchor { old, current: node });
        for &child in after.children.iter().rev() {
            let name = object_lookup_key(current.nodes[child].local);
            let peer = before
                .children
                .iter()
                .copied()
                .find(|&slot| object_lookup_key(previous.nodes[slot].local) == name)?;
            pending.push((peer, child));
        }
    }
    Some(pairs)
}

#[derive(Eq, Hash, PartialEq)]
struct Wire {
    endpoints: [usize; 2],
    arrows: [bool; 2],
    index: i64,
}

fn panel_edges(
    previous: &Board<'_>,
    current: &Board<'_>,
    pairs: &[Anchor],
) -> Option<HashMap<usize, usize>> {
    let old_members: HashMap<_, _> = pairs.iter().map(|a| (a.old, a.old)).collect();
    let new_members: HashMap<_, _> = pairs.iter().map(|a| (a.current, a.old)).collect();
    let key = |board: &Board<'_>, edge: &BoardEdge, nodes: &HashMap<usize, usize>| {
        Some(Wire {
            endpoints: [
                *nodes.get(&edge.endpoints[0])?,
                *nodes.get(&edge.endpoints[1])?,
            ],
            arrows: edge.arrows,
            index: board.source.edges[edge.handle].board_index(),
        })
    };

    let mut remaining = HashMap::new();
    for (slot, edge) in previous.edges.iter().enumerate() {
        if let Some(wire) = key(previous, edge, &old_members)
            && remaining.insert(wire, slot).is_some()
        {
            return None;
        }
    }
    let mut matched = HashMap::new();
    for (slot, edge) in current.edges.iter().enumerate() {
        let Some(wire) = key(current, edge, &new_members) else {
            continue;
        };
        let old = remaining.remove(&wire)?;
        let original = &previous.source.edges[previous.edges[old].handle];
        if !current.source.edges[edge.handle].matches_moved_board_edge(original) {
            return None;
        }
        matched.insert(slot, old);
    }
    remaining.is_empty().then_some(matched)
}
