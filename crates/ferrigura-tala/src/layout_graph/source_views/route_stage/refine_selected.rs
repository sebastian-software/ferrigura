// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/selected_routes.go.

use super::super::edge_routes::EdgeRoute;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{GraphArena, ViewId};
use crate::{
    Error, Point,
    limits::Cancellation,
    quality::{EVALUATION_LIMIT, inspection::Inspection},
};

mod admission;
mod hierarchy;
#[cfg(test)]
mod named_tests;
mod pair;
#[cfg(test)]
#[cfg(any(test, feature = "oracle-probes"))]
mod proof;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectedRefinement {
    HierarchyCorridors,
    HierarchyFanPorts,
    OrdinaryLabelRoutes,
    OrdinaryDetours,
    OrdinaryFanLanes,
    LabeledLanes,
}

impl GraphArena {
    pub(crate) fn refine_source_selected_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<(), Error> {
        self.refine_source_selected_routes_observed(view, cancellation, |_| {})
    }

    fn refine_source_selected_routes_observed(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        mut observe: impl FnMut(SelectedRefinement),
    ) -> Result<(), Error> {
        use SelectedRefinement::*;

        let graph = self.view(view);
        let hierarchy = graph
            .nodes
            .iter()
            .any(|&node| self.node_state[node].hierarchy.is_some());
        let ordinary = !graph.is_root_hierarchy
            && !graph
                .nodes
                .iter()
                .any(|&node| self.node_state[node].force_hierarchy);
        let pair = self.can_refine_source_labeled_lanes(view);
        let common: &[_] = if hierarchy {
            &[HierarchyCorridors, HierarchyFanPorts]
        } else if ordinary {
            &[OrdinaryLabelRoutes, OrdinaryDetours, OrdinaryFanLanes]
        } else {
            &[]
        };

        let mut routes = SelectedRouteHeaders::capture(self, view);
        let attempt = catch_unwind(AssertUnwindSafe(|| {
            for operation in common.iter().copied().chain(pair.then_some(LabeledLanes)) {
                observe(operation);
                match operation {
                    HierarchyCorridors => routes
                        .arena
                        .refine_source_hierarchy_corridors(view, cancellation)?,
                    HierarchyFanPorts => routes
                        .arena
                        .refine_source_hierarchy_fan(view, cancellation)?,
                    OrdinaryLabelRoutes => routes
                        .arena
                        .refine_source_ordinary_labels(view, cancellation)?,
                    OrdinaryDetours => routes
                        .arena
                        .refine_source_ordinary_detours(view, cancellation)?,
                    OrdinaryFanLanes => {
                        let selected = routes.arena.view(view).edges.clone();
                        routes
                            .arena
                            .refine_source_ordinary_fan(view, &selected, cancellation)?;
                    }
                    LabeledLanes => routes.arena.refine_source_labeled_lanes(view)?,
                }
                routes.record_replacements();
            }
            if !routes.changed() {
                return Ok::<_, Error>(false);
            }
            let after =
                routes
                    .arena
                    .source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})?;
            routes.expose_original();
            let before =
                routes
                    .arena
                    .source_inspect(view, cancellation, EVALUATION_LIMIT as i64, |_| {})?;
            Ok(preserves_layout(&before, &after))
        }));

        let accepted = matches!(attempt, Ok(Ok(true)));
        if accepted {
            routes.install_replacements();
        }
        // Caller cancellation vetoes even an otherwise accepted edit.
        check_cancel(cancellation)?;
        routes.committed = accepted;
        Ok(())
    }
}

fn preserves_layout(before: &Inspection, after: &Inspection) -> bool {
    after.crossings <= before.crossings
        && after.interior_crossings <= before.interior_crossings
        && after.route_obstructions <= before.route_obstructions
        && after.text_occlusions <= before.text_occlusions
}

fn check_cancel(cancellation: Cancellation<'_>) -> Result<(), Error> {
    if cancellation.reason().is_some() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
struct OriginalRoute {
    slot: usize,
    original: Option<EdgeRoute>,
    working: Option<*const Point>,
    replacement: Option<EdgeRoute>,
    changed: bool,
}

struct SelectedRouteHeaders<'a> {
    arena: &'a mut GraphArena,
    routes: Vec<OriginalRoute>,
    original_exposed: bool,
    installed: bool,
    committed: bool,
}

impl<'a> SelectedRouteHeaders<'a> {
    fn capture(arena: &'a mut GraphArena, view: ViewId) -> Self {
        let edges = arena.view(view).edges.clone();
        let routes = edges
            .into_iter()
            .map(|slot| {
                let original = arena.edge_routes.remove(&slot);
                let working = original.as_ref().map(|points| {
                    let staged = points.clone();
                    let backing = staged.as_ptr();
                    arena.edge_routes.insert(slot, staged);
                    backing
                });
                OriginalRoute {
                    slot,
                    original,
                    working,
                    replacement: None,
                    changed: false,
                }
            })
            .collect();
        Self {
            arena,
            routes,
            original_exposed: false,
            installed: false,
            committed: false,
        }
    }

    fn record_replacements(&mut self) {
        // A later operation can allocate a different path at the address of
        // a working path released by an earlier operation.
        for route in &mut self.routes {
            route.changed |= route.working
                != self
                    .arena
                    .edge_routes
                    .get(&route.slot)
                    .map(|points| points.as_ptr());
        }
    }

    fn changed(&self) -> bool {
        self.routes.iter().any(|route| route.changed)
    }

    fn expose_original(&mut self) {
        if self.original_exposed {
            return;
        }
        for route in &mut self.routes {
            let staged = self.arena.edge_routes.remove(&route.slot);
            if route.changed {
                route.replacement = staged;
            }
            if let Some(original) = route.original.take() {
                self.arena.edge_routes.insert(route.slot, original);
            }
        }
        self.original_exposed = true;
    }

    fn install_replacements(&mut self) {
        self.expose_original();
        for route in &mut self.routes {
            if route.changed {
                route.original = self.arena.edge_routes.remove(&route.slot);
                if let Some(replacement) = route.replacement.take() {
                    self.arena.edge_routes.insert(route.slot, replacement);
                }
            }
        }
        self.installed = true;
    }
}

impl Drop for SelectedRouteHeaders<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        if !self.installed {
            self.expose_original();
            return;
        }
        for route in &mut self.routes {
            if route.changed {
                self.arena.edge_routes.remove(&route.slot);
                if let Some(original) = route.original.take() {
                    self.arena.edge_routes.insert(route.slot, original);
                }
            }
        }
    }
}
