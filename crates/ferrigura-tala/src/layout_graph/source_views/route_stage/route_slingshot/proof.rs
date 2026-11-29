// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::super::{
    SourceRouteGuard,
    ovg::{OvgBuildLimits, SourceOvgBuild},
};
use super::*;
use crate::layout_graph::source_trees::{TreePreprocessInput, source_fixture};
use crate::limits::Cancellation;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSlingshotScenario {
    graph: TreePreprocessInput,
    edge: usize,
    limit: usize,
    cancel_at: usize,
    #[serde(default)]
    table_column: bool,
}

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    path: Vec<[String; 2]>,
    ports: Option<[[String; 2]; 2]>,
    distance: String,
    work: usize,
    polls: usize,
}

/// Observes the Slingshot search over a real source visibility build.
///
/// # Errors
/// Returns an error if the placed graph fixture is malformed.
pub fn source_slingshot_checkpoints(
    input: Vec<SourceSlingshotScenario>,
) -> Result<impl Serialize, Error> {
    input
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceSlingshotScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    let mut stage = SourceRouteGuard::new(Cancellation::None, 610_000_000)?;
    let mut build = SourceOvgBuild::new(Cancellation::None, OvgBuildLimits::default(), &stage)?;
    let crossing_cost = arena.source_crossing_cost(view);
    let turn_cost = arena.source_turn_cost(view);
    let ovg = arena.build_source_ovg(view, &[], &mut build, &mut stage)?;
    if input.table_column {
        arena.edge_columns.insert(input.edge, [Some(0), None]);
    }
    let search = SourceSlingshot {
        arena: &arena,
        view,
        ovg: &ovg,
        crossing_cost,
        turn_cost,
    };
    let mut work = ObserveWork {
        limit: input.limit,
        cancel_at: input.cancel_at,
        polls: Cell::new(0),
        used: 0,
    };
    let mut history = EmptyHistory;
    let result = search.search(input.edge, &mut history, &mut work);
    let (status, result) = match result {
        Ok(path) => ("ok", path),
        Err(Error::Cancelled) => ("cancelled", SlingshotResult::empty(0.0)),
        Err(Error::WorkLimit) => ("limit", SlingshotResult::empty(0.0)),
        Err(other) => return Err(other),
    };
    let path: Vec<_> = result
        .vertices
        .into_iter()
        .map(|vertex| point(ovg.point(vertex)))
        .collect();
    let ports = if path.len() >= 4 {
        Some([path[1].clone(), path[path.len() - 2].clone()])
    } else {
        None
    };
    Ok(Observation {
        status,
        path,
        ports,
        distance: bits(result.distance),
        work: work.used,
        polls: work.polls.get(),
    })
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn point(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}

// The fixture uses a synthetic Go context with only Err polls and subtracts
// the independently validated work of constructing the searcher.
struct ObserveWork {
    limit: usize,
    cancel_at: usize,
    polls: Cell<usize>,
    used: usize,
}

impl RouteScan for ObserveWork {
    fn add(&mut self, amount: usize) -> Result<(), Error> {
        if amount > self.limit - self.used {
            self.check()?;
            return Err(Error::WorkLimit);
        }
        self.used += amount;
        self.check()
    }

    fn step(&mut self) -> Result<(), Error> {
        self.check()?;
        if self.used == self.limit {
            self.check()?;
            return Err(Error::WorkLimit);
        }
        self.used += 1;
        Ok(())
    }

    fn check(&self) -> Result<(), Error> {
        let count = self.polls.get() + 1;
        self.polls.set(count);
        if self.cancel_at != 0 && count >= self.cancel_at {
            return Err(Error::Cancelled);
        }
        Ok(())
    }
}

impl SlingshotWork for ObserveWork {
    fn bind(&mut self) -> Result<(), Error> {
        self.check()
    }
}

// A freshly constructed router with no existing routes has empty overlap
// indexes. Its undirected overlap policy still makes ten add(0) polls.
struct EmptyHistory;

impl SlingshotHistory<ObserveWork> for EmptyHistory {
    fn len(&self) -> usize {
        0
    }

    fn route(&self, _index: usize) -> SlingshotExisting<'_> {
        unreachable!("empty route inventory")
    }

    fn occupied(
        &mut self,
        _search: &SourceSlingshot<'_>,
        _edge: usize,
        _vertices: [usize; 2],
        work: &mut ObserveWork,
    ) -> Result<bool, Error> {
        for _ in 0..10 {
            work.add(0)?;
        }
        work.check()?;
        Ok(false)
    }

    fn crossed(
        &mut self,
        _search: &SourceSlingshot<'_>,
        _vertices: [usize; 2],
        _work: &mut ObserveWork,
    ) -> Result<bool, Error> {
        Ok(false)
    }

    fn arrowhead_penalty(
        &mut self,
        _search: &SourceSlingshot<'_>,
        _edge: usize,
        _path: &[usize],
        _work: &mut ObserveWork,
    ) -> Result<f64, Error> {
        Err(Error::InvalidGraph)
    }
}
