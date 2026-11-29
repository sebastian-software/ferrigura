// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/port_order_test.go.

use serde::Deserialize;

use super::*;
use crate::{
    go_rand::GoRand,
    layout_graph::source_views::{route_stage::ovg::OvgBuildLimits, tests::arena},
    limits::Cancellation,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    seed: i64,
    owners: Vec<OwnerPorts>,
    used: u64,
    empty_graph_used: u64,
    limit: u64,
    limited_used: u64,
    limit_error: String,
    merge: Merge,
}

#[derive(Deserialize)]
struct OwnerPorts {
    id: i64,
    position: [f64; 2],
    ports: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
struct Merge {
    points: Vec<[f64; 2]>,
    used: u64,
}

fn fixtures() -> Vec<Case> {
    let rows: Vec<Case> = serde_json::from_str(include_str!("port-order.json")).unwrap();
    assert_eq!(rows.len(), 20);
    assert!(rows.iter().zip(0..).all(|(row, seed)| row.seed == seed));
    rows
}

impl Case {
    fn arena(&self) -> GraphArena {
        assert_eq!(self.owners.len(), 24);
        let mut graph = arena(self.owners.len(), &[]);
        for (slot, owner) in self.owners.iter().enumerate() {
            let body = &mut graph.ordered_graph.nodes[slot];
            body.id = owner.id;
            body.width = 40.0;
            body.height = 30.0;
            let [x, y] = owner.position;
            graph.node_state[slot].top_left = Some(Point { x, y });
        }
        graph
    }

    fn fresh_ports(&self, run: i64) -> SourceOvg {
        let mut random = GoRand::new(run);
        let mut shuffled = vec![0; self.owners.len()];
        for i in 0..shuffled.len() {
            let j = random.int31n(i + 1);
            shuffled[i] = shuffled[j];
            shuffled[j] = i;
        }
        let (mut work, mut stage) = guards(OvgBuildLimits::default());
        let mut ovg = SourceOvg::new(Vec::new());
        for owner in shuffled {
            let ports = self.owners[owner]
                .ports
                .iter()
                .map(|&[x, y]| {
                    ovg.add_point(Point { x, y }, &mut work, &mut stage)
                        .unwrap()
                })
                .collect();
            ovg.ports.insert(owner, ports);
        }
        ovg
    }
}

fn guards(limits: OvgBuildLimits) -> (SourceOvgBuild<'static>, SourceRouteGuard<'static>) {
    (
        SourceOvgBuild::without_stage(Cancellation::None, limits).unwrap(),
        SourceRouteGuard::new(Cancellation::None, u64::MAX).unwrap(),
    )
}

#[test]
fn source_ovg_port_index_orders_owners_and_axis_work_across_fresh_maps() {
    for case in fixtures() {
        let arena = case.arena();
        let expected: Vec<_> = (0..case.owners.len()).collect();
        let fixed = HashSet::new();
        for run in 0..10 {
            let ovg = case.fresh_ports(run);
            let (mut work, mut stage) = guards(OvgBuildLimits::default());
            let index = PortIndex::new(&ovg, &arena, None, &fixed, &mut work, &mut stage).unwrap();
            let actual: Vec<_> = index.owners.iter().map(|owner| owner.slot).collect();
            assert_eq!(actual, expected, "seed {} run {run}", case.seed);
            assert_eq!(work.usage()[3], case.used, "seed {} run {run}", case.seed);

            let (mut work, mut stage) = guards(OvgBuildLimits {
                work: case.limit,
                ..OvgBuildLimits::default()
            });
            let rejected =
                PortIndex::new(&ovg, &arena, None, &fixed, &mut work, &mut stage).map(drop);
            assert_eq!(
                rejected,
                Err(Error::WorkLimit),
                "seed {} run {run}",
                case.seed
            );
            assert_eq!(
                work.usage()[3],
                case.limited_used,
                "seed {} run {run}",
                case.seed
            );
            assert!(
                case.limit_error
                    .ends_with(&format!("exceeds limit {}", case.limit))
            );
        }

        // An existing empty graph still reserves a scan for each port axis.
        let ovg = case.fresh_ports(0);
        let (mut work, mut stage) = guards(OvgBuildLimits::default());
        PortIndex::new(&ovg, &arena, Some(&[]), &fixed, &mut work, &mut stage).unwrap();
        assert_eq!(work.usage()[3], case.empty_graph_used, "seed {}", case.seed);
        assert!(case.empty_graph_used > case.used);
    }
}

#[test]
fn source_ovg_merge_ports_orders_live_vertices_across_fresh_maps() {
    for case in fixtures() {
        let arena = case.arena();
        for run in 0..10 {
            let other = case.fresh_ports(run);
            let (mut work, mut stage) = guards(OvgBuildLimits::default());
            let mut ovg = SourceOvg::new(Vec::new());
            ovg.merge_ports(&arena, &other, &mut work, &mut stage)
                .unwrap();
            let actual: Vec<_> = ovg
                .active
                .iter()
                .map(|&slot| {
                    let point = ovg.vertices[slot].point;
                    [point.x, point.y]
                })
                .collect();
            assert_eq!(actual, case.merge.points, "seed {} run {run}", case.seed);
            assert_eq!(
                work.usage()[3],
                case.merge.used,
                "seed {} run {run}",
                case.seed
            );
        }
    }
}
