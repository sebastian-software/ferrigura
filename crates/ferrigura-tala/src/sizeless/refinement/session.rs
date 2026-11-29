// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_session.go.

use super::{NodeScoreOptions, Refinement, Work};
use crate::limits::Cancellation;
use crate::sizeless::sized_cost::clusters::ClusterScoringGeometry;
use crate::{Error, NodeGeometry};

mod cache;
mod crossings;
#[cfg(test)]
mod state;
mod terms;
pub(super) mod workers;

#[cfg(test)]
mod tests;

use crate::layout_graph::scoring_hash::StateHash;
pub(super) use cache::PlacementCostCache;
use crossings::{CrossingSnapshot, IncrementalCrossings};
use terms::{PositionedTerms, TermScore};

type Geometry = [u64; 4];

struct ScoredState {
    hash: u64,
    geometry: Vec<Geometry>,
    cluster_geometry: Vec<Option<ClusterScoringGeometry>>,
    score: f64,
    crossings: CrossingSnapshot,
    units: u64,
    terms: Option<Vec<TermScore>>,
}

impl ScoredState {
    fn matches(&self, hash: u64, geometry: &[Geometry]) -> bool {
        self.hash == hash && self.geometry == geometry
    }
}

/// A baseline and the most recent trial for one fixed topology and score mode.
/// Swap and equidistance only move or resize existing boxes during the session.
pub(super) struct EdgeLengthSession {
    hash_prefix: Vec<StateHash>,
    options: NodeScoreOptions,
    topology: Option<SessionTopology>,
    base: Option<ScoredState>,
    trial: Option<ScoredState>,
}

struct SessionTopology {
    positioned_terms: Option<PositionedTerms>,
    crossings: IncrementalCrossings,
}

impl EdgeLengthSession {
    pub(super) fn new(refinement: &Refinement<'_>) -> Self {
        Self::with_options(refinement, NodeScoreOptions::sized(true))
    }

    pub(super) fn with_options(refinement: &Refinement<'_>, options: NodeScoreOptions) -> Self {
        Self {
            hash_prefix: vec![refinement.edge_length_options_header(options)],
            options,
            topology: None,
            base: None,
            trial: None,
        }
    }

    fn topology(&mut self, refinement: &Refinement<'_>) -> &SessionTopology {
        self.topology.get_or_insert_with(|| SessionTopology {
            positioned_terms: refinement
                .scorer
                .has_positioned_scoring_topology()
                .then(|| PositionedTerms::new(refinement)),
            crossings: IncrementalCrossings::new(refinement),
        })
    }

    pub(super) fn score_base(
        &mut self,
        refinement: &Refinement<'_>,
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.score(refinement, work, true, Cancellation::None)
    }

    pub(super) fn score_trial(
        &mut self,
        refinement: &Refinement<'_>,
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.score(refinement, work, false, Cancellation::None)
    }

