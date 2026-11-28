use serde::Deserialize;
use serde_json::{Value, json};

use super::proof::{CoreCapture, PlacedCapture, checkpoint};
use super::*;
use crate::layout_graph::tree_preprocess::tests::{extract_root, mixed_tree_graph};
use crate::{Graph, go_rand::GoRand};

#[test]
fn publishing_go_portable_core_preserves_both_attachment_orders() {
    #[derive(Deserialize)]
    struct Case {
        seed: i64,
        core: CoreCapture,
        expected: PlacedCapture,
    }
    let graphs: Vec<Value> =
        serde_json::from_str(include_str!("../tree_preprocess/fixtures.json")).unwrap();
    let measured: Graph = serde_json::from_value(
        graphs
            .into_iter()
            .find(|entry| entry["name"] == "publishing-flow")
            .unwrap()["input"]
            .clone(),
    )
    .unwrap();
    let Case {
        seed,
        core,
        expected,
    } = serde_json::from_str(include_str!("publishing.json")).unwrap();
    assert_eq!(checkpoint(&measured, seed, core).unwrap(), expected);
}

#[test]
fn placement_trees_do_not_merge_disconnected_sentinels() {
    let graph = graph_with_ids(
        &[101, 102, 103, 104, 201, 202, 203, 204],
        &[
            (0, 1, true),
            (0, 2, true),
            (0, 3, true),
            (4, 5, false),
            (4, 6, false),
            (4, 7, false),
        ],
    );
    let (detached, component) = workspace(&graph);
    assert_eq!(
        detached
            .tree_roots
            .iter()
            .filter(|roots| !roots.is_empty())
            .count(),
        2
    );
    let tiles = make_tiles(&graph, &detached, &component, &mut tree_work(MAX_WORK)).unwrap();
    assert_eq!(tiles.len(), 2);
    for tile in tiles {
        let sentinel = tile.nodes[0].node;
        for &child in &tile.nodes[0].children {
            let edge = &graph.edges[tile.nodes[child].edge.unwrap()];
            assert!(edge.from == sentinel || edge.to == sentinel);
        }
    }
}

#[test]
fn build_placement_trees_for_isolated_tree() {
    let graph = graph_with_ids(
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
        &[
            (0, 1, true),
            (2, 1, true),
            (3, 1, true),
            (4, 0, true),
            (4, 5, true),
            (4, 6, true),
            (0, 8, true),
            (8, 9, true),
            (8, 10, true),
            (0, 7, false),
            (7, 11, true),
            (7, 12, true),
        ],
    );
    let (detached, component) = workspace(&graph);
    let tiles = make_tiles(&graph, &detached, &component, &mut tree_work(MAX_WORK)).unwrap();
    assert_eq!(tiles.len(), 3);
    let mut groups: Vec<_> = tiles.iter().map(roots).collect();
    for group in &mut groups {
        group.sort_unstable();
    }
    groups.sort_unstable();
    assert_eq!(groups, [vec![1], vec![4], vec![7, 8]]);
}

#[test]
fn placement_trees_in_direction_order() {
    assert_eq!(
        PLACEMENT_DIRECTION_ORDER,
        [
            EdgeDirection::Outwards,
            EdgeDirection::Inwards,
            EdgeDirection::Bidirectional
        ]
    );
    for _ in 0..40 {
        let graph = graph_with_ids(
            &[0, 1, 2, 3, 4, 5, 6],
            &[
                (1, 0, true),
                (2, 0, true),
                (3, 0, true),
                (0, 4, true),
                (0, 5, true),
                (0, 6, true),
            ],
        );
        let (detached, component) = workspace(&graph);
        let tiles = make_tiles(&graph, &detached, &component, &mut tree_work(MAX_WORK)).unwrap();
        assert_eq!(
            tiles.iter().map(roots).collect::<Vec<_>>(),
            [vec![1, 2, 3], vec![4, 5, 6]]
        );
    }
}

