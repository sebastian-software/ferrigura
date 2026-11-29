// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/step_grouping_test.go.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::AuthoredPositionedGraph;
use crate::layout_graph::{AuthoredPaintState, paint_alpha_bounds};
use crate::{Error, Options, Point};

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum SourceAuthoredPaintScenario {
    Alpha {
        values: Vec<Option<String>>,
    },
    Board {
        previous: Box<AuthoredPositionedGraph>,
        current: Box<AuthoredPositionedGraph>,
    },
    Layout {
        input: Box<AuthoredPositionedGraph>,
        seed: i64,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LayoutObservation {
    boxes: Vec<[f64; 4]>,
    label_positions: Vec<Option<i8>>,
    paint: Vec<AuthoredPaintState>,
    edge_order: Vec<usize>,
    routes: Vec<Vec<Option<Point>>>,
}

/// Observes alpha bounds and the native authored layout's paint metadata.
///
/// # Errors
/// Returns an error if the native authored layout or projection cannot complete.
pub fn source_authored_paint_checkpoints(
    inputs: Vec<SourceAuthoredPaintScenario>,
) -> Result<Vec<Value>, Error> {
    inputs.into_iter().map(observe).collect()
}

fn observe(input: SourceAuthoredPaintScenario) -> Result<Value, Error> {
    match input {
        SourceAuthoredPaintScenario::Alpha { values } => Ok(json!(
            values
                .iter()
                .map(|value| paint_alpha_bounds(value.as_deref()))
                .collect::<Vec<_>>()
        )),
        SourceAuthoredPaintScenario::Board {
            previous,
            mut current,
        } => {
            let aligned = current.continue_board(&previous, crate::limits::Cancellation::None)?;
            let boxes: Vec<_> = current
                .objects
                .iter()
                .map(|object| {
                    object
                        .geometry
                        .as_ref()
                        .and_then(|geometry| geometry.board_box())
                })
                .collect();
            Ok(json!({ "aligned": aligned, "boxes": boxes }))
        }
        SourceAuthoredPaintScenario::Layout { mut input, seed } => {
            input.layout(
                None,
                &Options {
                    seeds: Some(vec![seed]),
                    ..Default::default()
                },
                || false,
            )?;
            let theme = input.source_theme();
            let objects: Vec<_> = (0..input.objects.len())
                .map(|slot| input.object_layout(slot))
                .collect::<Option<_>>()
                .ok_or(Error::InvalidGraph)?;
            let boxes = objects
                .iter()
                .map(|object| {
                    let [x, y] = object.top_left.ok_or(Error::InvalidGraph)?;
                    let [w, h] = object.size.ok_or(Error::InvalidGraph)?;
                    Ok([x, y, w, h])
                })
                .collect::<Result<Vec<_>, _>>()?;
            let label_positions = objects.iter().map(|object| object.label_position).collect();
            let paint = input
                .objects
                .iter()
                .zip(&input.graph.nodes)
                .filter_map(|(object, node)| {
                    let geometry = object.geometry.as_ref()?;
                    (geometry.board_shape() == "step")
                        .then(|| geometry.paint_state(theme, node.is_group))
                })
                .collect();
            let edge_order: Vec<_> = input
                .edge_order
                .iter()
                .flatten()
                .copied()
                .flatten()
                .collect();
            let routes = edge_order
                .iter()
                .map(|&slot| input.edge_route(slot).map(|edge| edge.points))
                .collect::<Option<_>>()
                .ok_or(Error::InvalidGraph)?;
            serde_json::to_value(LayoutObservation {
                boxes,
                label_positions,
                paint,
                edge_order,
                routes,
            })
            .map_err(|_| Error::InvalidGraph)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct GoCase {
        name: String,
        input: SourceAuthoredPaintScenario,
        expected: Value,
    }

    fn compare(prefix: &str) -> Vec<Value> {
        let cases: Vec<GoCase> = serde_json::from_str(include_str!("paint-pinned.json")).unwrap();
        cases
            .into_iter()
            .filter(|case| case.name.starts_with(prefix))
            .map(|case| {
                let observed = observe(case.input).unwrap();
                assert_eq!(
                    numbers(observed.clone()),
                    numbers(case.expected),
                    "{}",
                    case.name
                );
                observed
            })
            .collect()
    }

    fn numbers(value: Value) -> Value {
        match value {
            Value::Number(n) => json!(n.as_f64().unwrap()),
            Value::Array(values) => Value::Array(values.into_iter().map(numbers).collect()),
            Value::Object(values) => Value::Object(
                values
                    .into_iter()
                    .map(|(key, value)| (key, numbers(value)))
                    .collect(),
            ),
            value => value,
        }
    }

    #[test]
    fn authored_paints_match_the_source_alpha_bounds() {
        let cases = compare("TestPilotSourceCSSPaintAlpha");
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0].as_array().unwrap().len(), 87);
    }

    #[test]
    fn board_anchors_respect_css_alpha_and_actual_subpixel_outlines() {
        let cases = compare("TestPilotSourceBoardCSS");
        assert_eq!(cases.len(), 4);
    }

    #[test]
    fn theme_paper_keeps_transparent_step_wedges_fused_in_both_scopes() {
        let cases = compare("TestThemePaperPreservesOtherwiseTransparentWedge");
        let steps: Vec<_> = cases
            .iter()
            .filter(|case| case["paint"].as_array().is_some_and(|p| !p.is_empty()))
            .collect();
        assert_eq!(steps.len(), 2);
        for board in steps {
            assert_eq!(board["edgeOrder"], json!([]));
            assert!(
                board["paint"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|step| step["fillPattern"] == "paper")
            );
        }
    }

    #[test]
    fn subpixel_stroke_keeps_the_step_transition_fused() {
        let cases = compare("TestSubpixelStepOutlineStillShowsTransition");
        let subpixel: Vec<_> = cases
            .iter()
            .filter(|case| {
                let step = &case["paint"][1];
                step["strokeWidth"] == 0
                    && step["strokeWidthOffset"]
                        .as_f64()
                        .is_some_and(|offset| offset > 0.0 && offset < 1.0)
            })
            .collect();
        assert!(!subpixel.is_empty());
        for frame in subpixel {
            assert_eq!(frame["edgeOrder"], json!([]));
        }
    }
}
