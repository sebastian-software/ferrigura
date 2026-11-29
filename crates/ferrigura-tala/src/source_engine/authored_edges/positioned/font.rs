// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/prescale_font_test.go.

use serde::{Deserialize, Serialize};

use super::AuthoredPositionedGraph;
use crate::{Error, Options, Point};

const REPEATED: &str = "TestRepeatedLayoutKeepsAutomaticFontsAdjustable/";

#[derive(Deserialize)]
pub struct SourceAuthoredFontScenario {
    name: String,
    input: AuthoredPositionedGraph,
    seed: i64,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct FontObservation {
    raw: Option<String>,
    automatic: bool,
    preserved: bool,
    #[serde(rename = "box")]
    body: [f64; 4],
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
struct Observation {
    fonts: Vec<FontObservation>,
    routes: Vec<Vec<Option<Point>>>,
}

/// Observes authored fonts over initial and repeated native layout calls.
///
/// # Errors
/// Returns invalid proof inputs or a native graph layout error.
pub fn source_authored_font_checkpoints(
    scenarios: Vec<SourceAuthoredFontScenario>,
) -> Result<impl Serialize, Error> {
    observe(scenarios)
}

fn observe(scenarios: Vec<SourceAuthoredFontScenario>) -> Result<Vec<Observation>, Error> {
    let mut scenarios = scenarios.into_iter();
    let mut outputs = Vec::new();
    while let Some(SourceAuthoredFontScenario {
        name,
        mut input,
        seed,
    }) = scenarios.next()
    {
        outputs.push(layout(&mut input, seed)?);
        let Some(repeated) = name.strip_prefix(REPEATED) else {
            continue;
        };
        let mut next = scenarios.next().ok_or(Error::InvalidGraph)?;
        if next.name != name {
            return Err(Error::InvalidGraph);
        }
        let (edit, reload) = repeated.split_once('/').ok_or(Error::InvalidGraph)?;
        edit_font(&mut input, edit)?;
        for slot in 0..input.objects.len() {
            let actual = input.object_layout(slot).ok_or(Error::InvalidGraph)?;
            let captured = next.input.object_layout(slot).ok_or(Error::InvalidGraph)?;
            if actual.font_size != captured.font_size
                || actual.layout_font_size != captured.layout_font_size
            {
                return Err(Error::InvalidGraph);
            }
        }
        if reload == "serialized=true" {
            // The Go graph serializer restores only genuinely automatic font markers.
            // Decode its graph at the same typed boundary after checking the native edit.
            outputs.push(layout(&mut next.input, next.seed)?);
        } else {
            input.graph.edges = next.input.graph.edges;
            input.edges = next.input.edges;
            input.edge_order = next.input.edge_order;
            outputs.push(layout(&mut input, next.seed)?);
        }
    }
    Ok(outputs)
}

fn edit_font(graph: &mut AuthoredPositionedGraph, edit: &str) -> Result<(), Error> {
    let [hub, peer] = graph.objects.as_mut_slice() else {
        return Err(Error::InvalidGraph);
    };
    let hub = hub.geometry.as_mut().ok_or(Error::InvalidGraph)?;
    let peer = peer.geometry.as_mut().ok_or(Error::InvalidGraph)?;
    match edit {
        "automatic" | "authored" => {}
        "replace" => hub.replace_font(16),
        "edit_value" => hub.edit_font(19).ok_or(Error::InvalidGraph)?,
        "shared_scalar" => peer.share_font(hub).ok_or(Error::InvalidGraph)?,
        _ => return Err(Error::InvalidGraph),
    }
    Ok(())
}

fn layout(graph: &mut AuthoredPositionedGraph, seed: i64) -> Result<Observation, Error> {
    let before: Vec<_> = graph.objects.iter().map(font_identity).collect();
    graph.layout(
        None,
        &Options {
            seeds: Some(vec![seed]),
            ..Default::default()
        },
        || false,
    )?;
    let fonts = before
        .into_iter()
        .enumerate()
        .map(|(slot, scalar)| {
            let object = graph.object_layout(slot).ok_or(Error::InvalidGraph)?;
            let [x, y] = object.top_left.ok_or(Error::InvalidGraph)?;
            let [w, h] = object.size.ok_or(Error::InvalidGraph)?;
            Ok(FontObservation {
                raw: object.font_size,
                automatic: object.layout_font_size,
                preserved: scalar == font_identity(&graph.objects[slot]),
                body: [x, y, w, h],
            })
        })
        .collect::<Result<_, _>>()?;
    let routes = graph
        .edge_order
        .iter()
        .flatten()
        .copied()
        .flatten()
        .map(|handle| graph.edge_route(handle).map(|route| route.points))
        .collect::<Option<_>>()
        .ok_or(Error::InvalidGraph)?;
    Ok(Observation { fonts, routes })
}

fn font_identity(object: &crate::layout_graph::AuthoredObjectConstraints) -> Option<*const ()> {
    object.geometry.as_ref()?.font_scalar_identity()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct GoCase {
        #[serde(flatten)]
        scenario: SourceAuthoredFontScenario,
        expected: Observation,
    }

    fn compare(name: &str, count: usize) -> Vec<Observation> {
        let cases: Vec<GoCase> = serde_json::from_str(include_str!("font-pinned.json")).unwrap();
        let (scenarios, expected): (Vec<_>, Vec<_>) = cases
            .into_iter()
            .filter(|case| case.scenario.name.starts_with(name))
            .map(|case| (case.scenario, case.expected))
            .unzip();
        assert_eq!(scenarios.len(), count);
        let actual = observe(scenarios).unwrap();
        assert_eq!(actual, expected);
        actual
    }

    #[test]
    fn source_prescale_keeps_authored_font_scalars_and_grows_density() {
        compare("TestPrescaleRetainsAuthoredFont/", 2);
    }

    #[test]
    fn source_isolated_text_loop_keeps_measured_size_and_routes() {
        let cases = compare("TestIsolatedTextLoopKeepsMeasuredSize", 3);
        assert_eq!(cases[0].fonts[0].body[2..], cases[1].fonts[0].body[2..]);
        assert_eq!(cases[1].routes[0].len(), 5);
        assert_eq!(cases[2].fonts[0].body[2..], [42.0, 42.0]);
    }

    #[test]
    fn source_repeated_layout_tracks_scalar_identity_and_previous_value() {
        compare(REPEATED, 20);
    }
}