#[test]
fn roots_by_tree_direction_uses_descendant_arrows() {
    let mut graph = graph_with_ids(
        &[1, 2, 3, 4, 5],
        &[(4, 0, true), (0, 1, false), (0, 2, true), (2, 3, true)],
    );
    graph.edges[0].source_arrow = true;
    let mut detached = TreePreprocess::from_authored(&graph);
    for (node, member) in detached.members[..4].iter_mut().enumerate() {
        member.sentinel_edge = Some(node);
    }
    detached.members[0].children = vec![1, 2, 3];
    let directions =
        roots_by_tree_direction(&graph, &detached, &[0], &mut tree_work(MAX_WORK)).unwrap();
    assert_eq!(directions, [vec![], vec![0], vec![], vec![]]);
}

#[test]
fn place_trees_mixed() {
    let graph = mixed_tree_graph();
    let detached = extract_root(&graph);
    let mut component =
        ClusterWorkspace::collapse(&graph, &detached, &[], 1, &mut GoRand::new(1)).unwrap();
    assert_eq!(component.nodes, [Endpoint::Node(4), Endpoint::Node(5)]);
    for (node, x) in [(4, 300.0), (5, 800.0)] {
        component.authored[node].position = Some(Point { x, y: 200.0 });
    }

    let placement = place_ordinary_trees(&graph, &detached, &mut component, None, false).unwrap();
    let expected_positions = [
        (300.0, 400.0),
        (300.0, 600.0),
        (300.0, 800.0),
        (300.0, 1000.0),
        (300.0, 200.0),
        (800.0, 200.0),
        (300.0, 0.0),
        (100.0, 200.0),
        (-100.0, 275.0),
        (1000.0, 200.0),
        (1200.0, 200.0),
        (375.0, -200.0),
        (225.0, -200.0),
        (-100.0, 125.0),
        (1400.0, 125.0),
        (1400.0, 275.0),
    ];
    assert_eq!(component.nodes.len(), 16);
    assert_eq!(component.edges.len(), 16);
    for (node, (x, y)) in expected_positions.into_iter().enumerate() {
        assert_eq!(
            component.authored[node].position,
            Some(Point { x, y }),
            "node {node}"
        );
    }
    assert_eq!(placement.attachments.len(), 14);
    for attachment in placement.attachments {
        let expected = match attachment.node {
            0..=3 => Direction::Bottom,
            6 | 11 | 12 => Direction::Top,
            7 | 8 | 13 => Direction::Left,
            9 | 10 | 14 | 15 => Direction::Right,
            node => panic!("unexpected tree attachment {node}"),
        };
        assert_eq!(attachment.orientation, expected, "node {}", attachment.node);
    }
}

#[test]
fn validate_bottom_orientation_rejects_the_child_above_the_parent_bottom() {
    let graph = graph_with_ids(&[1, 2], &[(1, 0, false)]);
    let tile = caption_fixture_tile(&graph, &[1]);
    let mut bodies = [body(0.0, 0.0, 10.0, 10.0), body(0.0, 20.0, 10.0, 10.0)];
    assert_eq!(validate_bottom_orientation(&tile, &bodies, true), Ok(()));
    bodies[1].y = 5.0;
    assert_eq!(
        validate_bottom_orientation(&tile, &bodies, true),
        Err(Error::InvalidGraph)
    );
}

#[test]
fn tree_caption_positioning_validates_all_children_before_publication() {
    let mut graph = graph_with_ids(&[1, 2, 3], &[(1, 0, false), (2, 0, false)]);
    graph.edges[0].label = Some(crate::layout_graph::Label {
        text: String::new(),
        width: 0.0,
        height: 0.0,
    });
    graph.edges[0].min_height = 10.0;
    let tile = caption_fixture_tile(&graph, &[1, 2]);
    let mut bodies = [
        body(0.0, 0.0, 10.0, 10.0),
        body(0.0, 20.0, 10.0, 10.0),
        body(20.0, 5.0, 10.0, 10.0),
    ];
    let originals = graph.edges.clone();
    let result = caption_attachments(&graph, &tile, &bodies, Direction::Bottom, true);
    assert!(matches!(result, Err(Error::InvalidGraph)));
    assert_eq!(graph.edges, originals);

    bodies[2].y = 20.0;
    let next = caption_attachments(&graph, &tile, &bodies, Direction::Bottom, true).unwrap();
    assert!(next[0].1.hint.is_some());
}

