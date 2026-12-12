use super::*;
use crate::quality::PositionedNode;

fn body(x: f64, y: f64, width: f64, height: f64) -> PositionedNode {
    PositionedNode {
        body: Box {
            x,
            y,
            width,
            height,
        },
        container: None,
        effective_container: None,
        ancestry_parent: None,
        is_container: false,
        clustered: false,
        label: None,
        outside_label: false,
        icon: None,
        outside_icon_reserve: None,
        fixed_top_left: None,
        modifier_extension: None,
        loop_offsets: [0.0; 4],
    }
}

#[test]
fn loop_conflicts_cannot_be_traded_for_other_pairs_or_more_crossings() {
    let body = Item::new(1, Part::NodeBody);
    let route = Item::new(3, Part::EdgeRoute);
    let source = Item::new(3, Part::SourceText);
    let target = Item::new(3, Part::TargetText);
    let crossing = Item::new(4, Part::EdgeRoute);
    let mut before = LoopInspection::default();
    before.add(body, route, 1, true);
    before.add(source, target, 1, true);
    before.add(crossing, route, 1, false);

    let mut after = LoopInspection::default();
    after.add(target, source, 1, true);
    assert!(after.improves(&before));
    for replacement in [
        Item::new(2, Part::NodeBody),
        Item::new(3, Part::NodeText),
        Item::new(5, Part::EdgeRoute),
    ] {
        let mut moved = LoopInspection::default();
        moved.add(replacement, route, 1, false);
        assert!(!moved.improves(&before));
    }
    after.add(route, crossing, 2, false);
    assert!(!after.improves(&before));
}

#[test]
fn nonrectangular_bounds_can_veto_but_cannot_trigger_a_loop_trial() {
    let mut graph = PositionedGraph {
        nodes: vec![body(0.0, 0.0, 40.0, 40.0), body(10.0, 10.0, 40.0, 40.0)],
        edges: Vec::new(),
        detached_ancestry: Vec::new(),
    };
    let nodes = [
        LoopNode {
            id: 1,
            rectangular: true,
            invisible: false,
            has_loop_offsets: true,
        },
        LoopNode {
            id: 2,
            rectangular: false,
            invisible: false,
            has_loop_offsets: false,
        },
    ];
    let before = inspect_loop_clearance(&graph, &nodes, &[], None).unwrap();
    assert_eq!(before.conflicts(), 0);
    assert_eq!(before.pairs.len(), 1);
    assert!(!before.preserves(&LoopInspection::default()));

    graph.edges.push(PositionedEdge {
        source: 0,
        target: 1,
        points: Vec::new(),
        label: None,
        label_is_positioned: false,
        source_arrowhead_label: None,
        target_arrowhead_label: None,
    });
    let mut edge = LoopEdge {
        id: 3,
        invisible: false,
        curved: true,
    };
    let incomplete = inspect_loop_clearance(&graph, &nodes, &[edge], None).unwrap();
    assert!(incomplete.incomplete);
    assert!(!incomplete.preserves(&before));
    edge.invisible = true;
    let invisible = inspect_loop_clearance(&graph, &nodes, &[edge], None).unwrap();
    assert!(invisible.preserves(&before));
}

#[test]
fn loop_inspection_pair_limit_makes_the_candidate_ineligible() {
    let mut crowded = LoopInspection::default();
    for id in 1..=4097 {
        crowded.add(
            Item::new(0, Part::NodeBody),
            Item::new(id, Part::EdgeRoute),
            1,
            true,
        );
    }
    assert_eq!(crowded.pairs.len(), MAX_COLLISION_PAIRS);
    assert_eq!(crowded.conflicts(), 0);
    assert!(!LoopInspection::default().preserves(&crowded));
}

#[test]
#[ignore = "parity: needs TALA_TEST_LOOP_SCOPE_ORACLE from the pinned Go oracle"]
fn pinned_go_loop_scope_preserves_route_and_caption_pair_identities() {
    #[derive(Deserialize)]
    struct Record {
        name: String,
        graph: PositionedGraph,
        nodes: Vec<LoopNode>,
        edges: Vec<LoopEdge>,
        expected: serde_json::Value,
        against: Option<String>,
        improves: Option<bool>,
        preserves: Option<bool>,
    }

    let path =
        std::env::var_os("TALA_TEST_LOOP_SCOPE_ORACLE").expect("set TALA_TEST_LOOP_SCOPE_ORACLE");
    let records: Vec<Record> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(records.len(), 9);
    let mut inspected = BTreeMap::new();
    for record in records {
        let report =
            inspect_loop_clearance(&record.graph, &record.nodes, &record.edges, None).unwrap();
        assert_eq!(
            serde_json::to_value(report.checkpoint()).unwrap(),
            record.expected,
            "{}",
            record.name
        );
        if let Some(prior) = &record.against {
            let before = &inspected[prior];
            assert_eq!(
                Some(report.improves(before)),
                record.improves,
                "{}",
                record.name
            );
            assert_eq!(
                Some(report.preserves(before)),
                record.preserves,
                "{}",
                record.name
            );
        }
        assert!(inspected.insert(record.name, report).is_none());
    }
}
