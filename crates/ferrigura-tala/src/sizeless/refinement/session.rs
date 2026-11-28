// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_session.go.

use super::{GraphScore, Refinement, Work};
use crate::{Error, NodeGeometry};

mod state;
mod terms;

#[cfg(test)]
mod tests;

use state::StateHash;
use terms::{FlatTerms, TermScore};

type Geometry = [u64; 4];

struct ScoredState {
    hash: u64,
    geometry: Vec<Geometry>,
    score: GraphScore,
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
    header: StateHash,
    incidence: Vec<Vec<i64>>,
    flat_terms: Option<FlatTerms>,
    base: Option<ScoredState>,
    trial: Option<ScoredState>,
}

impl EdgeLengthSession {
    pub(super) fn new(refinement: &Refinement<'_>) -> Self {
        let header = StateHash::header(
            0b101,
            [
                refinement.scorer.scoring_cell_size(),
                refinement.scorer.turn_cost(),
                0.0,
                refinement.crossing_cost,
            ],
        );
        let mut incidence = vec![Vec::new(); refinement.nodes.len()];
        for (edge, &[from, to]) in refinement.edges.iter().enumerate() {
            let id = i64::try_from(edge).expect("validated edge slot");
            incidence[from].push(id);
            if from != to {
                incidence[to].push(id);
            }
        }
        Self {
            header,
            incidence,
            flat_terms: refinement
                .scorer
                .has_flat_scoring_topology()
                .then(|| FlatTerms::new(refinement)),
            base: None,
            trial: None,
        }
    }

    pub(super) fn score_base(
        &mut self,
        refinement: &Refinement<'_>,
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.score(refinement, work, true)
    }

    pub(super) fn score_trial(
        &mut self,
        refinement: &Refinement<'_>,
        work: &mut Work,
    ) -> Result<f64, Error> {
        self.score(refinement, work, false)
    }

    fn score(
        &mut self,
        refinement: &Refinement<'_>,
        work: &mut Work,
        rebase: bool,
    ) -> Result<f64, Error> {
        let (hash, geometry) = self.state(&refinement.nodes);
        if let Some(base) = self
            .base
            .as_ref()
            .filter(|base| base.matches(hash, &geometry))
        {
            work.add(from_units(base.units)?)?;
            return Ok(base.score.edge_length);
        }
        if let Some(trial) = self
            .trial
            .as_ref()
            .filter(|trial| trial.matches(hash, &geometry))
        {
            work.add(from_units(trial.units)?)?;
            let score = trial.score.edge_length;
            if rebase {
                self.base = self.trial.take();
            }
            return Ok(score);
        }
        let used = work.0.used();
        let (score, terms) = if let Some(flat) = &self.flat_terms {
            let (score, terms) = flat.evaluate(refinement, &geometry, self.base.as_ref(), work)?;
            (score, Some(terms))
        } else {
            (refinement.graph_score(work, true)?, None)
        };
        let state = ScoredState {
            hash,
            geometry,
            score,
            units: work.0.used() - used,
            terms,
        };
        if rebase || self.base.is_none() {
            self.base = Some(state);
        } else {
            self.trial = Some(state);
        }
        Ok(score.edge_length)
    }

    pub(super) fn crossings(
        &self,
        refinement: &Refinement<'_>,
        work: &mut Work,
    ) -> Result<u32, Error> {
        let (hash, geometry) = self.state(&refinement.nodes);
        if let Some(state) = [&self.base, &self.trial]
            .into_iter()
            .flatten()
            .find(|state| state.matches(hash, &geometry))
        {
            refinement.charge_crossings(work)?;
            return Ok(state.score.crossings);
        }
        refinement.crossings(work)
    }

    fn state(&self, nodes: &[NodeGeometry]) -> (u64, Vec<Geometry>) {
        let geometry: Vec<_> = nodes
            .iter()
            .map(|node| [node.x, node.y, node.width, node.height].map(f64::to_bits))
            .collect();
        let mut hash = self.header;
        for (node, (&bits, edges)) in geometry.iter().zip(&self.incidence).enumerate() {
            hash = hash
                .node(
                    i64::try_from(node).expect("validated node slot"),
                    Some(bits),
                    edges.iter().copied(),
                )
                .expect("refinement nodes are positioned");
        }
        (hash.finish(std::iter::empty()), geometry)
    }
}

fn from_units(units: u64) -> Result<usize, Error> {
    usize::try_from(units).map_err(|_| Error::WorkLimit)
}