#[test]
fn failing_tree_caption_positioning_preserves_preexisting_orientation() {
    let graph = graph_with_ids(&[1, 2], &[(1, 0, false)]);
    let tile = caption_fixture_tile(&graph, &[1]);
    let mut bodies = [body(10.0, 20.0, 10.0, 20.0), body(10.0, 20.0, 6.0, 8.0)];
    let authored = bodies;
    let result = caption_attachments(&graph, &tile, &bodies, Direction::Right, true);
    assert!(matches!(result, Err(Error::InvalidGraph)));
    assert_eq!(bodies, authored);

    bodies[1].x = 30.0;
    assert!(caption_attachments(&graph, &tile, &bodies, Direction::Right, true).is_ok());
}

fn caption_fixture_tile(graph: &LayoutGraph, roots: &[usize]) -> Tile {
    let mut detached = TreePreprocess::from_authored(graph);
    for (edge, &root) in roots.iter().enumerate() {
        detached.members[root].sentinel_edge = Some(edge);
    }
    Tile::new(0, roots, &detached, &mut tree_work(MAX_WORK)).unwrap()
}

fn body(x: f64, y: f64, width: f64, height: f64) -> Box {
    Box {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn orientation_trial_checks_cancellation_before_work() {
    use std::cell::Cell;

    let graph = graph_with_ids(&[1], &[]);
    let (detached, mut component) = workspace(&graph);
    component.authored[0].position = Some(Point { x: 0.0, y: 0.0 });
    let tile = Tile::new(0, &[], &detached, &mut tree_work(MAX_WORK)).unwrap();
    let canceled = Cell::new(false);
    let signal = || {
        canceled
            .get()
            .then_some(crate::limits::CancelReason::Cancelled)
    };
    let mut work = Work::new(Cancellation::Signal(&signal), MAX_WORK).unwrap();
    canceled.set(true);

    let mut trial = TrialPlacement {
        graph: &graph,
        component: &component,
        tile: &tile,
        authored: None,
        used: &[],
        isolated: true,
        work: &mut work,
    };
    assert!(matches!(
        trial.trial(Direction::Left, false),
        Err(Error::Cancelled)
    ));
    assert_eq!(work.0.used(), 0);
}

#[test]
fn aspect_ratio_charges_all_caption_peers_and_active_edges() {
    let mut exact = tree_work(15);
    assert_eq!(charge_aspect_ratio(3, 3, &mut exact), Ok(()));
    assert_eq!(exact.0.used(), 15);
    let bodies = [20.0, 40.0, 60.0].map(|x| body(x, 0.0, 10.0, 10.0));
    assert_eq!(aspect_ratio(bodies.into_iter()), 5.0);
    assert_eq!(
        charge_aspect_ratio(3, 3, &mut tree_work(14)),
        Err(Error::WorkLimit)
    );
}

#[test]
fn place_trees_calibrated_budget_accepts_representative_stress() {
    for (wide, deep) in [(48, 0), (64, 0), (0, 240)] {
        let (graph, detached, mut component) = stressed_placement(wide, deep);
        let expected = wide * 3 + if deep == 0 { 0 } else { deep + 2 };
        let placed = place_ordinary_trees(&graph, &detached, &mut component, None, false).unwrap();
        assert_eq!(
            placed.attachments.len(),
            expected,
            "wide={wide} deep={deep}"
        );
        assert_eq!(component.nodes.len(), graph.nodes.len());
        assert_eq!(component.edges.len(), graph.edges.len());
    }
}

#[test]
fn place_trees_calibrated_budget_bounds_measured_stress() {
    // These are the two measured pinned Go fixture constants used by its test.
    const MEASURED_WIDE_64: i64 = 22_133_252;
    const MEASURED_WIDE_96: i64 = 69_067_924;
    assert!(std::hint::black_box(MAX_WORK) >= 3 * MEASURED_WIDE_64);
    assert!(std::hint::black_box(MAX_WORK) < MEASURED_WIDE_96);
}

#[test]
fn place_trees_accepts_the_exact_required_work_limit() {
    let (graph, detached, mut component) = stressed_placement(4, 0);
    let required = measured_placement_work(&graph, &detached, &component);
    let mut work = tree_work(required);
    let placement =
        place_ordinary_trees_with_work(&graph, &detached, &mut component, None, false, &mut work)
            .unwrap();
    assert_eq!(placement.attachments.len(), 12);
    assert_eq!(work.0.used(), required);
}

#[test]
fn place_trees_rejects_one_unit_less_without_publishing_the_draft() {
    let (graph, detached, mut component) = stressed_placement(4, 0);
    let required = measured_placement_work(&graph, &detached, &component);
    let before = component.capture(&graph);
    let result = place_ordinary_trees_with_work(
        &graph,
        &detached,
        &mut component,
        None,
        false,
        &mut tree_work(required - 1),
    );
    assert!(matches!(result, Err(Error::WorkLimit)));
    assert_eq!(component.capture(&graph), before);
}

fn measured_placement_work(
    graph: &LayoutGraph,
    detached: &TreePreprocess,
    component: &ClusterWorkspace,
) -> i64 {
    let mut copy = component.clone();
    let mut work = tree_work(MAX_WORK);
    place_ordinary_trees_with_work(graph, detached, &mut copy, None, false, &mut work).unwrap();
    assert!(work.0.used() > 0);
    work.0.used()
}

fn stressed_placement(wide: usize, deep: usize) -> (LayoutGraph, TreePreprocess, ClusterWorkspace) {
    let mut ids = vec![1, 2, 3];
    let mut edges = vec![(0, 1, false), (1, 2, false), (2, 0, false)];
    for offset in 0..wide {
        let root = ids.len();
        let id = 1000 + 3 * i64::try_from(offset).unwrap();
        ids.extend([id, id + 1, id + 2]);
        edges.extend([
            (0, root, false),
            (root, root + 1, false),
            (root, root + 2, false),
        ]);
    }
    if deep != 0 {
        let mut prior = 0;
        for offset in 0..deep {
            let node = ids.len();
            ids.push(10_000 + i64::try_from(offset).unwrap());
            edges.push((prior, node, false));
            prior = node;
        }
        edges.extend([(prior, ids.len(), false), (prior, ids.len() + 1, false)]);
        ids.extend([20_000, 20_001]);
    }
    let graph = graph_with_ids(&ids, &edges);
    let (detached, mut component) = workspace(&graph);
    assert_eq!(
        component.nodes,
        [Endpoint::Node(0), Endpoint::Node(1), Endpoint::Node(2)]
    );
    for (node, body) in component.authored.iter_mut().take(3).enumerate() {
        body.position = Some(Point {
            x: f64::from(u32::try_from(node + 1).unwrap()) * 20.0,
            y: 0.0,
        });
    }
    (graph, detached, component)
}

fn tree_work(limit: i64) -> Work<'static> {
    Work::new(Cancellation::None, limit).unwrap()
}

fn roots(tile: &Tile) -> Vec<usize> {
    tile.nodes[0]
        .children
        .iter()
        .map(|&slot| tile.nodes[slot].node)
        .collect()
}

fn workspace(graph: &LayoutGraph) -> (TreePreprocess, ClusterWorkspace) {
    let detached = graph.tree_preprocess().unwrap();
    let component =
        ClusterWorkspace::collapse(graph, &detached, &[], 1, &mut GoRand::new(1)).unwrap();
    (detached, component)
}

fn graph_with_ids(ids: &[i64], edges: &[(usize, usize, bool)]) -> LayoutGraph {
    let nodes: Vec<_> = (0..ids.len())
        .map(|index| {
            json!({
                "id": format!("n{index}"), "shape": "rect", "isGroup": false,
                "width": 10, "height": 10, "label": "", "labelWidth": 0, "labelHeight": 0
            })
        })
        .collect();
    let edges: Vec<_> = edges.iter().enumerate().map(|(index, &(source, target, directed))| json!({
        "id": format!("e{index}"), "source": format!("n{source}"), "target": format!("n{target}"),
        "sourceArrow": false, "targetArrow": directed, "label": "", "labelWidth": 0, "labelHeight": 0
    })).collect();
    let graph: Graph = serde_json::from_value(json!({ "nodes": nodes, "edges": edges })).unwrap();
    let mut graph = LayoutGraph::translate(&graph).unwrap();
    for (node, id) in graph.nodes.iter_mut().zip(ids) {
        node.id = *id;
    }
    graph
}
