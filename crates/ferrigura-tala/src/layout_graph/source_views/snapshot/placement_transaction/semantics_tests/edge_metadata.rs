// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/transaction_snapshot.go.

use super::*;
use crate::layout_graph::{
    Label, Shape,
    source_views::{
        EdgeEndpointLabels, EdgeLabelState, EdgeRouteMetadata, graph_json::SourceEdgeStyle,
        graph_json::SourceStyleScalar, graph_json::source_anchor_position,
    },
};
use crate::route_output::Anchor;

struct EdgeValues<'a> {
    id: i64,
    d2_id: &'a str,
    endpoints: [usize; 2],
    minimum: [f64; 2],
    reversed: bool,
    curve: bool,
    caption: &'a str,
    label_size: [f64; 2],
    anchor: Anchor,
    percentage: f64,
    fixed: bool,
    arrowheads: [&'a str; 2],
    endpoint_text: [&'a str; 2],
    endpoint_size: [[f64; 2]; 2],
    columns: [Option<usize>; 2],
    stroke_width: i32,
    fill: &'a str,
}

const BEFORE: EdgeValues<'_> = EdgeValues {
    id: 101,
    d2_id: "customer-to-order",
    endpoints: [0, 1],
    minimum: [80.0, 30.0],
    reversed: true,
    curve: false,
    caption: "owns",
    label_size: [41.0, 13.0],
    anchor: Anchor::OutsideTopCenter,
    percentage: 0.625,
    fixed: true,
    arrowheads: ["triangle", "none"],
    endpoint_text: ["from id", "to id"],
    endpoint_size: [[43.0, 11.0], [26.0, 10.0]],
    columns: [Some(1), Some(2)],
    stroke_width: 3,
    fill: "#001122",
};

const TRIAL: EdgeValues<'_> = EdgeValues {
    id: 102,
    d2_id: "temporary",
    endpoints: [1, 0],
    minimum: [45.0, 120.0],
    reversed: false,
    curve: true,
    caption: "reassigned",
    label_size: [25.0, 19.0],
    anchor: Anchor::OutsideBottomRight,
    percentage: 0.125,
    fixed: false,
    arrowheads: ["none", "triangle"],
    endpoint_text: ["changed from", "changed to"],
    endpoint_size: [[8.0, 20.0], [41.0, 12.0]],
    columns: [None, Some(3)],
    stroke_width: 8,
    fill: "#554433",
};

fn bind(graph: &mut GraphArena, values: &EdgeValues<'_>) {
    let edge = &mut graph.ordered_graph.edges[0];
    edge.id = values.id;
    edge.absolute_id = values.d2_id.into();
    [edge.from, edge.to] = values.endpoints;
    [edge.min_width, edge.min_height] = values.minimum;
    edge.reversed_for_layout = values.reversed;
    edge.is_curve = values.curve;
    edge.label = Some(Label {
        text: values.caption.into(),
        width: values.label_size[0],
        height: values.label_size[1],
    });
    graph.edge_labels.insert(
        0,
        EdgeLabelState {
            anchor: Some(values.anchor),
            percentage: values.percentage,
            fixed: values.fixed,
        },
    );
    graph
        .edge_arrowheads
        .insert(0, values.arrowheads.map(str::to_owned));
    graph.edge_endpoint_labels.insert(
        0,
        EdgeEndpointLabels::from_authored(
            values.endpoint_size.map(Some),
            Some(values.stroke_width),
            values.endpoint_text.map(Some),
        ),
    );
    graph.edge_columns.insert(0, values.columns);
    graph.edge_route_metadata.insert(
        0,
        EdgeRouteMetadata {
            endpoint_text: values.endpoint_text.map(|text| Some(text.to_owned())),
            label_has_fill: true,
            ..EdgeRouteMetadata::default()
        },
    );
    graph.set_source_edge_style(
        0,
        SourceEdgeStyle {
            fill: Some(SourceStyleScalar {
                value: values.fill.into(),
            }),
            ..SourceEdgeStyle::default()
        },
    );
}

