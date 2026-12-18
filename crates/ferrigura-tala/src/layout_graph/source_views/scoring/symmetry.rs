// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/symmetry.go.

use crate::fast_hash::{FastBuildHasher, FastHashMap, FastHashSet};
use crate::layout_graph::scratch::{MAX_RETAINED_ENTRIES, Scratch, ScratchLease};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::thread::LocalKey;

use super::{GraphArena, SourceEdgeAbduction, ViewId};
use crate::context::{Cancellation, Cancelled};
use crate::placement_cost::poll::ScoringPoll;

mod pairs;
#[cfg(any(test, feature = "oracle-probes"))]
pub(super) mod proof;
#[cfg(test)]
mod tests;

const SYMMETRY_SET_THRESHOLD: usize = 32;
const MAX_NEIGHBOR_DISTANCE: f64 = 1200.0;
const MAX_SYMMETRY_WORKSPACE_ENTRIES: usize = 4 * MAX_RETAINED_ENTRIES;

struct CachedTopology {
    children: Vec<usize>,
    adjacent: Vec<usize>,
}

/// Reuses static symmetry topology and scratch buffers across one node's
/// candidate sweep in signal-cancellation mode.
pub(in crate::layout_graph::source_views) struct SymmetrySweep<'a> {
    node: usize,
    abductions: Option<&'a [SourceEdgeAbduction]>,
    workspace: Option<SourceSymmetryWorkspace>,
    topology: FastHashMap<usize, CachedTopology>,
}

impl<'a> SymmetrySweep<'a> {
    pub(in crate::layout_graph::source_views) fn new(
        node: usize,
        abductions: Option<&'a [SourceEdgeAbduction]>,
    ) -> Self {
        Self {
            node,
            abductions,
            workspace: None,
            topology: FastHashMap::default(),
        }
    }

    pub(in crate::layout_graph::source_views) fn score(
        &mut self,
        arena: &GraphArena,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        if !matches!(cancellation, Cancellation::Signal(_)) {
            return arena.source_node_symmetry(self.node, self.abductions, cancellation);
        }
        let poll = ScoringPoll::new(cancellation)?;
        let workspace = self
            .workspace
            .get_or_insert_with(|| SourceSymmetryWorkspace::new(false));
        let request = Evaluation {
            arena,
            abductions: self.abductions,
            poll: &poll,
        };
        Self::evaluate_cached(&request, self.node, true, workspace, &mut self.topology)
    }

