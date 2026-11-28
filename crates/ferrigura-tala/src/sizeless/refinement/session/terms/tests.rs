// SPDX-License-Identifier: MPL-2.0

use super::{FlatTerms, Geometry, Refinement, TermScore, changed, region};
use crate::sizeless::PlacementOrder;
use crate::sizeless::refinement::tests::graph_with_bodies;

#[test]
fn graph_terms_distinguish_direct_reads_entering_obstacles_and_far_changes() {
    let (graph, bodies, order) = graph_with_bodies(
        &[
            (0.0, 0.0, 40.0, 40.0),
            (0.0, 200.0, 40.0, 40.0),
            (100.0, 200.0, 40.0, 40.0),
            (500.0, 200.0, 40.0, 40.0),
            (1600.0, 100.0, 40.0, 40.0),
        ],
        &[(0, 1), (1, 2)],
    );
    let mut refinement = Refinement::new(
        &graph,
        &bodies,
        PlacementOrder {
            obstacles: &order,
            entities: &order,
        },
    )
    .unwrap();
    refinement
        .scorer
        .set_global_proximity(vec![vec![3], vec![], vec![], vec![], vec![]], Vec::new());
    let flat = FlatTerms::new(&refinement);
    let geometry: Vec<Geometry> = bodies
        .iter()
        .map(|node| [node.x, node.y, node.width, node.height].map(f64::to_bits))
        .collect();
    let reads = &flat.dependencies[0];
    assert_eq!(reads, &[0, 1, 2, 3]);
    let term = TermScore {
        value: 0.0,
        units: 0,
        region: region(&geometry, reads),
    };
    assert!(!flat.crossing_endpoints[4]);
    for (node, x, y, dirty) in [
        (2, 2000.0, 1000.0, true),
        (3, 1600.0, 1000.0, true),
        (4, 1900.0, 600.0, false),
        (4, 0.0, 80.0, true),
    ] {
        let mut trial = geometry.clone();
        trial[node][0] = f64::to_bits(x);
        trial[node][1] = f64::to_bits(y);
        assert_eq!(term.invalidated(reads, &changed(&geometry, &trial)), dirty);
        assert_eq!(term.invalidated(reads, &changed(&trial, &geometry)), dirty);
    }
}
