// SPDX-License-Identifier: MPL-2.0

use serde::{Deserialize, Serialize};

use super::GraphArena;
use crate::layout_graph::{Direction, source_views::combine::proof::CombineSubgraphScenario};
use crate::limits::{CancelReason, Cancellation};
use crate::route_output::Anchor;
use crate::{Error, Point};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompoundRoutesScenario {
    before: DrawingInput,
    selected: DrawingInput,
    cancelled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DrawingInput {
    graph: CombineSubgraphScenario,
    edge_fixed: Vec<bool>,
    curves: Vec<bool>,
    unset_ids: bool,
    directions: Vec<(Option<usize>, Direction)>,
}

impl DrawingInput {
    fn arena(self) -> Result<GraphArena, Error> {
        let (mut arena, _) = self.graph.arena()?;
        let count = arena.ordered_graph.edges.len();
        if [self.curves.len(), self.edge_fixed.len()] != [count; 2] {
            return Err(Error::InvalidGraph);
        }
        for (slot, record) in arena.ordered_graph.edges.iter_mut().enumerate() {
            record.is_curve = self.curves[slot];
            if self.unset_ids {
                record.id = 0;
            }
            if let Some(state) = arena.edge_labels.get_mut(&slot) {
                state.fixed = self.edge_fixed[slot];
            }
        }
        let view = arena.root();
        arena.directions_mut(view).extend(self.directions);
        Ok(arena)
    }
}

#[derive(Serialize)]
struct Outcome {
    status: &'static str,
    intact: bool,
    result: Option<Drawing>,
}

#[derive(PartialEq, Serialize)]
struct Drawing {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
}

#[derive(PartialEq, Serialize)]
struct Node {
    position: Option<[String; 2]>,
    size: [String; 2],
    caption: Option<i8>,
    icon: Option<i8>,
    fixed: [bool; 2],
}

#[derive(PartialEq, Serialize)]
struct Edge {
    route: Vec<[String; 2]>,
    curve: bool,
    label: Option<Anchor>,
    percentage: String,
    fixed: bool,
}

impl Drawing {
    fn read(arena: &GraphArena) -> Self {
        let view = arena.view(arena.root());
        Self {
            nodes: view
                .nodes
                .iter()
                .map(|&slot| {
                    let body = &arena.ordered_graph.nodes[slot];
                    Node {
                        position: arena.node_state[slot].top_left.map(point),
                        size: [body.width, body.height].map(bits),
                        caption: arena.label_position(slot),
                        icon: arena.icon_position(slot),
                        fixed: [
                            body.packing_decoration.label_position_fixed,
                            body.packing_decoration.icon_position_fixed,
                        ],
                    }
                })
                .collect(),
            edges: view
                .edges
                .iter()
                .map(|&slot| {
                    let state = arena.edge_labels.get(&slot).copied().unwrap_or_default();
                    Edge {
                        route: arena
                            .edge_routes
                            .get(&slot)
                            .map_or(&[][..], |points| points.as_slice())
                            .iter()
                            .copied()
                            .map(point)
                            .collect(),
                        curve: arena.ordered_graph.edges[slot].is_curve,
                        label: state.anchor,
                        percentage: bits(state.percentage),
                        fixed: state.fixed,
                    }
                })
                .collect(),
        }
    }
}

/// Observes compound route preservation on an ordinary and selected drawing.
/// # Errors
/// Returns an error for invalid witness inputs.
pub fn source_compound_routes_checkpoints(
    cases: Vec<CompoundRoutesScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(case: CompoundRoutesScenario) -> Result<Outcome, Error> {
    let before = case.before.arena()?;
    let selected = case.selected.arena()?;
    let original = [Drawing::read(&before), Drawing::read(&selected)];
    let cancelled = || case.cancelled.then_some(CancelReason::Cancelled);
    let result = before.preserve_source_compound_routes(&selected, Cancellation::Poll(&cancelled));
    let intact = original == [Drawing::read(&before), Drawing::read(&selected)];
    let (status, result) = match result {
        Ok(result) => ("ok", Some(Drawing::read(&result))),
        Err(Error::Cancelled) => ("cancelled", None),
        Err(error) => return Err(error),
    };
    Ok(Outcome {
        status,
        intact,
        result,
    })
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn point(point: Point) -> [String; 2] {
    [point.x, point.y].map(bits)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[derive(Deserialize)]
    struct Reference {
        name: String,
        input: CompoundRoutesScenario,
        expected: Value,
    }

    #[test]
    fn source_compound_refinement_preserves_selected_external_routes_and_curves() {
        let fixtures: Vec<Reference> =
            serde_json::from_str(include_str!("testdata/selected-external-routes.json")).unwrap();
        assert_eq!(fixtures.len(), 2);
        for fixture in fixtures {
            let name = fixture.name;
            let before = fixture.input.before.arena().unwrap();
            let selected = fixture.input.selected.arena().unwrap();
            let original = Drawing::read(&before);
            let immutable = Drawing::read(&selected);
            let refined = before
                .preserve_source_compound_routes(&selected, Cancellation::None)
                .unwrap();
            let result = Drawing::read(&refined);
            assert!(original == Drawing::read(&before));
            assert!(immutable == Drawing::read(&selected));
            assert!(immutable.nodes == result.nodes, "{name}");
            for (original, after) in immutable.edges[4..].iter().zip(&result.edges[4..]) {
                assert_eq!(original.route, after.route, "{name}");
                assert_eq!(original.curve, after.curve, "{name}");
            }
            let receipt = Outcome {
                status: "ok",
                intact: true,
                result: Some(result),
            };
            assert_eq!(
                serde_json::to_value(receipt).unwrap(),
                fixture.expected,
                "{name}"
            );
        }
    }
}
