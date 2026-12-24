// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/sort_exact_test.go.

use super::*;
use crate::fast_hash::FastHashSet;
use crate::go_rand::GoRand;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::{Cancellation, MAX_ENGINE_WORK_UNITS};

#[test]
fn source_position_snapshots_skip_missing_seeds_keep_first_order_and_restore_identity() {
    let mut rng = GoRand::new(9);
    for trial in 0..300 {
        let count = 1 + rng.int31n(90);
        let mut graph = arena(count, &[]);
        for (index, state) in graph.node_state.iter_mut().enumerate() {
            state.graph = None;
            state.position_identity = u64::try_from(index + 1).unwrap();
            let coordinate = |rng: &mut GoRand| f64::from(u32::try_from(rng.int31n(50)).unwrap());
            state.top_left = (rng.int31n(5) != 0).then(|| Point {
                x: coordinate(&mut rng),
                y: coordinate(&mut rng),
            });
        }
        let seeds = (0..rng.int31n(150))
            .map(|_| (rng.int31n(12) != 0).then(|| rng.int31n(count)))
            .collect::<Vec<_>>();
        let mut work = WorkGuard::new(Cancellation::None, "Test", MAX_ENGINE_WORK_UNITS).unwrap();
        let actual = graph
            .snapshot_optional_source_positions(seeds.iter().copied(), &mut work)
            .unwrap();
        let mut seen = FastHashSet::default();
        let ordered = seeds
            .into_iter()
            .flatten()
            .filter(|&node| seen.insert(node))
            .collect::<Vec<_>>();
        assert_eq!(
            actual.iter().map(|saved| saved.node).collect::<Vec<_>>(),
            ordered
        );
        assert_eq!(work.used(), i64::try_from(ordered.len()).unwrap());
        let holds = SourcePositionSnapshot::holds(&actual);
        for node in 0..count {
            assert_eq!(holds(node), seen.contains(&node));
        }
        let records = actual
            .iter()
            .map(|saved| {
                let state = &mut graph.node_state[saved.node];
                assert_eq!(saved.top_left, state.top_left);
                assert_eq!(saved.position_identity, state.position_identity);
                state.top_left = Some(Point { x: -1.0, y: -1.0 });
                state.position_identity = 0;
                saved.restore(&mut graph);
                let state = &graph.node_state[saved.node];
                assert_eq!(saved.top_left, state.top_left);
                assert_eq!(saved.position_identity, state.position_identity);
                [
                    u64::try_from(saved.node + 1).unwrap(),
                    u64::from(saved.top_left.is_some()),
                    saved.top_left.map_or(0, |point| point.x.to_bits()),
                    saved.top_left.map_or(0, |point| point.y.to_bits()),
                ]
            })
            .collect::<Vec<_>>();
        println!(
            "FERRIGURA_POSITION_DEDUP {trial} {}",
            serde_json::to_string(&records).unwrap()
        );
    }
}