    fn evaluate_cached(
        request: &Evaluation<'_, '_>,
        node: usize,
        check_neighbors: bool,
        workspace: &mut SourceSymmetryWorkspace,
        topology: &mut FastHashMap<usize, CachedTopology>,
    ) -> Result<f64, Cancelled> {
        let mut frame = workspace.buffers.frames.pop().unwrap_or_default();
        let result = (|| -> Result<f64, Cancelled> {
            let view = request.view(node);
            frame.children.clear();
            frame.adjacent.clear();
            frame.matched.clear();
            if let Some(cached) = topology.get(&node) {
                frame.children.extend_from_slice(&cached.children);
                if !cached.adjacent.is_empty() {
                    let body = request.body(node);
                    for (index, &candidate) in cached.adjacent.iter().enumerate() {
                        request.poll.at(index)?;
                        if pairs::distance(body, request.body(candidate)) <= MAX_NEIGHBOR_DISTANCE {
                            frame.adjacent.push(candidate);
                        }
                    }
                }
            } else {
                frame.clear(request.abductions.unwrap_or_default().len());
                let is_container = request.arena.node_state[node].is_container;
                if is_container {
                    request.add_children(node, view, &mut frame, workspace.set_threshold)?;
                }
                for (index, &edge) in request.arena.ordered_graph.nodes[node]
                    .incident_edges
                    .iter()
                    .enumerate()
                {
                    request.poll.at(index)?;
                    let adjacent = request.adjacent(node, edge);
                    if is_container
                        && request.connected_to_child(node, adjacent, &mut frame.used)?
                    {
                        continue;
                    }
                    let peer =
                        request.neighbor_replacement(node, adjacent, view, &mut frame.used)?;
                    frame.add(
                        request.active_vessel(peer).unwrap_or(peer),
                        false,
                        workspace.set_threshold,
                    );
                }
                for (index, edge) in request.abductions.unwrap_or_default().iter().enumerate() {
                    request.poll.at(index)?;
                    let mut connected = None;
                    if edge.original_from == Some(node) {
                        connected =
                            request.abducted_neighbor(edge.original_to, edge.current_to, view);
                    }
                    if edge.original_to == Some(node) {
                        connected =
                            request.abducted_neighbor(edge.original_from, edge.current_from, view);
                    }
                    if let Some(connected) = connected {
                        frame.add(connected, false, workspace.set_threshold);
                    }
                }
                topology.insert(
                    node,
                    CachedTopology {
                        children: frame.children.clone(),
                        adjacent: frame.adjacent.clone(),
                    },
                );
                if !frame.adjacent.is_empty() {
                    let body = request.body(node);
                    let mut retained = 0;
                    for index in 0..frame.adjacent.len() {
                        request.poll.at(retained)?;
                        let candidate = frame.adjacent[index];
                        if pairs::distance(body, request.body(candidate)) > MAX_NEIGHBOR_DISTANCE {
                            continue;
                        }
                        frame.adjacent[retained] = candidate;
                        retained += 1;
                    }
                    frame.adjacent.truncate(retained);
                }
            }

            let mut score = 0.0;
            for (index, &child) in frame.children.iter().enumerate() {
                request.poll.at(index)?;
                request.poll.check()?;
                score +=
                    Self::evaluate_cached(request, child, check_neighbors, workspace, topology)?;
            }
            frame.matched.resize(frame.adjacent.len(), false);
            score += request.pair_score(node, view, &frame.adjacent, &mut frame.matched)?;
            if check_neighbors {
                for (index, (&neighbor, &matched)) in
                    frame.adjacent.iter().zip(&frame.matched).enumerate()
                {
                    request.poll.at(index)?;
                    if !matched {
                        request.poll.check()?;
                        score +=
                            Self::evaluate_cached(request, neighbor, false, workspace, topology)?;
                    }
                }
            }
            let max_score = frame.children.len() + frame.adjacent.len();
            if max_score == 0 {
                return Ok(0.0);
            }
            request.poll.check()?;
            Ok(score / max_score as f64)
        })();
        workspace.buffers.frames.push(frame);
        result
    }
}

pub(crate) struct SourceSymmetryWorkspace {
    buffers: ScratchLease<SymmetryBuffers>,
    memo_neighbors: bool,
    set_threshold: usize,
}

#[derive(Default)]
struct SymmetryBuffers {
    frames: Vec<Frame>,
    memo: FastHashMap<usize, f64>,
}

thread_local! {
    static SYMMETRY_SCRATCH: Cell<Option<SymmetryBuffers>> = const { Cell::new(None) };
}

impl Scratch for SymmetryBuffers {
    fn pool() -> &'static LocalKey<Cell<Option<Self>>> {
        &SYMMETRY_SCRATCH
    }

    fn reset_for_pool(&mut self) -> bool {
        let entries = self.memo.capacity() + self.frames.iter().map(Frame::capacity).sum::<usize>();
        if entries > MAX_SYMMETRY_WORKSPACE_ENTRIES
            || self.frames.capacity() > MAX_SYMMETRY_WORKSPACE_ENTRIES
        {
            return false;
        }
        for frame in &mut self.frames {
            frame.reset_for_pool();
        }
        if self.memo.capacity() > MAX_RETAINED_ENTRIES {
            self.memo = HashMap::with_hasher(FastBuildHasher);
        } else {
            self.memo.clear();
        }
        true
    }
}

#[derive(Default)]
struct Frame {
    used: Vec<bool>,
    children: Vec<usize>,
    adjacent: Vec<usize>,
    matched: Vec<bool>,
    set: Option<FastHashSet<usize>>,
}

impl Frame {
    fn capacity(&self) -> usize {
        self.used.capacity()
            + self.children.capacity()
            + self.adjacent.capacity()
            + self.matched.capacity()
            + self.set.as_ref().map_or(0, HashSet::capacity)
    }

