// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::layout_graph::Label;
use crate::layout_graph::source_views::route_stage::route_search_work::SourceRouteSearchWork;
use crate::layout_graph::source_views::{EdgeEndpointLabels, tests::arena};
use crate::limits::Cancellation;

#[derive(Deserialize)]
struct Fixture {
    bodies: Vec<[f64; 4]>,
    edges: Vec<[usize; 2]>,
    captions: Vec<[Option<[f64; 2]>; 2]>,
    reversed: Vec<usize>,
    containers: Vec<usize>,
    body_labels: Vec<usize>,
    parents: Vec<(usize, usize)>,
    counts: Vec<(usize, usize)>,
    active: Vec<usize>,
    nearby: Vec<usize>,
    ready: Vec<FixturePath>,
    selected: Vec<FixturePath>,
    limit: u64,
}

#[derive(Deserialize)]
struct FixturePath {
    edge: usize,
    path: Vec<[f64; 2]>,
}

impl From<FixturePath> for SourceRoute {
    fn from(raw: FixturePath) -> Self {
        let points: Vec<_> = raw.path.into_iter().map(|[x, y]| Point { x, y }).collect();
        let ports = [points[1], points[points.len() - 2]];
        Self {
            edge: raw.edge,
            points,
            ports,
        }
    }
}

#[test]
fn source_tree_caption_checks_match_pinned_go() {
    if let Some(path) = std::env::var_os("TALA_SOURCE_TREE_CAPTION_INPUT") {
        let cases: Vec<Fixture> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for fixture in cases {
            println!("TALA_SOURCE_TREE_CAPTION {}", evaluate(fixture));
        }
    } else {
        #[derive(Deserialize)]
        struct Case {
            name: String,
            input: Fixture,
            expected: serde_json::Value,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("testdata/opposing-captions.json")).unwrap();
        for case in cases {
            assert_eq!(evaluate(case.input), case.expected, "{}", case.name);
        }
    }
}

fn evaluate(fixture: Fixture) -> serde_json::Value {
    let mut arena = arena(fixture.bodies.len(), &fixture.edges);
    for (slot, [x, y, width, height]) in fixture.bodies.into_iter().enumerate() {
        arena.node_state[slot].top_left = Some(Point { x, y });
        arena.node_state[slot].is_container = fixture.containers.contains(&slot);
        let body = &mut arena.ordered_graph.nodes[slot];
        [body.width, body.height] = [width, height];
    }
    for (slot, ends) in fixture.captions.into_iter().enumerate() {
        arena.edge_endpoint_labels.insert(
            slot,
            EdgeEndpointLabels::from_authored(ends, None, ends.map(|end| end.map(|_| "Caption"))),
        );
        let edge = &mut arena.ordered_graph.edges[slot];
        edge.reversed_for_layout = fixture.reversed.contains(&slot);
        if fixture.body_labels.contains(&slot) {
            edge.label = Some(Label {
                text: "edge".to_owned(),
                width: 15.0,
                height: 8.0,
            });
        }
    }
    let plan = TreeCaptionPlan {
        parents: fixture.parents.into_iter().collect(),
        counts: fixture.counts.into_iter().collect(),
        ..Default::default()
    };
    let ready: Vec<_> = fixture.ready.into_iter().map(Into::into).collect();
    let selected: Vec<_> = fixture.selected.into_iter().map(Into::into).collect();
    let nodes = [&fixture.active[..], &fixture.nearby[..]];
    let mut work = SourceRouteSearchWork::new(fixture.limit, Cancellation::None, None).unwrap();
    let clear = plan.clear_nodes(&arena, &selected, nodes, &mut work);
    let clear = observation(clear, &work);
    let mut work = SourceRouteSearchWork::new(fixture.limit, Cancellation::None, None).unwrap();
    let hide = plan.obscures_opposing(&arena, &ready, &selected, nodes, &mut work);
    let hide = observation(hide, &work);
    json!([clear, hide])
}

fn observation(
    result: Result<bool, Error>,
    work: &SourceRouteSearchWork<'_, '_, '_, '_>,
) -> serde_json::Value {
    match result {
        Ok(clear) => json!(["ok", clear, work.used()]),
        Err(Error::WorkLimit) => json!(["limit", false, work.used()]),
        Err(error) => panic!("{error:?}"),
    }
}
