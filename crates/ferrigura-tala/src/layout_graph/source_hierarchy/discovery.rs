// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/hierarchy/{discovery,orientation,placement}.go.

use std::collections::{HashMap, HashSet};

use super::super::source_views::{GraphArena, HierarchyView, SourceEdgeAbduction, ViewId};
use super::super::{Direction, LayoutEdge, Shape};
use super::is_structural_edge;
use crate::Error;
use crate::compound::rigid::{dag, rank};
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS, WorkError, WorkGuard};

mod assign;

const MIN_LEVELS: usize = 3;
const MAX_AUTOMATIC_WORKFLOW_NODES: usize = 128;
const MAX_AUTOMATIC_WORKFLOW_EDGES: usize = 256;
const MAX_GRAPH_SIZE: f64 = 30_000.0;
const SIBLING_SPACING: f64 = 60.0;
const CROSSING_SPACING: f64 = 50.0;
const MIN_PORT_CLEARANCE: f64 = 20.0;

#[derive(Default)]
pub(crate) struct Discovery {
    pub(crate) skip_directed_split_joins: bool,
    pub(crate) used_directed_split_join: bool,
}

struct Component<'a> {
    arena: &'a GraphArena,
    view: ViewId,
    edges: &'a [SourceEdgeAbduction],
}

impl Discovery {
    /// Builds a hierarchy for one localized connected source graph. Scope
    /// projection and reversible ownership changes belong to Assign.
    pub(super) fn build(
        &mut self,
        arena: &GraphArena,
        view: ViewId,
        force: bool,
        candidates: &HashSet<usize>,
        edge_abductions: &[SourceEdgeAbduction],
        cancellation: Cancellation<'_>,
    ) -> Result<Option<HierarchyView>, Error> {
        let nodes = &arena.view(view).nodes;
        if nodes.len() <= 1 || nodes.iter().any(|node| !candidates.contains(node)) {
            return Ok(None);
        }

        let mut sources = 0;
        let mut sinks = 0;
        let mut only_tables = true;
        for &node in nodes {
            only_tables &= arena.ordered_graph.nodes[node].shape == Shape::Table;
            if is_source(arena, node) {
                sources += 1;
            } else if is_sink(arena, node) {
                sinks += 1;
            }
        }
        if !force && (only_tables || sources == 0 || sinks == 0) {
            return Ok(None);
        }

        let guard = WorkGuard::new(cancellation, "MakeSimpleDAG", MAX_ENGINE_WORK_UNITS)
            .map_err(WorkError::into_layout_error)?;
        let component = Component {
            arena,
            view,
            edges: edge_abductions,
        };
        let hierarchy = component.ranks()?;
        guard.finish().map_err(WorkError::into_layout_error)?;
        if force || self.is_valid(&component, &hierarchy, sources, sinks) {
            Ok(Some(hierarchy))
        } else {
            Ok(None)
        }
    }

    fn is_valid(
        &mut self,
        graph: &Component<'_>,
        hierarchy: &HierarchyView,
        sources: usize,
        sinks: usize,
    ) -> bool {
        if hierarchy.level_count < MIN_LEVELS {
            return false;
        }
        let arena = graph.arena;
        let nodes = &arena.view(graph.view).nodes;
        let mut unique = HashSet::new();
        for &node in hierarchy.levels.keys() {
            unique.insert(node);
            unique.extend(arena.all_descendants(graph.view, Some(node), false));
        }
        let aspect_ratio =
            unique.len() as f64 / (hierarchy.level_count * hierarchy.level_count) as f64;
        let too_tall = aspect_ratio < 0.5;
        let too_wide = aspect_ratio > 2.0;

        let (forward, back_or_neutral) = graph.edge_directions(hierarchy);
        let has_direction = forward as f64 >= 1.5 * back_or_neutral as f64;
        let mut workflow = nodes.len() > hierarchy.level_count
            && sources == 1
            && sinks == 1
            && back_or_neutral == 0
            && unique.len() <= MAX_AUTOMATIC_WORKFLOW_NODES
            && forward + back_or_neutral <= MAX_AUTOMATIC_WORKFLOW_EDGES;
        if too_tall && workflow && !graph.minimum_extent_fits(hierarchy) {
            workflow = false;
        }

        let max_edges = (2.0 * (unique.len() as f64).sqrt().ceil()) as usize;
        if too_wide
            || (too_tall && !workflow)
            || !has_direction
            || graph.has_excessive_degree(&unique, max_edges)
        {
            return false;
        }
        if !graph.is_single_split_join(hierarchy) {
            return true;
        }

        let retained = !self.skip_directed_split_joins
            && graph.explicit_direction().is_some()
            && workflow
            && graph.minimum_extent_fits(hierarchy);
        self.used_directed_split_join |= retained;
        retained
    }
}

