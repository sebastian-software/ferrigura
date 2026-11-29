// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use serde::{Deserialize, Serialize};

use super::*;
use crate::layout_graph::{
    source_trees::{TreePreprocessInput, source_fixture},
    source_views::{EdgeEndpointLabels, EdgeRouteMetadata},
};
use crate::limits::{CancelReason, Cancellation};
use crate::ovg_seed::search::RouteSearchWork;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRouteCaptionScenario {
    graph: TreePreprocessInput,
    edge: usize,
    reversed: bool,
    sizes: [Option<[f64; 2]>; 2],
    text: [Option<String>; 2],
    stroke: Option<String>,
    path: Vec<Point>,
    labels: Vec<LabelCapture>,
    routes: Vec<(usize, Vec<Point>)>,
    other_edges: Vec<(usize, Vec<Point>)>,
    limit: u64,
    cancel_at: usize,
    slingshot: bool,
}

#[derive(Deserialize)]
struct LabelCapture {
    edge: usize,
    end: usize,
    area: Box,
    text: String,
}

#[derive(Serialize)]
struct Observation {
    status: &'static str,
    boxes: [Option<[String; 4]>; 2],
    cost: Option<String>,
    used: u64,
    polls: usize,
}

/// Observes source endpoint caption geometry and guarded route cost.
///
/// # Errors
/// Returns an error if the fixture cannot be translated into a positioned graph.
pub fn source_route_caption_checkpoints(
    cases: Vec<SourceRouteCaptionScenario>,
) -> Result<impl Serialize, Error> {
    cases
        .into_iter()
        .map(observe)
        .collect::<Result<Vec<_>, _>>()
}

fn observe(input: SourceRouteCaptionScenario) -> Result<Observation, Error> {
    let mut arena = source_fixture(&input.graph)?;
    let view = arena.root();
    arena.ordered_graph.edges[input.edge].reversed_for_layout = input.reversed;
    arena.edge_endpoint_labels.insert(
        input.edge,
        EdgeEndpointLabels::from_authored(
            input.sizes,
            None,
            [input.text[0].as_deref(), input.text[1].as_deref()],
        ),
    );
    arena.edge_route_metadata.insert(
        input.edge,
        EdgeRouteMetadata {
            appearance: crate::ovg_seed::flat_search::Appearance {
                stroke_width: input.stroke,
                ..Default::default()
            },
            endpoint_text: input.text,
            label_has_fill: false,
        },
    );
    let turn = arena.source_turn_cost(view);
    let labels: Vec<_> = input
        .labels
        .into_iter()
        .map(|label| SourceRouteCaption {
            edge: label.edge,
            end: label.end,
            area: label.area,
            text: label.text,
        })
        .collect();
    let routes = input
        .routes
        .iter()
        .map(|(edge, path)| (*edge, path.as_slice()));
    let caption = |end| arena.source_position_route_caption(input.edge, end, &input.path);
    let captions = [caption(0)?, caption(1)?];
    let boxes = captions.each_ref().map(|caption| {
        caption.as_ref().map(|caption| {
            let body = caption.area;
            [body.x, body.y, body.width, body.height].map(bits)
        })
    });
    let polls = Cell::new(0);
    let check = || {
        polls.set(polls.get() + 1);
        (input.cancel_at != 0 && polls.get() >= input.cancel_at).then_some(CancelReason::Cancelled)
    };
    let cancellation = Cancellation::Poll(&check);
    let mut work = None;
    let cost = (|| {
        let budget = work.insert(ObservedWork(RouteSearchWork::new(
            input.limit,
            cancellation,
        )?));
        if input.slingshot {
            SourceCaptionHistory {
                arena: &arena,
                view,
                labels: &labels,
                turn_cost: turn,
            }
            .slingshot(input.edge, input.path.iter().copied(), routes, budget)
        } else {
            let edge = &arena.ordered_graph.edges[input.edge];
            let nodes = arena.source_route_caption_nodes(view, [edge.from, edge.to], budget)?;
            let selector = SourceCaptionCost {
                arena: &arena,
                nodes: &nodes,
                labels: &labels,
                turn_cost: turn,
            };
            let other = input
                .other_edges
                .iter()
                .map(|(edge, path)| (*edge, path.as_slice()));
            selector.score(
                captions[0].as_ref().ok_or(Error::InvalidGraph)?,
                routes.chain(other),
                budget,
            )
        }
    })();
    let (status, cost) = match cost {
        Ok(cost) => ("ok", Some(bits(cost))),
        Err(Error::Cancelled) => ("cancelled", None),
        Err(Error::WorkLimit) => ("limit", None),
        Err(other) => return Err(other),
    };
    Ok(Observation {
        status,
        boxes,
        cost,
        used: work.as_ref().map_or(0, |work| work.0.used()),
        polls: polls.get(),
    })
}

fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

struct ObservedWork<'a>(RouteSearchWork<'a>);

impl SourceRouteWork for ObservedWork<'_> {
    fn add(&mut self, units: u64) -> Result<(), Error> {
        self.0.add(units)
    }

    fn check(&self) -> Result<(), Error> {
        self.0.check()
    }

    fn step(&mut self) -> Result<(), Error> {
        self.0.step()
    }
}

#[test]
fn source_caption_obstacle_filter_removes_only_proper_endpoint_ancestors() {
    use crate::layout_graph::source_views::{route_stage::SourceRouteGuard, tests::arena};

    let mut graph = arena(4, &[[1, 2]]);
    let root = graph.root();
    graph.ordered_graph.nodes[1].parent = Some(0);
    graph.node_state[0].is_container = true;
    let membership = graph.containers_mut(root);
    membership.get_mut(&None).unwrap().retain(|&slot| slot != 1);
    membership.insert(Some(0), vec![1]);
    let edge = &graph.ordered_graph.edges[0];

    let mut guard = SourceRouteGuard::new(Cancellation::None, 4).unwrap();
    let nodes = graph
        .source_route_caption_nodes(root, [edge.from, edge.to], &mut guard)
        .unwrap();
    let ids: Vec<_> = nodes
        .into_iter()
        .map(|slot| graph.ordered_graph.nodes[slot].id)
        .collect();
    assert_eq!(ids, [2, 3, 4]);
    assert_eq!(guard.used(), 4);

    let mut limited = SourceRouteGuard::new(Cancellation::None, 3).unwrap();
    let denied = graph.source_route_caption_nodes(root, [edge.from, edge.to], &mut limited);
    assert_eq!(denied, Err(Error::WorkLimit));
    assert_eq!(limited.used(), 3);
}