    fn reset_for_pool(&mut self) {
        fn reset<T>(values: &mut Vec<T>) {
            if values.capacity() > MAX_RETAINED_ENTRIES {
                *values = Vec::new();
            } else {
                values.clear();
            }
        }
        reset(&mut self.used);
        reset(&mut self.children);
        reset(&mut self.adjacent);
        reset(&mut self.matched);
        if let Some(set) = &mut self.set {
            if set.capacity() > MAX_RETAINED_ENTRIES {
                self.set = None;
            } else {
                set.clear();
            }
        }
    }

    fn clear(&mut self, abduction_count: usize) {
        self.used.clear();
        self.used.resize(abduction_count, false);
        self.children.clear();
        self.adjacent.clear();
        self.matched.clear();
        if let Some(set) = self.set.as_mut() {
            set.clear();
        }
    }

    fn add(&mut self, node: usize, is_child: bool, threshold: usize) -> bool {
        let present = if self.children.len() + self.adjacent.len() > threshold {
            self.set
                .as_ref()
                .expect("active membership set")
                .contains(&node)
        } else {
            self.children.contains(&node) || self.adjacent.contains(&node)
        };
        if present {
            return false;
        }
        self.push(node, is_child, threshold);
        true
    }

    fn push(&mut self, node: usize, is_child: bool, threshold: usize) {
        if is_child {
            self.children.push(node);
        } else {
            self.adjacent.push(node);
        }
        let len = self.children.len() + self.adjacent.len();
        if len == threshold.saturating_add(1) {
            self.set
                .get_or_insert_with(|| HashSet::with_hasher(FastBuildHasher))
                .extend(self.children.iter().chain(&self.adjacent).copied());
        } else if len > threshold {
            self.set
                .as_mut()
                .expect("active membership set")
                .insert(node);
        }
    }
}

impl SourceSymmetryWorkspace {
    /// Neighbor memoization only applies during one immutable signal-driven
    /// graph score. Local calls keep all source poll checkpoints.
    pub(crate) fn new(memo_neighbors: bool) -> Self {
        Self {
            buffers: ScratchLease::new(),
            memo_neighbors,
            set_threshold: SYMMETRY_SET_THRESHOLD,
        }
    }

    fn evaluate(
        &mut self,
        request: &Evaluation<'_, '_>,
        node: usize,
        check_neighbors: bool,
    ) -> Result<f64, Cancelled> {
        let mut frame = self.buffers.frames.pop().unwrap_or_default();
        frame.clear(request.abductions.unwrap_or_default().len());
        let result = request.score(node, check_neighbors, &mut frame, self);
        self.buffers.frames.push(frame);
        result
    }

    fn evaluate_polled(
        &mut self,
        request: &Evaluation<'_, '_>,
        node: usize,
        check_neighbors: bool,
    ) -> Result<f64, Cancelled> {
        let memoized = !check_neighbors && self.memo_neighbors;
        if memoized && let Some(&score) = self.buffers.memo.get(&node) {
            return Ok(score);
        }
        request.poll.check()?;
        let value = self.evaluate(request, node, check_neighbors)?;
        if memoized {
            self.buffers.memo.insert(node, value);
        }
        Ok(value)
    }
}

struct Evaluation<'a, 'cancel> {
    arena: &'a GraphArena,
    abductions: Option<&'a [SourceEdgeAbduction]>,
    poll: &'a ScoringPoll<'cancel>,
}

impl GraphArena {
    pub(crate) fn source_node_symmetry(
        &self,
        node: usize,
        abductions: Option<&[SourceEdgeAbduction]>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        let poll = ScoringPoll::new(cancellation)?;
        SourceSymmetryWorkspace::new(false).evaluate(
            &Evaluation {
                arena: self,
                abductions,
                poll: &poll,
            },
            node,
            true,
        )
    }

