// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/edge_length_session.go.

use super::{Geometry, NodeScoreOptions, Refinement, ScoredState, Work, from_units};
use crate::sizeless::sized_cost::{Bounds, obstruction::ObstructionBounds};
use crate::{Error, Point};

#[cfg(test)]
mod tests;

pub(super) struct PositionedTerms {
    dependencies: Vec<Vec<usize>>,
}

#[derive(Clone, Copy)]
pub(super) struct TermScore {
    value: f64,
    units: u64,
    region: ObstructionBounds,
}

struct Change {
    node: usize,
    before: Geometry,
    after: Geometry,
}

impl PositionedTerms {
    pub(super) fn new(refinement: &Refinement<'_>) -> Self {
        let peers = &refinement.adjacency;
        let dependencies = refinement
            .order
            .iter()
            .map(|&node| {
                // Edge length reads incident neighbors and Nears. Symmetry also
                // reads every immediate neighbor's own symmetry, at depth one.
                let mut reads = std::iter::once(node)
                    .chain(refinement.scorer.nears(node).iter().copied())
                    .chain(refinement.scorer.common_uncles(node).iter().copied())
                    .chain(refinement.scorer.incident_clusters(node).flat_map(|link| {
                        [Some(link.vessel), link.other_external]
                            .into_iter()
                            .flatten()
                    }))
                    .chain(peers[node].iter().copied())
                    .chain(
                        peers[node]
                            .iter()
                            .flat_map(|&peer| peers[peer].iter().copied()),
                    )
                    .collect::<Vec<_>>();
                refinement
                    .scorer
                    .add_positioned_frame_reads(node, &mut reads);
                reads.sort_unstable();
                reads.dedup();
                reads
            })
            .collect();
        Self { dependencies }
    }

    #[cfg(test)]
    pub(super) fn reusable_terms(&self, base: &ScoredState, geometry: &[Geometry]) -> usize {
        let changes = changed(&base.geometry, geometry);
        base.terms
            .as_ref()
            .expect("prepared node terms")
            .iter()
            .zip(&self.dependencies)
            .filter(|(term, deps)| !term.invalidated(deps, &changes))
            .count()
    }

    pub(super) fn evaluate(
        &self,
        refinement: &Refinement<'_>,
        geometry: &[Geometry],
        base: Option<&ScoredState>,
        options: NodeScoreOptions,
        work: &mut Work,
    ) -> Result<(f64, Vec<TermScore>), Error> {
        let changes = base.map_or_else(Vec::new, |base| changed(&base.geometry, geometry));
        let mut terms = Vec::with_capacity(refinement.order.len());
        let mut total = 0.0;
        for (index, (&node, deps)) in refinement.order.iter().zip(&self.dependencies).enumerate() {
            let unchanged = base
                .and_then(|base| base.terms.as_ref())
                .map(|terms| terms[index])
                .filter(|term| !term.invalidated(deps, &changes));
            let term = if let Some(term) = unchanged {
                work.add(from_units(term.units)?)?;
                term
            } else {
                let used = work.0.used();
                let value = refinement.graph_score_term(node, work, options)?;
                let region = refinement.scorer.incident_clusters(node).fold(
                    region(geometry, deps),
                    |region, cluster| {
                        let member = cluster.member_geometry(&refinement.nodes[cluster.vessel]);
                        region.including(ObstructionBounds::new(Some(Bounds::from(&member))))
                    },
                );
                TermScore {
                    value,
                    units: work.0.used() - used,
                    region,
                }
            };
            total += term.value;
            terms.push(term);
        }
        Ok((total, terms))
    }
}

fn changed(before: &[Geometry], after: &[Geometry]) -> Vec<Change> {
    before
        .iter()
        .zip(after)
        .enumerate()
        .filter_map(|(node, (&before, &after))| {
            (before != after).then_some(Change {
                node,
                before,
                after,
            })
        })
        .collect()
}

impl TermScore {
    fn invalidated(self, dependencies: &[usize], changes: &[Change]) -> bool {
        // A sibling skipped by the source's envelope before and after moving
        // cannot affect either the score or the order of successful matches.
        // Use the union of all direct dependencies to conservatively include
        // every obstruction scan that could be reached for this term.
        changes.iter().any(|change| {
            dependencies.binary_search(&change.node).is_ok()
                || !excluded(self.region, change.before)
                || !excluded(self.region, change.after)
        })
    }
}

fn region(geometry: &[Geometry], dependencies: &[usize]) -> ObstructionBounds {
    let mut bodies = dependencies.iter().map(|&node| {
        let [x, y, width, height] = geometry[node].map(f64::from_bits);
        ObstructionBounds::new(Some(Bounds::rectangle(Point { x, y }, width, height)))
    });
    let first = bodies.next().expect("a term always reads its own node");
    bodies.fold(first, ObstructionBounds::including)
}

fn excluded(region: ObstructionBounds, raw: Geometry) -> bool {
    let [x, y, width, height] = raw.map(f64::from_bits);
    region.excludes_geometry(Some(Point { x, y }), width, height)
}
