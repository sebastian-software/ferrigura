// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/coordinator.go.

use super::{
    Error, GraphArena, HashMap, HashSet, SourceOvgBuild, SourceRouteGuard, SourceTreeRoute,
    TreeVisibility, ViewId,
};

impl GraphArena {
    /// Identifies the prepared tree branches to reopen for alternate caption
    /// ports. The caller retains all original ready routes as fallback.
    pub(crate) fn source_tree_annotation_candidates(
        &self,
        view: ViewId,
        visibility: &impl TreeVisibility,
        tree_routes: &[SourceTreeRoute],
        ready_route_count: usize,
        work: &mut SourceOvgBuild<'_>,
        stage: &mut SourceRouteGuard<'_>,
    ) -> Result<HashSet<usize>, Error> {
        let mut counts = HashMap::new();
        for parent in tree_routes
            .iter()
            .filter_map(|route| route.parent_annotation)
        {
            *counts.entry(parent).or_insert(0) += 1;
        }
        let mut competing = false;
        for (&parent, count) in &mut counts {
            work.step(stage)?;
            if *count > visibility.ports(parent).len() {
                *count = 0;
            } else if *count > 1 {
                competing = true;
            }
        }
        if !competing || ready_route_count != self.view(view).edges.len() {
            return Ok(HashSet::new());
        }
        // The source pass checks every prepared route, including any loop with
        // no annotated parent. Loops are interleaved by the route coordinator.
        for _ in 0..ready_route_count {
            work.step(stage)?;
        }
        Ok(tree_routes
            .iter()
            .filter(|route| {
                route
                    .parent_annotation
                    .is_some_and(|parent| counts[&parent] > 1)
            })
            .map(|route| route.edge)
            .collect())
    }
}
