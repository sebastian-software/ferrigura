// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/{route_search_index,ovg_crossing}.go.

use std::{ptr, sync::Arc};

use super::{Point, PointKey, SourceOvg, point_key};
use crate::fast_hash::FastHashMap;
use crate::{layout_graph::source_views::route_stage::ovg::ports::SourceOvgEdge, ovg_seed::Vertex};

pub(in crate::layout_graph::source_views::route_stage) struct PointClasses {
    by_point: FastHashMap<PointKey, usize>,
    by_index: Vec<usize>,
    size: usize,
}

impl PointClasses {
    pub(in crate::layout_graph::source_views::route_stage) fn new(ovg: &SourceOvg) -> Self {
        let mut by_point =
            FastHashMap::with_capacity_and_hasher(ovg.active.len(), Default::default());
        let mut by_index = Vec::with_capacity(ovg.active.len());
        let mut size = 0;
        for &slot in &ovg.active {
            let point = ovg.vertices[slot].point;
            let class = if let Some(key) = equality_key(point) {
                *by_point.entry(key).or_insert_with(|| {
                    let class = size;
                    size += 1;
                    class
                })
            } else {
                // Go adds a new map entry for each unmatched NaN key.
                let class = size;
                size += 1;
                class
            };
            by_index.push(class);
        }
        Self {
            by_point,
            by_index,
            size,
        }
    }

    fn class_at_node(&self, ovg: &SourceOvg, node: &Vertex, hint: usize) -> Option<usize> {
        if let Some(&slot) = ovg.active.get(hint)
            && ptr::eq(&ovg.vertices[slot], node)
        {
            return self.by_index.get(hint).copied();
        }
        self.class_at_point(node.point)
    }

    fn class_at_point(&self, point: Point) -> Option<usize> {
        equality_key(point).and_then(|key| self.by_point.get(&key).copied())
    }
}

fn equality_key(point: Point) -> Option<PointKey> {
    (!point.x.is_nan() && !point.y.is_nan()).then(|| point_key(point))
}

#[derive(Default)]
struct LinkState {
    nearby: bool,
    crossed: bool,
    overlaps: Vec<usize>,
}

pub(super) struct RouteSearchIndex<'a> {
    ovg: &'a SourceOvg,
    classes: Arc<PointClasses>,
    class_slots: Vec<Option<usize>>,
    class_routes: Vec<Vec<usize>>,
    detached_points: FastHashMap<PointKey, Vec<usize>>,
    links: Vec<LinkState>,
    detached_links: FastHashMap<usize, LinkState>,
}

impl<'a> RouteSearchIndex<'a> {
    pub(super) fn new(ovg: &'a SourceOvg, classes: Arc<PointClasses>) -> Self {
        let class_slots = vec![None; classes.size];
        Self {
            ovg,
            classes,
            class_slots,
            class_routes: Vec::new(),
            detached_points: FastHashMap::default(),
            links: std::iter::repeat_with(LinkState::default)
                .take(ovg.edges.len())
                .collect(),
            detached_links: FastHashMap::default(),
        }
    }

    pub(super) fn add_route_at_point(&mut self, point: Point, route: usize) {
        if let Some(class) = self.classes.class_at_point(point) {
            let slot = *self.class_slots[class].get_or_insert_with(|| {
                let slot = self.class_routes.len();
                self.class_routes.push(Vec::new());
                slot
            });
            self.class_routes[slot].push(route);
        } else if let Some(key) = equality_key(point) {
            self.detached_points.entry(key).or_default().push(route);
        }
    }

    fn routes_at_class(&self, class: usize) -> &[usize] {
        self.class_slots[class].map_or(&[], |slot| self.class_routes[slot].as_slice())
    }

    fn routes_at_detached_point(&self, point: Point) -> &[usize] {
        equality_key(point)
            .and_then(|key| self.detached_points.get(&key))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn routes_at_node(&self, node: &Vertex, hint: usize) -> &[usize] {
        self.classes
            .class_at_node(self.ovg, node, hint)
            .map_or_else(
                || self.routes_at_detached_point(node.point),
                |class| self.routes_at_class(class),
            )
    }

    pub(super) fn routes_at_point(&self, point: Point) -> &[usize] {
        self.classes.class_at_point(point).map_or_else(
            || self.routes_at_detached_point(point),
            |class| self.routes_at_class(class),
        )
    }

    pub(super) fn mark_crossed(&mut self, link: &'a SourceOvgEdge, hint: usize) {
        self.link_mut(link, hint).crossed = true;
    }

    pub(super) fn mark_nearby(&mut self, link: &'a SourceOvgEdge, hint: usize) {
        self.link_mut(link, hint).nearby = true;
    }

    pub(super) fn add_overlapping_route(
        &mut self,
        link: &'a SourceOvgEdge,
        hint: usize,
        route: usize,
    ) {
        self.link_mut(link, hint).overlaps.push(route);
    }

    pub(super) fn overlapping_routes(&self, link: &'a SourceOvgEdge, hint: usize) -> &[usize] {
        self.link(link, hint)
            .map_or(&[], |state| state.overlaps.as_slice())
    }

    pub(super) fn is_nearby(&self, link: &'a SourceOvgEdge, hint: usize) -> bool {
        self.link(link, hint).is_some_and(|state| state.nearby)
    }

    pub(super) fn is_crossed(&self, link: &'a SourceOvgEdge, hint: usize) -> bool {
        self.link(link, hint).is_some_and(|state| state.crossed)
    }

    fn link_slot(&self, link: &SourceOvgEdge, hint: usize) -> Option<usize> {
        self.ovg
            .edges
            .get(hint)
            .is_some_and(|owned| ptr::eq(owned, link))
            .then_some(hint)
    }

    fn link(&self, link: &SourceOvgEdge, hint: usize) -> Option<&LinkState> {
        if let Some(slot) = self.link_slot(link, hint) {
            Some(&self.links[slot])
        } else {
            self.detached_links.get(&ptr::from_ref(link).addr())
        }
    }

    fn link_mut(&mut self, link: &'a SourceOvgEdge, hint: usize) -> &mut LinkState {
        if let Some(slot) = self.link_slot(link, hint) {
            &mut self.links[slot]
        } else {
            // The borrowed record cannot move while the index is alive.
            self.detached_links
                .entry(ptr::from_ref(link).addr())
                .or_default()
        }
    }
}

#[cfg(test)]
mod tests;