fn observe(graph: &mut GraphArena, name: &str, original: *const Point, used: i64) {
    let geometry = &graph.ordered_graph;
    let edge = &geometry.edges[0];
    let caption = edge.label.as_ref().unwrap();
    let label = graph.edge_labels[&0];
    let bounds = graph.edge_endpoint_labels[&0];
    let route = &graph.edge_routes[&0];
    let bits = route
        .iter()
        .map(|p| [p.x, p.y].map(|coord| format!("{:016x}", coord.to_bits())))
        .collect::<Vec<_>>();
    let values = json!([
        edge.id,
        edge.absolute_id,
        [geometry.nodes[edge.from].id, geometry.nodes[edge.to].id],
        [edge.min_width, edge.min_height],
        edge.reversed_for_layout,
        edge.is_curve,
        [
            json!(caption.text),
            json!(source_anchor_position(label.anchor.unwrap())),
            json!(caption.width),
            json!(caption.height),
            json!(label.fixed),
            json!(label.percentage)
        ],
        graph.edge_arrowheads[&0],
        graph.edge_route_metadata[&0].endpoint_text,
        bounds.size,
        bounds.text_bytes,
        graph.edge_columns[&0],
        bounds.stroke_width,
        bits,
        route.as_ptr() == original,
    ]);
    record(
        name,
        json!([
            values,
            graph.source_edge_style_mut(0).fill.as_ref().unwrap().value,
            used
        ]),
    );
}

#[test]
fn source_routed_placement_transaction_restores_live_edge_metadata_and_route_bits() {
    for capture in [true, false] {
        let mut graph = arena(2, &[[0, 1]]);
        let root = graph.root();
        for slot in 0..2 {
            graph.ordered_graph.nodes[slot].shape = Shape::Table;
            graph.node_state[slot].table_columns = 4;
        }
        let points = [point(10.0, -0.0), point(20.0, 5.0)];
        bind(&mut graph, &BEFORE);
        graph.edge_routes.insert(0, points.to_vec());
        let original = graph.edge_routes[&0].as_ptr();

        let mut guard =
            WorkGuard::new(Cancellation::None, "Transaction", MAX_ENGINE_WORK_UNITS).unwrap();
        let mut transaction = graph
            .begin_placement_transaction_with_routes(
                root,
                PlacementTransactionOptions::default(),
                capture,
                &mut guard,
            )
            .unwrap();
        let result = transaction.commit(&mut graph, Cancellation::None, &mut guard, |graph, _| {
            bind(graph, &TRIAL);
            let route = graph.edge_routes.get_mut(&0).unwrap();
            let mut replacement = route.to_vec();
            replacement[0] = point(80.0, 0.0);
            replacement.push(point(40.0, 45.0));
            *route = replacement;
            Err(Error::InvalidGraph)
        });
        assert_eq!(result, Err(Error::InvalidGraph));
        let edge = &graph.ordered_graph.edges[0];
        let route = &graph.edge_routes[&0];
        if capture {
            assert_eq!(edge.id, BEFORE.id);
            assert_eq!(graph.edge_columns[&0], BEFORE.columns);
            assert_eq!(graph.edge_labels[&0].anchor, Some(BEFORE.anchor));
            assert_eq!(route.as_ptr(), original);
            assert_eq!(route[0].y.to_bits(), (-0.0_f64).to_bits());
        } else {
            assert_eq!(edge.id, TRIAL.id);
            assert_eq!(graph.edge_columns[&0], TRIAL.columns);
            assert_eq!(graph.edge_labels[&0].anchor, Some(TRIAL.anchor));
            assert_eq!(route.len(), 3);
            assert_eq!(route[0].y.to_bits(), 0.0_f64.to_bits());
        }
        observe(
            &mut graph,
            if capture {
                "edge capture"
            } else {
                "without edge capture"
            },
            original,
            guard.used(),
        );
    }
}
