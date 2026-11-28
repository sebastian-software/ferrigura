// SPDX-License-Identifier: MPL-2.0

use std::cell::Cell;

use super::{ContainerScope, container_alignment_cost};
use crate::NodeGeometry;
use crate::limits::{CancelReason, Cancellation, WorkError, WorkErrorKind};

#[test]
fn container_alignment_cancellation_at_pair_entry_publishes_no_score() {
    let bodies: Vec<_> = (0_u32..130)
        .map(|node| NodeGeometry {
            id: (node + 1).to_string(),
            x: f64::from(node * 20),
            y: f64::from(node * 20),
            width: 10.0,
            height: 10.0,
        })
        .collect();
    let order: Vec<_> = (0..bodies.len()).collect();
    let checks = Cell::new(0);
    let cost_reads = Cell::new(0);
    let cancel = || {
        let count = checks.get() + 1;
        checks.set(count);
        (count > 2).then_some(CancelReason::Cancelled)
    };
    let result = container_alignment_cost(
        &bodies,
        &order,
        |_| Some(ContainerScope(None)),
        || {
            cost_reads.set(cost_reads.get() + 1);
            Ok(0.0)
        },
        Cancellation::Poll(&cancel),
        std::convert::identity,
    );
    assert_eq!(
        result,
        Err(WorkError {
            location: "EdgeLength",
            kind: WorkErrorKind::Cancelled(CancelReason::Cancelled),
        })
    );
    assert_eq!(checks.get(), 3);
    assert_eq!(cost_reads.get(), 0);
}

#[test]
fn live_container_alignment_matches_pinned_pairs_and_lazy_graph_routing_cost() {
    use super::non_center_port_cost;

    let mut bodies: Vec<_> = [
        [0.0, 0.0, 40.0, 40.0],
        [30.0, 20.0, 40.0, 40.0],
        [30.0, 65.0, 40.0, 40.0],
        [5.0, 20.0, 41.0, 40.0],
        [100.0, 130.0, 40.0, 40.0],
        [165.0, 180.0, 40.0, 40.0],
        [15.0, 75.0, 40.0, 40.0],
        [10.0, 10.0, 4.0, 8.0],
        [1200.0, 430.0, 22.0, 12.0],
        [260.0, 220.0, 100.0, 100.0],
    ]
    .into_iter()
    .enumerate()
    .map(|(index, [x, y, width, height])| NodeGeometry {
        id: (index + 1).to_string(),
        x,
        y,
        width,
        height,
    })
    .collect();
    let order: Vec<_> = (0..bodies.len()).collect();
    let scope = |index| match index {
        0..=3 => Some(ContainerScope(None)),
        4 | 5 => Some(ContainerScope(Some(3))),
        6 => Some(ContainerScope(Some(2))),
        _ => None,
    };
    let cached = Cell::new(0.0);
    let edges = [[7, 8], [0, 3], [6, 9]];
    for (step, (expected, port_cost)) in [
        (0x407e_479a_99e5_d6cc, 0x4064_2fbc_6699_39dd),
        (0x407e_479a_99e5_d6cc, 0x4064_2fbc_6699_39dd),
        (0x4056_3820_998a_f9c3, 0x403d_a02b_7763_f7af),
        (0x404d_a02b_7763_f7af, 0x403d_a02b_7763_f7af),
    ]
    .into_iter()
    .enumerate()
    {
        match step {
            1 => (bodies[8].x, bodies[8].y) = (65.0, 40.0),
            2 => cached.set(0.0),
            3 => {
                bodies[4].x = bodies[5].x;
                cached.set(0.0);
            }
            _ => {}
        }
        let result = container_alignment_cost(
            &bodies,
            &order,
            scope,
            || {
                Ok(non_center_port_cost(
                    &bodies,
                    &edges,
                    |index| scope(index).is_some(),
                    &cached,
                ))
            },
            Cancellation::None,
            std::convert::identity,
        )
        .unwrap();
        assert_eq!(result.to_bits(), expected, "step {step}");
        assert_eq!(cached.get().to_bits(), port_cost, "step {step}");
    }
}
