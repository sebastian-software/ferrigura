//! The hook for a node placement of the caller's (`ferrigura_elk::placement`): it runs for a graph
//! with the network simplex placement and nowhere else, and a layout without it is ELK's.

use std::cell::RefCell;
use std::rc::Rc;

use ferrigura_elk::json::JsonNode;
use ferrigura_elk::placement::{
    Kind, Layers, Node, Placement, layout_graph_with_owned, layout_with,
};
use serde_json::json;

/// A graph from top to bottom with nodes of 100 by 40 and the given edges.
fn graph(strategy: &str, nodes: &[&str], edges: &[(&str, &str)]) -> JsonNode {
    serde_json::from_value(json!({
        "id": "root",
        "layoutOptions": {
            "elk.algorithm": "elk.layered",
            "elk.direction": "DOWN",
            "elk.layered.nodePlacement.strategy": strategy,
        },
        "children": nodes
            .iter()
            .map(|id| json!({ "id": id, "width": 100, "height": 40 }))
            .collect::<Vec<_>>(),
        "edges": edges
            .iter()
            .enumerate()
            .map(|(index, (from, to))| {
                json!({ "id": format!("e{index}"), "sources": [from], "targets": [to] })
            })
            .collect::<Vec<_>>(),
    }))
    .expect("a graph")
}

/// The left edge of a node.
fn left(layout: &JsonNode, id: &str) -> f64 {
    layout
        .children
        .iter()
        .find(|node| node.id == id)
        .expect("the node")
        .x
        .expect("a place")
}

const FAN: [&str; 3] = ["top", "left", "right"];
const FAN_EDGES: [(&str, &str); 2] = [("top", "left"), ("top", "right")];

/// Moves every node by 500 along its layer.
struct Shifted;

impl Placement for Shifted {
    fn place(&self, layers: &mut Layers) {
        // The view is the graph: three nodes in two layers, two edges, a port for each end.
        assert_eq!(
            layers.layers.iter().map(Vec::len).collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(layers.nodes.iter().all(|node| node.kind == Kind::Node));
        assert_eq!((layers.edges.len(), layers.ports.len()), (2, 4));
        assert_eq!(layers.nodes[layers.layers[1][1]].gap, 120.0);
        for node in &mut layers.nodes {
            node.place += 500.0;
        }
    }
}

/// Places the nodes by the lengths of the steps alone, with the same weight for each edge.
struct Solved;

impl Placement for Solved {
    fn place(&self, layers: &mut Layers) {
        let places = layers.solve(&vec![1.0; layers.edges.len()]);
        for (node, place) in places.into_iter().enumerate() {
            layers.nodes[node].place = place;
        }
        // One of the two edges of the fan is straight, as the lengths ask.
        assert!((0..layers.edges.len()).any(|edge| layers.step(edge) == 0.0));
    }
}

/// Puts the second node of each layer on the first.
struct Overlapping;

impl Placement for Overlapping {
    fn place(&self, layers: &mut Layers) {
        for members in layers.layers.clone() {
            for pair in members.windows(2) {
                layers.nodes[pair[1]].place = layers.nodes[pair[0]].place;
            }
        }
    }
}

#[test]
fn the_places_of_the_callers_placement_are_the_layouts() {
    let input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let plain = ferrigura_elk::layout(&input, false)
        .expect("a layout")
        .graph;
    let shifted = layout_with(&input, false, Shifted).expect("a layout").graph;
    // The drawing starts at the same corner, so a common shift leaves every node where it was.
    for node in FAN {
        assert_eq!(left(&shifted, node), left(&plain, node), "{node}");
    }
    let solved = layout_with(&input, false, Solved).expect("a layout").graph;
    assert_eq!(
        left(&solved, "right") - left(&solved, "left"),
        left(&plain, "right") - left(&plain, "left")
    );
}

#[test]
fn a_placement_that_breaks_the_least_distances_is_dropped() {
    let input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let plain = ferrigura_elk::layout(&input, false).expect("a layout");
    let dropped = layout_with(&input, false, Overlapping).expect("a layout");
    assert_eq!(
        serde_json::to_value(&plain.graph).unwrap(),
        serde_json::to_value(&dropped.graph).unwrap()
    );
}

#[test]
fn the_caller_can_choose_brandes_koepf_before_refinement() {
    struct UseBrandesKoepf;

    impl Placement for UseBrandesKoepf {
        fn use_brandes_koepf(&self, layered_nodes: usize, layered_edges: usize) -> bool {
            assert_eq!(layered_nodes, FAN.len());
            assert_eq!(layered_edges, FAN_EDGES.len());
            true
        }

        fn place(&self, _: &mut Layers) {
            panic!("the caller chose Brandes & Koepf");
        }
    }

    let input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let hooked = layout_with(&input, false, UseBrandesKoepf)
        .expect("a layout")
        .graph;
    let bk = graph("BRANDES_KOEPF", &FAN, &FAN_EDGES);
    let plain = ferrigura_elk::layout(&bk, false).expect("a layout").graph;
    for node in FAN {
        assert_eq!(left(&hooked, node), left(&plain, node), "{node}");
    }
}

#[test]
fn another_placement_strategy_is_left_alone() {
    /// Fails when it is run.
    struct Unused;
    impl Placement for Unused {
        fn place(&self, _: &mut Layers) {
            panic!("the placement ran for a graph that does not place with network simplex");
        }
    }
    let input = graph("BRANDES_KOEPF", &FAN, &FAN_EDGES);
    let plain = ferrigura_elk::layout(&input, false).expect("a layout");
    let hooked = layout_with(&input, false, Unused).expect("a layout");
    assert_eq!(
        serde_json::to_value(&plain.graph).unwrap(),
        serde_json::to_value(&hooked.graph).unwrap()
    );
}

#[test]
fn the_placement_ends_with_its_layout() {
    let input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let before = ferrigura_elk::layout(&input, false).expect("a layout");
    layout_with(&input, false, Solved).expect("a layout");
    let after = ferrigura_elk::layout(&input, false).expect("a layout");
    assert_eq!(
        serde_json::to_value(&before.graph).unwrap(),
        serde_json::to_value(&after.graph).unwrap()
    );
}

/// A graph as a placement got it: whether ELK had placed it, and the kinds of the nodes of each layer.
type Seen = (bool, Vec<Vec<Kind>>);

/// Pushes the nodes of each layer to its start, and records the graphs it places.
struct Stacked(Rc<RefCell<Vec<Seen>>>);

impl Placement for Stacked {
    fn place(&self, layers: &mut Layers) {
        let mut kinds = Vec::new();
        for members in &layers.layers {
            for pair in members.windows(2) {
                let apart = layers.nodes[pair[1]].place - layers.nodes[pair[0]].place;
                assert!(layers.placed || apart <= layers.nodes[pair[1]].gap);
            }
            let mut place = 0.0;
            for &node in members {
                place += layers.nodes[node].gap;
                layers.nodes[node].place = place;
            }
            kinds.push(
                members
                    .iter()
                    .map(|&node| layers.nodes[node].kind)
                    .collect(),
            );
        }
        self.0.borrow_mut().push((layers.placed, kinds));
    }

