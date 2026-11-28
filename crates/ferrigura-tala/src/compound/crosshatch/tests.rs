// SPDX-License-Identifier: MPL-2.0
// Mirrors D2 b463ea5, internal/routing/stage_context_atomicity_test.go.

use std::cell::Cell;

use super::*;
use crate::limits::CancelReason;
use crate::ovg_seed::flat_search::ClusterArrangement;
use crate::{Edge, Graph, Node};

struct Fixture {
    graph: LayoutGraph,
    nodes: Vec<NodeGeometry>,
    paths: Vec<Vec<Point>>,
    groups: [RoutingCluster; 1],
}

impl Fixture {
    fn new() -> Self {
        let nodes = [(0.0, 0.0), (0.0, 200.0), (400.0, 0.0), (400.0, 200.0)]
            .into_iter()
            .enumerate()
            .map(|(index, (x, y))| NodeGeometry {
                id: index.to_string(),
                x,
                y,
                width: 100.0,
                height: 100.0,
            })
            .collect::<Vec<_>>();
        let graph = LayoutGraph::translate(&Graph {
            direction: None,
            nodes: nodes
                .iter()
                .map(|node| Node {
                    id: node.id.clone(),
                    parent_id: None,
                    direction: None,
                    is_group: false,
                    shape: "rect".into(),
                    width: node.width,
                    height: node.height,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
            edges: [(0, 2), (1, 3)]
                .into_iter()
                .map(|(from, to)| Edge {
                    id: format!("edge{from}"),
                    source: from.to_string(),
                    target: to.to_string(),
                    source_arrow: false,
                    target_arrow: true,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
        })
        .unwrap();
        let paths = vec![
            vec![Point { x: 100.0, y: 100.0 }, Point { x: 400.0, y: 50.0 }],
            vec![Point { x: 100.0, y: 100.0 }, Point { x: 400.0, y: 250.0 }],
        ];
        let groups = [RoutingCluster {
            members: vec![0, 1],
            arrangement: ClusterArrangement::Row,
            desired: ClusterArrangement::Row,
        }];
        Self {
            graph,
            nodes,
            paths,
            groups,
        }
    }

    fn stage(&mut self, allowance: i64, cancel: Cancellation<'_>) -> Result<(), Error> {
        let mut work = WorkGuard::new(cancel, "Crosshatch", allowance).map_err(layout_error)?;
        crosshatch(
            &self.graph,
            &self.nodes,
            &mut self.paths,
            &self.groups,
            &mut work,
        )
    }
}

#[test]
fn cancellation_after_the_first_staged_route_keeps_every_original_path() {
    let mut fixture = Fixture::new();
    let before = fixture.paths.clone();
    let polls = Cell::new(0);
    let cancel = || {
        let previous = polls.get();
        polls.set(previous + 1);
        (previous == 2).then_some(CancelReason::Cancelled)
    };
    assert!(matches!(
        fixture.stage(MAX_WORK, Cancellation::Poll(&cancel)),
        Err(Error::Cancelled)
    ));
    assert_eq!(polls.get(), 3);
    assert_eq!(fixture.paths, before);
}

#[test]
fn crosshatch_work_limit_is_deterministic_and_atomic() {
    let mut fixture = Fixture::new();
    let before = fixture.paths.clone();
    let paths = std::iter::from_fn(|| Some(Fixture::new()));
    let minimum = (1..1024)
        .zip(paths)
        .find_map(|(limit, mut fixture)| {
            fixture
                .stage(limit, Cancellation::None)
                .is_ok()
                .then_some(limit)
        })
        .expect("fixture fits the stage budget");
    assert!(matches!(
        fixture.stage(minimum - 1, Cancellation::None),
        Err(Error::WorkLimit)
    ));
    assert_eq!(fixture.paths, before);
    fixture.stage(minimum, Cancellation::None).unwrap();
    assert_eq!(fixture.paths[0][0], Point { x: 100.0, y: 50.0 });
    assert_eq!(fixture.paths[1][0], Point { x: 100.0, y: 250.0 });
}