impl Component<'_> {
    fn ranks(&self) -> Result<HierarchyView, Error> {
        let nodes = &self.arena.view(self.view).nodes;
        let ids: Vec<_> = nodes
            .iter()
            .map(|&slot| self.arena.ordered_graph.nodes[slot].id)
            .collect();
        let slots: HashMap<_, _> = nodes.iter().copied().zip(0..).collect();
        let mut links = Vec::new();
        for &edge in &self.arena.view(self.view).edges {
            let edge = &self.arena.ordered_graph.edges[edge];
            if is_structural_edge(edge) {
                let from = *slots.get(&edge.from).ok_or(Error::InvalidGraph)?;
                let to = *slots.get(&edge.to).ok_or(Error::InvalidGraph)?;
                links.push(([from, to], [edge.source_arrow, edge.target_arrow]));
            }
        }
        let dag = dag::prepare_edges(&ids, links)?;
        let rank = rank::rank(&ids, &dag)?;
        let level_count = rank.levels.iter().max().map_or(0, |max| max + 1);
        let levels = nodes.iter().copied().zip(rank.levels).collect();
        Ok(HierarchyView {
            levels,
            level_count,
        })
    }

    fn explicit_direction(&self) -> Option<Direction> {
        let first = self.arena.view(self.view).nodes.first()?;
        let owner = self.arena.ordered_graph.nodes[*first].parent;
        self.arena.directions(self.view).get(&owner).copied()
    }

    fn minimum_extent_fits(&self, hierarchy: &HierarchyView) -> bool {
        let horizontal = matches!(
            self.explicit_direction(),
            Some(Direction::Left | Direction::Right)
        ) || self
            .arena
            .view(self.view)
            .nodes
            .iter()
            .any(|&node| self.arena.ordered_graph.nodes[node].shape == Shape::Table);
        let mut rank_size = vec![0.0_f64; hierarchy.level_count];
        let mut rank_breadth = vec![0.0; hierarchy.level_count];
        for (&node, &level) in &hierarchy.levels {
            let record = &self.arena.ordered_graph.nodes[node];
            let (size, breadth) = if horizontal {
                (record.width, record.height)
            } else {
                (record.height, record.width)
            };
            rank_size[level] = rank_size[level].max(size);
            rank_breadth[level] += breadth.ceil() + SIBLING_SPACING;
            if rank_breadth[level] - SIBLING_SPACING > MAX_GRAPH_SIZE {
                return false;
            }
        }
        let mut extent =
            (hierarchy.level_count - 1) as f64 * (CROSSING_SPACING + 2.0 * MIN_PORT_CLEARANCE);
        for size in rank_size {
            extent += size.ceil();
        }
        extent <= MAX_GRAPH_SIZE
    }

    fn edge_directions(&self, hierarchy: &HierarchyView) -> (usize, usize) {
        let mut forward = 0;
        let mut structural = 0;
        for &slot in &self.arena.view(self.view).edges {
            let edge = &self.arena.ordered_graph.edges[slot];
            if !is_structural_edge(edge) {
                continue;
            }
            structural += 1;
            if let Some([from, to]) = directed_endpoints(edge)
                && level(hierarchy, to) > level(hierarchy, from)
            {
                forward += 1;
            }
        }
        (forward, structural - forward)
    }

    fn has_excessive_degree(&self, unique: &HashSet<usize>, max_edges: usize) -> bool {
        let mut abducted = HashMap::<usize, usize>::new();
        for abduction in self.edges {
            let edge = &self.arena.ordered_graph.edges[abduction.edge];
            if !is_structural_edge(edge) {
                continue;
            }
            if let (Some(_), Some(current)) = (abduction.original_from, abduction.current_from) {
                *abducted.entry(current).or_default() += 1;
            }
            if let (Some(_), Some(current)) = (abduction.original_to, abduction.current_to) {
                *abducted.entry(current).or_default() += 1;
            }
        }
        unique.iter().copied().any(|node| {
            let count = self.incident_structural(node).count();
            count > max_edges + abducted.get(&node).copied().unwrap_or(0)
        })
    }

    fn is_single_split_join(&self, hierarchy: &HierarchyView) -> bool {
        if hierarchy.level_count != 3 {
            return false;
        }
        let mut nodes_by_level = [Vec::new(), Vec::new(), Vec::new()];
        for (&node, &level) in &hierarchy.levels {
            nodes_by_level[level].push(node);
        }
        let [[start], middle, [finish]] = nodes_by_level.each_ref().map(Vec::as_slice) else {
            return false;
        };
        let originals: HashMap<_, _> = self.edges.iter().map(|edge| (edge.edge, edge)).collect();
        for &terminal in [start, finish] {
            let mut first = None;
            for (slot, edge) in self.incident_structural(terminal) {
                let endpoint = originals
                    .get(&slot)
                    .and_then(|original| {
                        if edge.from == terminal {
                            original.original_from
                        } else if edge.to == terminal {
                            original.original_to
                        } else {
                            None
                        }
                    })
                    .unwrap_or(terminal);
                if first
                    .replace(endpoint)
                    .is_some_and(|first| first != endpoint)
                {
                    return false;
                }
            }
        }

        for &node in middle {
            let mut above = false;
            let mut below = false;
            for (_, edge) in self.incident_structural(node) {
                match level(hierarchy, adjacent(edge, node)) {
                    0 => above = true,
                    2 => below = true,
                    _ => return false,
                }
                if above && below {
                    break;
                }
            }
            if !above || !below {
                return false;
            }
        }
        self.incident_structural(*start)
            .all(|(_, edge)| level(hierarchy, adjacent(edge, *start)) == 1)
    }

    fn incident_structural(&self, node: usize) -> impl Iterator<Item = (usize, &LayoutEdge)> {
        self.arena.ordered_graph.nodes[node]
            .incident_edges
            .iter()
            .filter_map(|&slot| {
                let edge = &self.arena.ordered_graph.edges[slot];
                is_structural_edge(edge).then_some((slot, edge))
            })
    }
}

fn adjacent(edge: &LayoutEdge, node: usize) -> usize {
    if edge.from == node {
        edge.to
    } else {
        edge.from
    }
}

fn level(hierarchy: &HierarchyView, node: usize) -> usize {
    hierarchy.levels.get(&node).copied().unwrap_or(0)
}

fn directed_endpoints(edge: &LayoutEdge) -> Option<[usize; 2]> {
    match [edge.source_arrow, edge.target_arrow] {
        [true, false] => Some([edge.to, edge.from]),
        [false, true] => Some([edge.from, edge.to]),
        _ => None,
    }
}

fn is_source(arena: &GraphArena, node: usize) -> bool {
    arena.ordered_graph.nodes[node]
        .incident_edges
        .iter()
        .all(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            !is_structural_edge(edge)
                || directed_endpoints(edge).is_some_and(|[from, _]| from == node)
        })
}

fn is_sink(arena: &GraphArena, node: usize) -> bool {
    arena.ordered_graph.nodes[node]
        .incident_edges
        .iter()
        .all(|&slot| {
            let edge = &arena.ordered_graph.edges[slot];
            !is_structural_edge(edge) || directed_endpoints(edge).is_some_and(|[_, to]| to == node)
        })
}