    fn runs_unplaced(&self) -> bool {
        true
    }
}

/// The layout of a graph by [`Stacked`], without a trace, and the graphs it placed.
fn stacked(input: JsonNode) -> (JsonNode, Vec<Seen>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let layout = layout_graph_with_owned(input, Stacked(Rc::clone(&seen))).expect("a layout");
    (layout, seen.take())
}

/// The layers of the fan in what [`Stacked`] records.
fn fan_layers() -> Vec<Vec<Kind>> {
    vec![vec![Kind::Node], vec![Kind::Node; 2]]
}

#[test]
fn a_placement_that_needs_no_places_runs_in_place_of_elks() {
    let input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let (layout, seen) = stacked(input.clone());
    assert_eq!(seen, [(false, fan_layers())]);
    // Both layers start at the padding of 12, and the second node is a width and a spacing on.
    assert_eq!(FAN.map(|node| left(&layout, node)), [12.0, 12.0, 132.0]);

    // A trace shows ELK's placement, so that one runs first. The result is the same.
    let seen = Rc::new(RefCell::new(Vec::new()));
    let traced = layout_with(&input, true, Stacked(Rc::clone(&seen)))
        .expect("a layout")
        .graph;
    assert_eq!(seen.take(), [(true, fan_layers())]);
    assert_eq!(
        serde_json::to_value(&layout).unwrap(),
        serde_json::to_value(&traced).unwrap()
    );
}

#[test]
fn elk_places_what_a_placement_without_places_breaks() {
    /// Puts all nodes on one place.
    struct Piled;
    impl Placement for Piled {
        fn place(&self, layers: &mut Layers) {
            for node in &mut layers.nodes {
                node.place = 0.0;
            }
        }
        fn runs_unplaced(&self) -> bool {
            true
        }
    }
    let input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let plain = ferrigura_elk::layout(&input, false).expect("a layout");
    let dropped = layout_graph_with_owned(input, Piled).expect("a layout");
    assert_eq!(
        serde_json::to_value(&plain.graph).unwrap(),
        serde_json::to_value(&dropped).unwrap()
    );
}

#[test]
fn elk_places_a_graph_first_whose_lengths_its_solver_may_not_compute_exactly() {
    let mut input = graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES);
    let wide = f64::from(1 << 26);
    input.children[1].width = Some(wide);
    let (layout, seen) = stacked(input);
    assert_eq!(seen, [(true, fan_layers())]);
    assert_eq!(
        FAN.map(|node| left(&layout, node)),
        [12.0, 12.0, 12.0 + wide + 20.0]
    );
}

