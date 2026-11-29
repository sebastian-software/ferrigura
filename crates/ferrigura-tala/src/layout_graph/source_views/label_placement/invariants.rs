// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/{arrowhead_test,atomicity_test}.go.

use serde::Deserialize;

use super::GraphArena;
use crate::layout_graph::{
    LayoutGraph,
    source_views::{EdgeEndpointLabels, EdgeRouteMetadata, preflight::PreflightError},
};
use crate::limits::Cancellation;
use crate::ovg_seed::flat_search::Appearance;
use crate::{Edge, Error, Graph, Node, Point};

#[derive(Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Observation {
    Arrowhead {
        name: String,
        edge: Option<Box<ObservedEdge>>,
        target: bool,
        path: Option<Vec<Point>>,
        expected: Option<RenderedCaption>,
    },
    Topology {
        name: String,
        nodes: usize,
        hidden_length: usize,
        hidden_capacity: usize,
        rejected: bool,
    },
}

#[derive(Deserialize)]
struct ObservedEdge {
    heads: [String; 2],
    labels: [Option<Caption>; 2],
    reversed: bool,
    route: Vec<Point>,
    stroke: Option<Stroke>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Caption {
    text: String,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Stroke {
    value: String,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct RenderedCaption {
    #[serde(rename = "box")]
    area: [f64; 4],
    owns_edge: bool,
    target: bool,
    text: String,
}

fn observations() -> Vec<Observation> {
    serde_json::from_str(include_str!("invariants.json")).unwrap()
}

fn graph(nodes: usize, has_edge: bool) -> GraphArena {
    let input = Graph {
        direction: None,
        nodes: (0..nodes)
            .map(|slot| Node {
                id: format!("node-{slot}"),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: "rect".into(),
                width: 10.0,
                height: 10.0,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: if has_edge {
            ["decoy", "edge"]
                .into_iter()
                .map(|id| Edge {
                    id: id.into(),
                    source: "node-0".into(),
                    target: "node-1".into(),
                    source_arrow: false,
                    target_arrow: false,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect()
        } else {
            Vec::new()
        },
    };
    let mut arena = GraphArena::from_layout_graph(LayoutGraph::translate(&input).unwrap());
    for state in &mut arena.node_state {
        state.top_left = Some(Point { x: 0.0, y: 0.0 });
    }
    arena
}

fn render_captions(prefix: &str, clone_seed: bool) {
    const EDGE: usize = 1;
    let observations: Vec<_> = observations()
        .into_iter()
        .filter(
            |case| matches!(case, Observation::Arrowhead { name, .. } if name.starts_with(prefix)),
        )
        .collect();
    assert_eq!(observations.len(), 4);
    for case in observations {
        let Observation::Arrowhead {
            name,
            edge,
            target,
            path,
            expected,
        } = case
        else {
            unreachable!();
        };
        let mut arena = graph(2, edge.is_some());
        if let Some(edge) = edge {
            let sizes = edge
                .labels
                .each_ref()
                .map(|label| label.as_ref().map(|label| [label.width, label.height]));
            let text = edge.labels.map(|label| label.map(|label| label.text));
            arena.ordered_graph.edges[EDGE].reversed_for_layout = edge.reversed;
            arena.edge_arrowheads.insert(EDGE, edge.heads);
            arena.edge_endpoint_labels.insert(
                EDGE,
                EdgeEndpointLabels::from_authored(
                    sizes,
                    edge.stroke
                        .as_ref()
                        .and_then(|stroke| stroke.value.parse().ok()),
                    text.each_ref().map(|label| label.as_deref()),
                ),
            );
            arena.edge_route_metadata.insert(
                EDGE,
                EdgeRouteMetadata {
                    appearance: Appearance {
                        stroke_width: edge.stroke.map(|stroke| stroke.value),
                        ..Default::default()
                    },
                    endpoint_text: text,
                    ..Default::default()
                },
            );
            arena.edge_routes.insert(EDGE, edge.route);
        }
        let original_route = arena.edge_routes.get(&EDGE).cloned();
        let source = if clone_seed {
            arena
                .clone_source_view(arena.root(), Some(Cancellation::None))
                .unwrap()
        } else {
            arena
        };
        if clone_seed {
            assert!(source.ordered_graph.edges[EDGE].reversed_for_layout);
        }
        let path = path.unwrap_or_default();
        let original_path = path.clone();
        let actual = source
            .source_position_route_caption(EDGE, usize::from(target), &path)
            .unwrap()
            .map(|caption| RenderedCaption {
                area: [
                    caption.area.x,
                    caption.area.y,
                    caption.area.width,
                    caption.area.height,
                ],
                owns_edge: caption.edge == EDGE,
                target: caption.end == 1,
                text: caption.text,
            });
        assert_eq!(actual, expected, "{name}/{target}/{}", path.len());
        assert_eq!(path, original_path, "{name}");
        assert_eq!(
            source.edge_routes.get(&EDGE),
            original_route.as_ref(),
            "{name}"
        );
    }
}

#[test]
fn source_arrowhead_captions_own_their_edge_end_text_and_area() {
    render_captions("TestPositionArrowheadLabelOwnsRenderedRecord", false);
}

#[test]
fn source_reversed_arrowhead_captions_match_short_authored_routes() {
    render_captions("TestReversedArrowheadLabelMatchesAuthoredRoute", true);
}

#[test]
fn source_label_placement_rejects_hidden_capacity_before_allocating_scratch() {
    let observations: Vec<_> = observations()
        .into_iter()
        .filter(|case| matches!(case, Observation::Topology { .. }))
        .collect();
    assert_eq!(observations.len(), 2);
    for case in observations {
        let Observation::Topology {
            name,
            nodes,
            hidden_length,
            hidden_capacity,
            rejected,
        } = case
        else {
            unreachable!();
        };
        let mut arena = graph(nodes, false);
        let view = arena.root();
        let mut hidden = Vec::with_capacity(hidden_capacity);
        hidden.resize(hidden_length, 0);
        arena.containers_mut(view).insert(None, hidden);
        let before = arena.containers(view)[&None].as_ptr();
        assert_eq!(
            arena.validate_source_view(view, Cancellation::None, "label topology proof"),
            Err(PreflightError::ReferenceLimit),
            "{name}"
        );
        let selected = name.ends_with("/PlaceNewEdgeLabels");
        let stage = if selected {
            "PlaceNewEdgeLabels"
        } else {
            "PlaceLabels"
        };
        let preflight = allocation_counter::measure(|| {
            assert_eq!(
                arena.validate_source_positioned_selection(view, &[], stage, Cancellation::None),
                Err(Error::WorkLimit),
            );
        });
        let mut result = Ok(());
        let actual = allocation_counter::measure(|| {
            result = if selected {
                arena.source_place_new_edge_labels(view, &[], Cancellation::None)
            } else {
                arena.source_place_labels(view, Cancellation::None)
            };
        });
        assert_eq!(result == Err(Error::WorkLimit), rejected, "{name}");
        assert_eq!(actual.count_total, preflight.count_total, "{name}");
        assert_eq!(actual.bytes_total, preflight.bytes_total, "{name}");
        assert_eq!(arena.containers(view)[&None].as_ptr(), before, "{name}");
        assert_eq!(
            arena.containers(view)[&None].capacity(),
            hidden_capacity,
            "{name}"
        );
        assert!(arena.edge_labels.is_empty(), "{name}");
    }
}
