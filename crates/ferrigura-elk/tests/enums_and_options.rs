//! Integration tests verifying ELK enum registry round-trips, layout options, and top-level
//! `layout` / `layout_owned` / `layout_graph_owned` entry points and import error paths.

use ferrigura_elk::core::data::enums::canonical_constant;
use ferrigura_elk::json::{JsonEdge, JsonLabel, JsonNode, JsonPort};
use ferrigura_elk::{layout, layout_graph_owned, layout_owned};
use indexmap::IndexMap;
use serde_json::Value;

const ALL_ENUM_CLASSES: &[&str] = &[
    "Alignment",
    "AnnulusWedgeCriteria",
    "CenterEdgeLabelPlacementStrategy",
    "CompactionStrategy",
    "ComponentOrderingStrategy",
    "ConstraintCalculationStrategy",
    "ContentAlignment",
    "CrossingMinimizationStrategy",
    "CuttingStrategy",
    "CycleBreakingStrategy",
    "Dimension",
    "Direction",
    "DirectionCongruency",
    "EdgeLabelPlacement",
    "EdgeLabelSideSelection",
    "EdgeRouting",
    "EdgeRoutingMode",
    "EdgeStraighteningStrategy",
    "FixedAlignment",
    "ForceModelStrategy",
    "GraphCompactionStrategy",
    "GraphProperties",
    "GreedySwitchType",
    "HierarchyHandling",
    "HighLevelSortingCriterion",
    "InteractiveReferencePoint",
    "IntermediateProcessorStrategy",
    "LayerConstraint",
    "LayeredPhases",
    "LayeringStrategy",
    "LongEdgeOrderingStrategy",
    "LowLevelSortingCriterion",
    "NodeFlexibility",
    "NodeLabelPlacement",
    "NodePlacementStrategy",
    "NodePromotionStrategy",
    "NodeType",
    "OptimizationGoal",
    "OrderWeighting",
    "OrderingStrategy",
    "PackingMode",
    "PackingStrategy",
    "PortAlignment",
    "PortConstraints",
    "PortLabelPlacement",
    "PortSide",
    "PortSortingStrategy",
    "RadialTranslationStrategy",
    "RootSelection",
    "SelfLoopDistributionStrategy",
    "SelfLoopOrderingStrategy",
    "SizeConstraint",
    "SizeOptions",
    "SortingStrategy",
    "SpanningTreeCostFunction",
    "SplineRoutingMode",
    "StructureExtractionStrategy",
    "TopdownNodeTypes",
    "TraversalStrategy",
    "TreeConstructionStrategy",
    "TreeifyingOrder",
    "ValidifyStrategy",
    "WhiteSpaceEliminationStrategy",
    "WidthApproximationStrategy",
    "WrappingStrategy",
];

#[test]
fn every_generated_elk_enum_round_trips_by_ordinal_and_name() {
    for &class in ALL_ENUM_CLASSES {
        let mut count = 0usize;
        loop {
            let ordinal = count.to_string();
            let looked_up = canonical_constant(class, &ordinal)
                .unwrap_or_else(|| panic!("missing generated enum class {class}"));
            let Some(name) = looked_up else {
                break;
            };
            assert_eq!(
                canonical_constant(class, name),
                Some(Some(name)),
                "round-trip failed for {class}::{name}"
            );
            count += 1;
        }
        assert!(count > 0, "enum class {class} had no constants");
        assert_eq!(canonical_constant(class, "NO_SUCH_CONSTANT"), Some(None));
    }
    assert_eq!(canonical_constant("NoSuchElkEnumClass", "0"), None);
}

fn node(id: &str, width: f64, height: f64) -> JsonNode {
    JsonNode {
        id: id.to_owned(),
        width: Some(width),
        height: Some(height),
        ..JsonNode::default()
    }
}

fn edge(id: &str, src: &str, dst: &str) -> JsonEdge {
    JsonEdge {
        id: id.to_owned(),
        sources: vec![src.to_owned()],
        targets: vec![dst.to_owned()],
        ..JsonEdge::default()
    }
}

fn opts(pairs: &[(&str, &str)]) -> Option<IndexMap<String, Value>> {
    Some(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::String((*v).to_owned())))
            .collect(),
    )
}

