// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/guard.go.

use crate::Error;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::layout_graph::LayoutGraph;
#[cfg(any(test, feature = "oracle-probes"))]
use crate::limits::MAX_TOPOLOGY_DEPTH;
use crate::limits::{Cancellation, WorkError, WorkErrorKind, WorkGuard};

pub(crate) const MAX_WORK: i64 = 50_000_000;

pub(crate) struct LabelWork<'a> {
    guard: WorkGuard<'a>,
    limit: i64,
}

impl<'a> LabelWork<'a> {
    pub(super) fn new(cancellation: Cancellation<'a>, limit: i64) -> Result<Self, Error> {
        Self::for_stage(cancellation, "PlaceLabels", limit)
    }

    pub(crate) fn for_stage(
        cancellation: Cancellation<'a>,
        stage: &'static str,
        limit: i64,
    ) -> Result<Self, Error> {
        // The label stage checks at the error-poll stride for both cancellation sources.
        let cancellation = match cancellation {
            Cancellation::Signal(check) => Cancellation::Poll(check),
            cancellation => cancellation,
        };
        let guard = WorkGuard::new(cancellation, stage, limit).map_err(work_error)?;
        Ok(Self { guard, limit })
    }

    pub(crate) fn add(&mut self, units: usize) -> Result<(), Error> {
        let Ok(units) = i64::try_from(units) else {
            self.finish()?;
            return Err(Error::WorkLimit);
        };
        let used = self.guard.used();
        if used < 0 || used > self.limit || units > self.limit - used {
            self.finish()?;
            return Err(Error::WorkLimit);
        }
        if units == 0 {
            return self.finish();
        }
        self.guard.add(units).map_err(work_error)
    }

    pub(crate) fn used(&self) -> i64 {
        self.guard.used()
    }

    pub(crate) fn finish(&self) -> Result<(), Error> {
        self.guard.finish().map_err(work_error)
    }

    pub(crate) fn repair_scope(&self) -> Self {
        let mut repair = Self {
            guard: self.guard.clone(),
            limit: self.limit,
        };
        repair.restrict_repair();
        repair
    }

    pub(crate) fn accept_repair(&mut self, work: Self) {
        self.guard = work.guard;
        self.guard.set_limit(self.limit);
    }

    /// Limits the optional repair while preserving the initial placement.
    pub(crate) fn restrict_repair(&mut self) {
        self.limit = self
            .limit
            .min(self.guard.used().saturating_add(MAX_WORK / 100));
        self.guard.set_limit(self.limit);
    }
}

fn work_error(error: WorkError) -> Error {
    match error.kind {
        WorkErrorKind::Cancelled(_) => Error::Cancelled,
        WorkErrorKind::Limit(_) => Error::WorkLimit,
        _ => Error::InvalidGraph,
    }
}

#[cfg(any(test, feature = "oracle-probes"))]
pub(super) fn is_descendant_of(
    graph: &LayoutGraph,
    descendant: usize,
    ancestor: usize,
    work: &mut LabelWork<'_>,
) -> Result<bool, Error> {
    let mut depth = 0;
    graph.guarded_descendant_of(descendant, ancestor, |node| {
        let Some(index) = node else {
            return Ok(());
        };
        if index == ancestor {
            return Ok(());
        }
        if depth == MAX_TOPOLOGY_DEPTH {
            return Err(Error::WorkLimit);
        }
        if graph.nodes.get(index).is_none() {
            return Err(Error::InvalidGraph);
        }
        depth += 1;
        work.add(1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_ancestry_accepts_exact_maximum_depth() {
        use crate::{Graph, Node};

        let graph = LayoutGraph::translate(&Graph {
            direction: None,
            nodes: (0..=MAX_TOPOLOGY_DEPTH)
                .map(|node| Node {
                    id: node.to_string(),
                    parent_id: (node > 0 && node < MAX_TOPOLOGY_DEPTH)
                        .then(|| (node - 1).to_string()),
                    direction: None,
                    is_group: node < MAX_TOPOLOGY_DEPTH - 1,
                    shape: "rect".into(),
                    width: 10.0,
                    height: 10.0,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: vec![],
        })
        .unwrap();
        let mut work = LabelWork::new(Cancellation::None, MAX_WORK).unwrap();
        assert_eq!(
            is_descendant_of(
                &graph,
                MAX_TOPOLOGY_DEPTH - 1,
                MAX_TOPOLOGY_DEPTH,
                &mut work
            ),
            Ok(false)
        );
        assert_eq!(
            is_descendant_of(&graph, MAX_TOPOLOGY_DEPTH - 1, 0, &mut work),
            Ok(true)
        );
    }

    #[test]
    fn label_work_guard_rejects_overflow() {
        let mut work = LabelWork::new(Cancellation::None, i64::MAX).unwrap();
        work.guard.add(i64::MAX - 1).unwrap();
        assert_eq!(work.add(2), Err(Error::WorkLimit));
        assert_eq!(work.add(1), Ok(()));
        assert_eq!(work.add(1), Err(Error::WorkLimit));
    }
}
