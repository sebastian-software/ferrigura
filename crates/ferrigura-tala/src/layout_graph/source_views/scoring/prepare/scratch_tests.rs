// SPDX-License-Identifier: MPL-2.0
// Source case: D2 b463ea5, internal/placementcost/pool_bounds_test.go.

use super::*;
use crate::layout_graph::source_views::tests::arena;
use crate::limits::Cancellation;

#[test]
fn source_scoring_pool_rejects_oversized_preparation_buffers() {
    type Growth = fn(&mut EdgeScratch);
    let cases: [(&str, Growth); 2] = [
        ("used", |scratch| {
            scratch.used.resize(MAX_RETAINED_ENTRIES + 1, false)
        }),
        ("node replacements", |scratch| {
            scratch
                .prepared
                .edges
                .reserve_exact(MAX_RETAINED_ENTRIES + 1);
        }),
    ];
    for (name, grow) in cases {
        drop(EDGE_SCRATCH.with(Cell::take));
        let mut scratch = ScratchLease::<EdgeScratch>::new();
        grow(&mut scratch);
        drop(scratch);
        assert!(EDGE_SCRATCH.with(Cell::take).is_none(), "{name}");
        for _ in 0..4 {
            let next = ScratchLease::<EdgeScratch>::new();
            assert!(next.used.capacity() <= MAX_RETAINED_ENTRIES);
            assert!(next.prepared.edges.capacity() <= MAX_RETAINED_ENTRIES);
        }
        println!("TALA_SOURCE_SCORING_POOL {name}: dropped");
    }
}

#[test]
fn source_scoring_pool_is_used_by_scalar_node_scoring() {
    drop(EDGE_SCRATCH.with(Cell::take));
    let options = SourceEdgeLengthOptions::SIZELESS;
    let mut small = arena(2, &[[0, 1]; 8]);
    let expected = small
        .source_node_edge_length(0, options, Cancellation::None)
        .unwrap();
    let retained = EDGE_SCRATCH.with(Cell::take).unwrap();
    let capacity = retained.prepared.edges.capacity();
    let backing = retained.prepared.edges.as_ptr();
    assert!(capacity >= 8);
    assert!(retained.prepared.edges.is_empty());
    EDGE_SCRATCH.with(|pool| pool.set(Some(retained)));
    assert_eq!(
        small
            .source_node_edge_length(0, options, Cancellation::None)
            .unwrap()
            .to_bits(),
        expected.to_bits()
    );
    let retained = EDGE_SCRATCH.with(Cell::take).unwrap();
    assert_eq!(retained.prepared.edges.as_ptr(), backing);
    EDGE_SCRATCH.with(|pool| pool.set(Some(retained)));

    let mut large = arena(2, &vec![[0, 1]; MAX_RETAINED_ENTRIES + 1]);
    large
        .source_node_edge_length(0, options, Cancellation::None)
        .unwrap();
    assert!(EDGE_SCRATCH.with(Cell::take).is_none());
    assert_eq!(
        small
            .source_node_edge_length(0, options, Cancellation::None)
            .unwrap()
            .to_bits(),
        expected.to_bits()
    );
}