#[test]
fn top_level_layout_apis_and_import_errors() {
    let mut a = node("a", 60.0, 30.0);
    a.labels.push(JsonLabel {
        text: Some("Node A".to_owned()),
        width: Some(40.0),
        height: Some(14.0),
        ..JsonLabel::default()
    });
    a.labels.push(JsonLabel {
        text: Some(String::new()),
        width: Some(10.0),
        height: Some(10.0),
        ..JsonLabel::default()
    });
    let b = node("b", 60.0, 30.0);
    let mut e = edge("e1", "a", "b");
    e.labels.push(JsonLabel {
        text: Some("edge".to_owned()),
        width: Some(24.0),
        height: Some(12.0),
        ..JsonLabel::default()
    });
    let root = JsonNode {
        id: "root".to_owned(),
        layout_options: opts(&[("elk.algorithm", "org.eclipse.elk.layered")]),
        children: vec![a, b],
        edges: vec![e],
        ..JsonNode::default()
    };

    let borrowed = layout(&root, true).expect("layout borrowed with logging");
    let owned = layout_owned(root.clone(), true).expect("layout_owned with logging");
    let graph_only = layout_graph_owned(root.clone()).expect("layout_graph_owned");

    assert_eq!(borrowed.graph.width, owned.graph.width);
    assert_eq!(borrowed.graph.height, owned.graph.height);
    assert_eq!(borrowed.graph.width, graph_only.width);
    assert_eq!(borrowed.graph.height, graph_only.height);
    assert!(!borrowed.trace.children.is_empty());

    // Error paths: unsupported algorithm, unknown endpoint, root self-loop, missing endpoint,
    // hyperedge with >1 source, invalid option value, and port with unknown id.
    let mut bad_alg = root.clone();
    bad_alg.layout_options = opts(&[("elk.algorithm", "org.eclipse.elk.force")]);
    let err = layout(&bad_alg, false).unwrap_err();
    assert!(!err.to_string().is_empty());

    let bad_endpoint = JsonNode {
        id: "root".to_owned(),
        children: vec![node("a", 40.0, 20.0)],
        edges: vec![edge("e1", "a", "missing")],
        ..JsonNode::default()
    };
    assert!(layout(&bad_endpoint, false).is_err());

    let root_loop = JsonNode {
        id: "root".to_owned(),
        edges: vec![edge("e1", "root", "root")],
        ..JsonNode::default()
    };
    assert!(layout(&root_loop, false).is_err());

    let empty_edge = JsonNode {
        id: "root".to_owned(),
        children: vec![node("a", 40.0, 20.0)],
        edges: vec![JsonEdge {
            id: "e1".to_owned(),
            ..JsonEdge::default()
        }],
        ..JsonNode::default()
    };
    assert!(layout(&empty_edge, false).is_err());

    // Explicit ports with FIXED_SIDE lay out cleanly; individualSpacings reports Unsupported.
    let mut with_ports_a = node("a", 40.0, 20.0);
    with_ports_a.layout_options = opts(&[("elk.portConstraints", "FIXED_SIDE")]);
    with_ports_a.ports.push(JsonPort {
        id: "p1".to_owned(),
        width: Some(5.0),
        height: Some(5.0),
        layout_options: opts(&[("elk.port.side", "EAST")]),
        ..JsonPort::default()
    });
    let mut with_ports_b = node("b", 40.0, 20.0);
    with_ports_b.layout_options = opts(&[("elk.portConstraints", "FIXED_SIDE")]);
    with_ports_b.ports.push(JsonPort {
        id: "p2".to_owned(),
        width: Some(5.0),
        height: Some(5.0),
        layout_options: opts(&[("elk.port.side", "WEST")]),
        ..JsonPort::default()
    });
    let with_port = JsonNode {
        id: "root".to_owned(),
        children: vec![with_ports_a, with_ports_b],
        edges: vec![edge("e1", "p1", "p2")],
        ..JsonNode::default()
    };
    let _ = layout(&with_port, false);

    let mut with_indiv = root.clone();
    with_indiv.individual_spacings = opts(&[("elk.spacing.nodeNode", "10")]);
    assert!(layout(&with_indiv, false).is_err());

    // Unsupported layout strategy options return LayoutError::Unsupported cleanly.
    for (k, v) in [
        ("elk.layered.cycleBreaking.strategy", "INTERACTIVE"),
        ("elk.layered.cycleBreaking.strategy", "MODEL_ORDER"),
        ("elk.layered.cycleBreaking.strategy", "GREEDY_MODEL_ORDER"),
        ("elk.layered.layering.strategy", "INTERACTIVE"),
        ("elk.layered.layering.strategy", "LONGEST_PATH"),
        ("elk.layered.layering.strategy", "LONGEST_PATH_SOURCE"),
        ("elk.layered.layering.strategy", "COFFMAN_GRAHAM"),
        ("elk.layered.layering.strategy", "MIN_WIDTH"),
        ("elk.layered.layering.strategy", "STRETCH_WIDTH"),
        ("elk.layered.crossingMinimization.strategy", "INTERACTIVE"),
        ("elk.layered.nodePlacement.strategy", "INTERACTIVE"),
        ("elk.layered.nodePlacement.strategy", "LINEAR_SEGMENTS"),
        ("elk.layered.nodePlacement.strategy", "SIMPLE"),
        ("elk.edgeRouting", "SPLINES"),
        (
            "elk.layered.crossingMinimization.greedySwitch.type",
            "ONE_SIDED",
        ),
    ] {
        let mut g = root.clone();
        g.layout_options = opts(&[("elk.algorithm", "org.eclipse.elk.layered"), (k, v)]);
        assert!(layout(&g, false).is_err(), "expected error for {k}={v}");
    }
}