    fn score(
        &mut self,
        refinement: &Refinement<'_>,
        work: &mut Work,
        rebase: bool,
        cancellation: Cancellation<'_>,
    ) -> Result<f64, Error> {
        if !self.options.include_sizes
            || matches!(cancellation, Cancellation::Poll(_))
            || !refinement.routing_costs_ready()
        {
            return refinement.score_with_options(work, self.options, cancellation);
        }
        let header = refinement.edge_length_options_header(self.options);
        if self.hash_prefix[0] != header {
            self.hash_prefix = vec![header];
            self.topology = None;
            self.base = None;
            self.trial = None;
        }
        self.topology(refinement);
        let topology = self
            .topology
            .as_ref()
            .expect("initialized scoring topology");
        let (hash, geometry, first_changed) = self.state(refinement);
        let cached = refinement.edge_length_cache.get(hash);
        if let Some(base) = self
            .base
            .as_ref()
            .filter(|base| base.matches(hash, &geometry))
        {
            work.add(from_units(base.units)?)?;
            return Ok(cached.map_or(base.score, |cost| cost.value));
        }
        if let Some(trial) = self
            .trial
            .as_ref()
            .filter(|trial| trial.matches(hash, &geometry))
        {
            work.add(from_units(trial.units)?)?;
            let score = cached.map_or(trial.score, |cost| cost.value);
            if rebase {
                refinement.edge_length_cache.update_prefix(
                    &mut self.hash_prefix,
                    first_changed,
                    &geometry,
                );
                self.base = self.trial.take();
            }
            return Ok(score);
        }
        if let Some(cached) = cached.filter(|_| !rebase) {
            work.add(from_units(cached.units)?)?;
            return Ok(cached.value);
        }
        let used = work.0.used();
        let cluster_geometry = refinement.scorer.cluster_geometry();
        let term_base = self
            .base
            .as_ref()
            .filter(|base| base.cluster_geometry == cluster_geometry);
        let (sum, terms) = if let Some(positioned) = &topology.positioned_terms {
            let (sum, terms) =
                positioned.evaluate(refinement, &geometry, term_base, self.options, work)?;
            (sum, Some(terms))
        } else {
            (refinement.graph_score_sum(work, self.options)?, None)
        };
        let crossings =
            topology
                .crossings
                .evaluate(refinement, self.base.as_ref(), &geometry, work)?;
        let score = refinement
            .finish_graph_score(sum, crossings.count)
            .edge_length;
        let state = ScoredState {
            hash,
            geometry,
            cluster_geometry,
            score,
            crossings,
            units: work.0.used() - used,
            terms,
        };
        let value = cached.map_or_else(
            || {
                refinement.edge_length_cache.store(hash, score, state.units);
                score
            },
            |cached| cached.value,
        );
        if rebase || self.base.is_none() {
            refinement.edge_length_cache.update_prefix(
                &mut self.hash_prefix,
                first_changed,
                &state.geometry,
            );
            self.base = Some(state);
        } else {
            self.trial = Some(state);
        }
        Ok(value)
    }

    pub(super) fn crossings(
        &self,
        refinement: &Refinement<'_>,
        work: &mut Work,
    ) -> Result<u32, Error> {
        if let Some(state) = [&self.base, &self.trial]
            .into_iter()
            .flatten()
            .find(|state| {
                state
                    .geometry
                    .iter()
                    .copied()
                    .eq(refinement.nodes.iter().map(geometry_bits))
            })
        {
            refinement.charge_crossings(work)?;
            return Ok(state.crossings.count);
        }
        let (Some(base), Some(topology)) = (&self.base, &self.topology) else {
            return refinement.crossings(work);
        };
        let geometry: Vec<_> = refinement.nodes.iter().map(geometry_bits).collect();
        Ok(topology
            .crossings
            .evaluate(refinement, Some(base), &geometry, work)?
            .count)
    }

    fn state(&self, refinement: &Refinement<'_>) -> (u64, Vec<Geometry>, usize) {
        let geometry: Vec<_> = refinement.nodes.iter().map(geometry_bits).collect();
        let first_changed = self.base.as_ref().map_or(0, |base| {
            base.geometry
                .iter()
                .zip(&geometry)
                .take_while(|(before, after)| before == after)
                .count()
        });
        let hash = refinement.edge_length_cache.resume_key(
            self.hash_prefix[first_changed],
            first_changed,
            geometry[first_changed..].iter().copied(),
        );
        (hash, geometry, first_changed)
    }
}

impl Refinement<'_> {
    #[cfg(test)]
    pub(super) fn edge_length_header(&self, penalize_direction: bool) -> StateHash {
        self.edge_length_options_header(NodeScoreOptions::sized(penalize_direction))
    }

    fn cached_crossing_cost(&self) -> f64 {
        if self.crossing_cost_used.get() {
            self.crossing_cost
        } else {
            0.0
        }
    }

    fn routing_costs_ready(&self) -> bool {
        self.scorer.cached_turn_cost() != 0.0 && self.cached_crossing_cost() != 0.0
    }

    pub(super) fn edge_length_options_header(&self, options: NodeScoreOptions) -> StateHash {
        StateHash::header(
            u8::from(options.include_sizes)
                | (u8::from(options.enforce_gap) << 1)
                | (u8::from(options.penalize_direction) << 2),
            [
                self.scorer.scoring_cell_size(),
                self.scorer.cached_turn_cost(),
                self.non_center_port_cost.get(),
                self.cached_crossing_cost(),
            ],
        )
    }
}

fn geometry_bits(node: &NodeGeometry) -> Geometry {
    [node.x, node.y, node.width, node.height].map(f64::to_bits)
}

pub(super) fn from_units(units: u64) -> Result<usize, Error> {
    usize::try_from(units).map_err(|_| Error::WorkLimit)
}
