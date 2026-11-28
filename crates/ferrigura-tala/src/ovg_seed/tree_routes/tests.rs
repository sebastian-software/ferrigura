use super::*;
use crate::ovg_seed::rectangular_tree_visibility;

#[test]
fn add_tree_nodes_shares_occupied_aligned_port() {
    let rect = |id: &str, x, y, width, height| NodeGeometry {
        id: id.into(),
        x,
        y,
        width,
        height,
    };
    let nodes = [
        rect("1", 0.0, 0.0, 101.0, 100.0),
        rect("2", 0.0, 200.0, 100.0, 100.0),
        rect("3", 41.0, 200.0, 20.0, 20.0),
    ];
    for from_child in [false, true] {
        let edge = if from_child { [1, 0] } else { [0, 1] };
        let (visibility, plans) = rectangular_tree_visibility(
            &nodes,
            &[edge],
            0,
            &[Connector {
                edge: 0,
                parent: 0,
                child: 1,
                orientation: Direction::Bottom,
                from_child,
                parent_arrow: false,
                fixed: false,
            }],
        )
        .unwrap();
        let aligned = Point { x: 51.0, y: 200.0 };
        let (index, canonical) = visibility
            .vertices
            .iter()
            .enumerate()
            .find(|(_, node)| node.point == aligned)
            .unwrap();
        assert!(canonical.owners.iter().any(|owner| owner.node == 2));
        assert!(
            canonical
                .owners
                .iter()
                .any(|owner| owner.node == 1 && owner.sides & 1 != 0)
        );
        assert!(visibility.ports_by_node[1].contains(&index));
        let [plan] = plans.as_slice() else {
            panic!("expected one tree connector")
        };
        assert_eq!(
            if from_child {
                plan.source_port
            } else {
                plan.target_port
            },
            aligned
        );
    }
}