#[test]
fn elk_places_a_flexible_node_first() {
    let mut input = serde_json::to_value(graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES)).unwrap();
    input["children"][0]["layoutOptions"] =
        json!({ "elk.layered.nodePlacement.networkSimplex.nodeFlexibility": "NODE_SIZE" });
    let (_, seen) = stacked(serde_json::from_value(input).unwrap());
    assert_eq!(seen, [(true, fan_layers())]);
}

#[test]
fn the_layers_hold_the_bends_and_the_labels_of_the_edges() {
    // A label takes a layer between two nodes, which the edge past them crosses. A self-loop
    // takes none.
    let edges = [("a", "b"), ("b", "c"), ("a", "c"), ("b", "b")];
    let mut input =
        serde_json::to_value(graph("NETWORK_SIMPLEX", &["a", "b", "c"], &edges)).unwrap();
    input["edges"][0]["labels"] = json!([{ "text": "x", "width": 30, "height": 20 }]);
    let (_, mut seen) = stacked(serde_json::from_value(input).unwrap());
    for layer in &mut seen[0].1 {
        layer.sort_by_key(|&kind| kind as usize);
    }
    let layers = vec![
        vec![Kind::Node],
        vec![Kind::Bend, Kind::Label],
        vec![Kind::Node, Kind::Bend],
        vec![Kind::Node],
    ];
    assert_eq!(seen, [(false, layers)]);
}

#[test]
fn an_edge_into_a_group_starts_at_the_border_of_the_groups_layers() {
    let mut input =
        serde_json::to_value(graph("NETWORK_SIMPLEX", &["a", "g"], &[("a", "x")])).unwrap();
    input["layoutOptions"]["elk.hierarchyHandling"] = json!("INCLUDE_CHILDREN");
    input["children"][1] = json!({
        "id": "g",
        "layoutOptions": { "elk.layered.nodePlacement.strategy": "NETWORK_SIMPLEX" },
        "children": [{ "id": "x", "width": 100, "height": 40 }],
    });
    let (_, seen) = stacked(serde_json::from_value(input).unwrap());
    let [group, root] = [Kind::Border, Kind::Node].map(|kind| vec![vec![kind], vec![Kind::Node]]);
    assert_eq!(seen, [(false, group), (false, root)]);
}

#[test]
fn a_graph_with_an_edge_that_turns_inside_a_layer_keeps_elks_placement() {
    // The edge leaves a port at the side of the node, or one that faces away from its target.
    for side in ["EAST", "NORTH"] {
        let mut input = serde_json::to_value(graph("NETWORK_SIMPLEX", &FAN, &FAN_EDGES)).unwrap();
        input["children"][0]["ports"] = json!([{ "id": "p", "width": 5, "height": 5,
            "layoutOptions": { "elk.port.side": side } }]);
        input["children"][0]["layoutOptions"] = json!({ "elk.portConstraints": "FIXED_SIDE" });
        input["edges"][0]["sources"] = json!(["p"]);
        let input: JsonNode = serde_json::from_value(input).unwrap();
        let plain = ferrigura_elk::layout(&input, false).expect("a layout");
        let (layout, seen) = stacked(input);
        assert_eq!(seen, [], "{side}");
        assert_eq!(
            serde_json::to_value(&plain.graph).unwrap(),
            serde_json::to_value(&layout).unwrap(),
            "{side}"
        );
    }
}

/// Layers of nodes without edges, given by the least distances of the nodes.
fn without_edges(gaps: &[&[f64]]) -> Layers {
    let mut nodes = Vec::new();
    let mut layers = Vec::new();
    for gaps in gaps {
        layers.push((nodes.len()..nodes.len() + gaps.len()).collect());
        nodes.extend(gaps.iter().map(|&gap| Node {
            kind: Kind::Node,
            size: 10.0,
            place: 7.0,
            gap,
            ports: Vec::new(),
        }));
    }
    Layers::new(layers, nodes, Vec::new(), Vec::new())
}

#[test]
fn nodes_without_edges_are_solved_at_their_least_distances() {
    let layers = without_edges(&[&[0.0, 30.0, 50.0], &[0.0], &[0.0, 20.0]]);
    assert_eq!(layers.solve(&[]), [0.0, 30.0, 80.0, 0.0, 0.0, 20.0]);
    // A node may start before the one above it, as far as a distance below zero lets it.
    let overlapping = without_edges(&[&[0.0, 40.0, -10.0]]);
    assert_eq!(overlapping.solve(&[]), [0.0, 40.0, 30.0]);
}