    pub(crate) fn source_node_symmetry_polled(
        &self,
        node: usize,
        abductions: Option<&[SourceEdgeAbduction]>,
        check_neighbors: bool,
        poll: &ScoringPoll<'_>,
        workspace: &mut SourceSymmetryWorkspace,
    ) -> Result<f64, Cancelled> {
        workspace.evaluate_polled(
            &Evaluation {
                arena: self,
                abductions,
                poll,
            },
            node,
            check_neighbors,
        )
    }

    pub(crate) fn source_nodes_symmetry(
        &self,
        nodes: &[usize],
        abductions: Option<&[SourceEdgeAbduction]>,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Cancelled> {
        let poll = ScoringPoll::new(cancellation)?;
        let mut workspace = SourceSymmetryWorkspace::new(false);
        let mut sum = 0.0;
        for (i, &node) in nodes.iter().enumerate() {
            poll.at(i)?;
            sum +=
                self.source_node_symmetry_polled(node, abductions, true, &poll, &mut workspace)?;
        }
        poll.check()?;
        Ok(sum)
    }
}

impl Evaluation<'_, '_> {
    fn score(
        &self,
        node: usize,
        check_neighbors: bool,
        frame: &mut Frame,
        workspace: &mut SourceSymmetryWorkspace,
    ) -> Result<f64, Cancelled> {
        let view = self.view(node);
        let mut score = 0.0;
        let is_container = self.arena.node_state[node].is_container;
        if is_container {
            self.add_children(node, view, frame, workspace.set_threshold)?;
            for (index, &child) in frame.children.iter().enumerate() {
                self.poll.at(index)?;
                score += workspace.evaluate_polled(self, child, check_neighbors)?;
            }
        }
        for (index, &edge) in self.arena.ordered_graph.nodes[node]
            .incident_edges
            .iter()
            .enumerate()
        {
            self.poll.at(index)?;
            let adjacent = self.adjacent(node, edge);
            if is_container && self.connected_to_child(node, adjacent, &mut frame.used)? {
                continue;
            }
            let peer = self.neighbor_replacement(node, adjacent, view, &mut frame.used)?;
            frame.add(
                self.active_vessel(peer).unwrap_or(peer),
                false,
                workspace.set_threshold,
            );
        }
        for (index, edge) in self.abductions.unwrap_or_default().iter().enumerate() {
            self.poll.at(index)?;
            let mut connected = None;
            if edge.original_from == Some(node) {
                connected = self.abducted_neighbor(edge.original_to, edge.current_to, view);
            }
            if edge.original_to == Some(node) {
                connected = self.abducted_neighbor(edge.original_from, edge.current_from, view);
            }
            if let Some(connected) = connected {
                frame.add(connected, false, workspace.set_threshold);
            }
        }

        let mut retained = 0;
        for index in 0..frame.adjacent.len() {
            self.poll.at(retained)?;
            let candidate = frame.adjacent[index];
            if pairs::distance(self.body(node), self.body(candidate)) > MAX_NEIGHBOR_DISTANCE {
                continue;
            }
            frame.adjacent[retained] = candidate;
            retained += 1;
        }
        frame.adjacent.truncate(retained);
        frame.matched.resize(frame.adjacent.len(), false);
        score += self.pair_score(node, view, &frame.adjacent, &mut frame.matched)?;
        if check_neighbors {
            for (index, (&neighbor, &matched)) in
                frame.adjacent.iter().zip(&frame.matched).enumerate()
            {
                self.poll.at(index)?;
                if !matched {
                    score += workspace.evaluate_polled(self, neighbor, false)?;
                }
            }
        }
        let max_score = frame.children.len() + frame.adjacent.len();
        if max_score == 0 {
            return Ok(0.0);
        }
        self.poll.check()?;
        Ok(score / max_score as f64)
    }

