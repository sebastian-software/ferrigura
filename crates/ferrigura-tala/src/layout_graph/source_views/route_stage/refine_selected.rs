// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/selected_routes.go.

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
mod proof;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectedRefinement {
    HierarchyCorridors,
    HierarchyFanPorts,
    OrdinaryLabelRoutes,
    OrdinaryDetours,
    OrdinaryFanLanes,
    LabeledLanes,
}

/// Missing lower operations are explicit during the mechanical port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectedRefinementOutcome {
    Complete,
    Missing(SelectedRefinement),
}

impl GraphArena {
    pub(crate) fn refine_source_selected_routes(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
    ) -> Result<SelectedRefinementOutcome, Error> {
        self.refine_source_selected_routes_observed(view, cancellation, |_| {})
    }

    fn refine_source_selected_routes_observed(
        &mut self,
        view: ViewId,
        cancellation: Cancellation<'_>,
        mut observe: impl FnMut(SelectedRefinement),
    ) -> Result<SelectedRefinementOutcome, Error> {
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
                let completed = match operation {
                    LabeledLanes => {
                        routes.arena.refine_source_labeled_lanes(view)?;
                        true
                    }
                    _ => routes.arena.run_selected_refinement_admission(
                        view,
                        operation,
                        cancellation,
                    )?,
                };
                if !completed {
                    return Ok::<_, Error>(Attempt::Missing(operation));
                }
            }
            if !routes.changed() {
                return Ok(Attempt::Rejected);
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
            Ok(if preserves_layout(&before, &after) {
                Attempt::Accepted
            } else {
                Attempt::Rejected
            })
        }));

        if matches!(attempt, Ok(Ok(Attempt::Accepted))) {
            routes.install_replacements();
        }

        // The final caller check is made for a successful pass, an optional
        // failure, and a panic. A cancellation vetoes even accepted geometry.
        check_cancel(cancellation)?;
        match attempt {
            Ok(Ok(Attempt::Accepted)) => {
                routes.committed = true;
                Ok(SelectedRefinementOutcome::Complete)
            }
            Ok(Ok(Attempt::Missing(operation))) => {
                Ok(SelectedRefinementOutcome::Missing(operation))
            }
            _ => Ok(SelectedRefinementOutcome::Complete),
        }
    }
}

enum Attempt {
    Accepted,
    Rejected,
    Missing(SelectedRefinement),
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
    original: Option<Vec<Point>>,
    working: Option<*const Point>,
    replacement: Option<Option<Vec<Point>>>,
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
                    let mut staged = Vec::with_capacity(points.capacity());
                    staged.extend_from_slice(points);
                    let backing = staged.as_ptr();
                    arena.edge_routes.insert(slot, staged);
                    backing
                });
                OriginalRoute {
                    slot,
                    original,
                    working,
                    replacement: None,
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

    fn changed(&self) -> bool {
        self.routes
            .iter()
            .any(|route| route.working != self.arena.edge_routes.get(&route.slot).map(Vec::as_ptr))
    }

    fn expose_original(&mut self) {
        if self.original_exposed {
            return;
        }
        for route in &mut self.routes {
            let staged = self.arena.edge_routes.remove(&route.slot);
            if route.working != staged.as_ref().map(Vec::as_ptr) {
                route.replacement = Some(staged);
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
            if let Some(replacement) = route.replacement.take() {
                route.original = self.arena.edge_routes.remove(&route.slot);
                if let Some(replacement) = replacement {
                    self.arena.edge_routes.insert(route.slot, replacement);
                }
                // Keep the original header even when it is absent.
                route.replacement = Some(None);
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
            if route.replacement.is_some() {
                self.arena.edge_routes.remove(&route.slot);
                if let Some(original) = route.original.take() {
                    self.arena.edge_routes.insert(route.slot, original);
                }
            }
        }
    }
}