    fn add_children(
        &self,
        node: usize,
        view: ViewId,
        frame: &mut Frame,
        threshold: usize,
    ) -> Result<(), Cancelled> {
        if let Some(abductions) = self.abductions {
            for (index, edge) in abductions.iter().enumerate() {
                self.poll.at(index)?;
                if frame.used[index] {
                    continue;
                }
                for (current, original) in [
                    (edge.current_from, edge.original_from),
                    (edge.current_to, edge.original_to),
                ] {
                    if current == Some(node)
                        && let Some(original) = original
                    {
                        frame.used[index] = true;
                        if !frame.add(original, true, threshold) {
                            break;
                        }
                    }
                }
            }
        } else {
            for (i, &child) in self.children(view, Some(node)).iter().enumerate() {
                self.poll.at(i)?;
                for (j, &edge) in self.arena.ordered_graph.nodes[child]
                    .incident_edges
                    .iter()
                    .enumerate()
                {
                    self.poll.at(j)?;
                    let peer = self.adjacent(child, edge);
                    if self
                        .raw_parent(peer)
                        .is_none_or(|parent| !self.arena.is_descendant_of(parent, node))
                    {
                        frame.push(child, true, threshold);
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn connected_to_child(
        &self,
        node: usize,
        adjacent: usize,
        used: &mut [bool],
    ) -> Result<bool, Cancelled> {
        for (index, edge) in self.abductions.unwrap_or_default().iter().enumerate() {
            self.poll.at(index)?;
            if edge.current_from == Some(node)
                && edge.current_to == Some(adjacent)
                && edge.original_from.is_some()
            {
                return Ok(true);
            }
            if edge.current_from == Some(adjacent) && edge.current_to == Some(node) {
                used[index] = true;
                if edge.original_to.is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn neighbor_replacement(
        &self,
        node: usize,
        adjacent: usize,
        view: ViewId,
        used: &mut [bool],
    ) -> Result<usize, Cancelled> {
        let node_opt = Some(node);
        let adjacent_opt = Some(adjacent);
        for (index, edge) in self.abductions.unwrap_or_default().iter().enumerate() {
            self.poll.at(index)?;
            if used[index] {
                continue;
            }
            if edge.current_from == node_opt && edge.current_to == adjacent_opt {
                if self.is_vessel(edge.current_from, view) || self.is_vessel(edge.current_to, view)
                {
                    continue;
                }
                used[index] = true;
                return Ok(edge.original_to.unwrap_or(adjacent));
            }
            if edge.current_from == adjacent_opt && edge.current_to == node_opt {
                if self.is_vessel(edge.current_from, view) || self.is_vessel(edge.current_to, view)
                {
                    continue;
                }
                used[index] = true;
                return Ok(edge.original_from.unwrap_or(adjacent));
            }
        }
        Ok(adjacent)
    }

    fn abducted_neighbor(
        &self,
        original: Option<usize>,
        current: Option<usize>,
        view: ViewId,
    ) -> Option<usize> {
        if current.is_some() && !self.is_vessel(current, view) {
            original.or(current)
        } else {
            current
        }
    }

    fn active_vessel(&self, node: usize) -> Option<usize> {
        let state = &self.arena.node_state[node];
        let active = |&vessel: &usize| self.arena.node_state[vessel].graph.is_some();
        state
            .cluster
            .and_then(|id| self.arena.cluster_records[id.0].vessel)
            .filter(active)
            .or_else(|| {
                state
                    .sequence
                    .and_then(|id| self.arena.sequence_records[id.0].vessel)
                    .filter(active)
            })
    }

    #[inline]
    fn is_vessel(&self, node: Option<usize>, view: ViewId) -> bool {
        node.is_some_and(|node| {
            self.arena.node_state[node].is_cluster_vessel
                || (!self.arena.sequences(view).is_empty()
                    && self.arena.sequences(view).contains_key(&node))
        })
    }

    fn children(&self, view: ViewId, parent: Option<usize>) -> &[usize] {
        self.arena
            .containers(view)
            .get(&parent)
            .map_or(&[], Vec::as_slice)
    }

    fn raw_parent(&self, node: usize) -> Option<usize> {
        self.arena.ordered_graph.nodes[node].parent
    }

    fn adjacent(&self, node: usize, edge: usize) -> usize {
        let edge = &self.arena.ordered_graph.edges[edge];
        if edge.from == node {
            edge.to
        } else {
            edge.from
        }
    }

    fn view(&self, node: usize) -> ViewId {
        self.arena.node_state[node]
            .graph
            .expect("source symmetry node has an owner")
    }
}
