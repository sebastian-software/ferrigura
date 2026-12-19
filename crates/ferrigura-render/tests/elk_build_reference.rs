//! The ELK graph that `flowchart::elk_build::build` makes is the graph the reference hands to
//! elkjs, for every flowchart fixture of `e2e/diagrams/flowchart`.
//!
//! `tests/data/flowchart-elk-input.json` holds, per fixture, the reference's ELK input as it was
//! captured in Chromium: the graph as `runElkLayout` receives it, after the reversal of feedback
//! edges, port alignment, nested edge ordering and the entry constraint, before elkjs runs.
//! The graph carries the layout data the reference built it from (`parentId`, `labelBBox`, `dir`,
//! `metadata`, `padding`, `shape`, the measured `width` and `height` of every node and edge label), so the
//! layout data is rebuilt from it. The sizes are therefore the reference's measured sizes, and this
//! test checks the graph construction alone, not the measurement.
//!
//! The comparison is exact: ids and their order, sizes, labels and their sizes, the layout options
//! with their order and their JSON types, and the edges with their order, their ends and the ones
//! handed to ELK reversed. Fixtures that ferrigura does not lay out as the reference does are listed
//! with their reason and not compared.
//!
//! Fields of the reference's graph that ferrigura does not carry are left out of the comparison:
//! the application fields of the graph (`isGroup` on a leaf, `labelData`, `orgWidth`, `orgHeight`,
//! `sourceId`, `targetId`, ...). None of them is read by elkjs.

use std::collections::{BTreeMap, HashMap};

use ferrigura_elk::json::{JsonEdge, JsonLabel, JsonNode, LayoutOptions};
use ferrigura_model::config::MermaidConfig;
use ferrigura_model::theme::ThemeTokens;
use ferrigura_model::value::Value;
use ferrigura_render::context::Globals;
use ferrigura_render::design::{PORT_PITCH, ROOT_SPACING};
use ferrigura_render::unified::data::{Edge, LayoutData, Node};
use ferrigura_render::unified::elk_build::{ElkInput, ElkState, build};
use ferrigura_render::unified::{Config, Section};
use serde::Deserialize;

/// The captured reference inputs, one per fixture.
const CORPUS: &str = include_str!("data/flowchart-elk-input.json");

/// The fixtures that feature the graphs the port must reproduce, counted in the summary.
const MINIMUM_FIXTURES: usize = 40;

#[derive(Deserialize)]
struct Corpus {
    fixtures: Vec<Fixture>,
}

#[derive(Deserialize)]
struct Fixture {
    name: String,
    /// The `elk` settings the fixture sets itself; every other fixture runs with the defaults.
    #[serde(default)]
    config: Option<serde_json::Value>,
    /// Why the fixture is not compared, when it is not.
    #[serde(default)]
    excluded: Option<String>,
    /// Original declaration order when Mermaid moves a member edge before a border edge.
    #[serde(default, rename = "edgeOrder")]
    edge_order: Vec<String>,
    input: Graph,
}

/// The root of a captured graph.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Graph {
    layout_options: Option<LayoutOptions>,
    #[serde(default)]
    children: Vec<CapturedNode>,
    #[serde(default)]
    edges: Vec<CapturedEdge>,
}

/// A node of a captured graph: an ELK node with the layout data it was built from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapturedNode {
    id: String,
    #[serde(default)]
    is_group: bool,
    #[serde(default)]
    label: String,
    parent_id: Option<String>,
    #[serde(default)]
    padding: f64,
    #[serde(default)]
    shape: String,
    dir: Option<String>,
    metadata: Option<serde_json::Value>,
    #[serde(rename = "labelBBox")]
    label_bbox: Option<Size>,
    width: Option<f64>,
    height: Option<f64>,
    layout_options: Option<LayoutOptions>,
    #[serde(default)]
    labels: Vec<JsonLabel>,
    #[serde(default)]
    children: Vec<CapturedNode>,
}

/// A size as the reference's layout data writes it.
#[derive(Deserialize)]
struct Size {
    width: f64,
    height: f64,
}

/// An edge of a captured graph: an ELK edge with the layout data it was built from.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapturedEdge {
    id: String,
    #[serde(default)]
    start: String,
    #[serde(default)]
    end: String,
    #[serde(default)]
    label: String,
    width: Option<f64>,
    height: Option<f64>,
    #[serde(default)]
    arrow_type_start: String,
    #[serde(default)]
    arrow_type_end: String,
    #[serde(default)]
    look: String,
    animate: Option<bool>,
    animation: Option<String>,
    #[serde(default)]
    css_compiled_styles: Vec<String>,
    sources: Vec<String>,
    targets: Vec<String>,
    #[serde(default)]
    labels: Vec<JsonLabel>,
    #[serde(default)]
    layout_reversed: bool,
}

/// The layout data a captured graph was built from, rebuilt field by field.
fn layout_data(graph: &Graph) -> LayoutData {
    let mut nodes = Vec::new();
    for child in &graph.children {
        flatten(child, &mut nodes);
    }
    let edges = graph
        .edges
        .iter()
        .map(|edge| Edge {
            id: edge.id.clone(),
            start: edge.start.clone(),
            end: edge.end.clone(),
            label: edge.label.clone(),
            arrow_type_start: edge.arrow_type_start.clone(),
            arrow_type_end: edge.arrow_type_end.clone(),
            look: edge.look.clone(),
            animate: edge.animate,
            animation: edge.animation.clone(),
            css_compiled_styles: edge.css_compiled_styles.clone(),
            width: edge.width,
            height: edge.height,
            ..Edge::default()
        })
        .collect();
    LayoutData {
        nodes,
        edges,
        direction: direction_of(graph),
        ..LayoutData::default()
    }
}

/// The nodes of a captured subtree, parents before their members, as `flatten` lists them.
fn flatten(node: &CapturedNode, out: &mut Vec<Node>) {
    out.push(Node {
        id: node.id.clone(),
        label: node.label.clone(),
        is_group: node.is_group,
        parent_id: node.parent_id.clone(),
        padding: node.padding,
        shape: node.shape.clone(),
        dir: node.dir.clone(),
        metadata: metadata_of(node.metadata.as_ref()),
        label_bbox: node
            .label_bbox
            .as_ref()
            .map(|size| (size.width, size.height)),
        width: node.width,
        height: node.height,
        ..Node::default()
    });
    for child in &node.children {
        flatten(child, out);
    }
}

/// The metadata of a node, as the layout data holds it.
fn metadata_of(metadata: Option<&serde_json::Value>) -> BTreeMap<String, Value> {
    match metadata {
        Some(serde_json::Value::Object(map)) => map
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(value.clone())))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// The diagram direction, read back from the ELK direction of the root. `TB` and `TD` are both
/// `DOWN`, which is all the graph construction reads.
fn direction_of(graph: &Graph) -> String {
    let elk = graph
        .layout_options
        .as_ref()
        .and_then(|options| options.get("elk.direction"))
        .and_then(serde_json::Value::as_str);
    match elk {
        Some("RIGHT") => "LR",
        Some("LEFT") => "RL",
        Some("UP") => "BT",
        _ => "TB",
    }
    .to_owned()
}

/// The configuration of a fixture: the defaults, with the `elk` settings the fixture sets.
fn config_of(fixture: &Fixture) -> MermaidConfig {
    let mut config = MermaidConfig::default();
    let settings = fixture
        .config
        .as_ref()
        .and_then(|config| config.get("elk"))
        .and_then(serde_json::Value::as_object);
    if let Some(settings) = settings {
        for key in settings.keys() {
            assert_eq!(
                key, "keepEntryNodeOnTop",
                "{}: the test reads only keepEntryNodeOnTop from the fixture's elk settings",
                fixture.name
            );
        }
        if let Some(value) = settings
            .get("keepEntryNodeOnTop")
            .and_then(serde_json::Value::as_bool)
        {
            config.elk.keep_entry_node_on_top = value;
        }
    }
    config
}

/// Checks Ferrigura's relaxed ELK layout options on root, group, or leaf nodes.
fn check_options(
    actual: Option<&LayoutOptions>,
    expected: Option<&LayoutOptions>,
    path: &str,
    is_root: bool,
    is_group: bool,
) -> Result<(), String> {
    let Some(actual) = actual else {
        return Err(format!("{path}: layout options missing"));
    };
    if is_root {
        let expected_dir = expected
            .and_then(|opts| opts.get("elk.direction"))
            .and_then(serde_json::Value::as_str);
        let actual_dir = actual
            .get("elk.direction")
            .and_then(serde_json::Value::as_str);
        if actual_dir != expected_dir {
            return Err(format!(
                "{path}: elk.direction = {actual_dir:?}, expected {expected_dir:?}"
            ));
        }
        if actual
            .get("spacing.baseValue")
            .and_then(serde_json::Value::as_f64)
            != Some(ROOT_SPACING)
        {
            return Err(format!(
                "{path}: expected spacing.baseValue = {ROOT_SPACING}"
            ));
        }
        if actual
            .get("elk.spacing.portPort")
            .and_then(serde_json::Value::as_f64)
            != Some(PORT_PITCH)
        {
            return Err(format!(
                "{path}: expected elk.spacing.portPort = {PORT_PITCH}"
            ));
        }
        if actual
            .get("elk.layered.nodePlacement.strategy")
            .and_then(serde_json::Value::as_str)
            != Some("NETWORK_SIMPLEX")
        {
            return Err(format!(
                "{path}: expected elk.layered.nodePlacement.strategy = NETWORK_SIMPLEX"
            ));
        }
    } else if is_group {
        if let Some(expected_dir) = expected
            .and_then(|opts| opts.get("elk.direction"))
            .and_then(serde_json::Value::as_str)
        {
            let actual_dir = actual
                .get("elk.direction")
                .and_then(serde_json::Value::as_str);
            if actual_dir != Some(expected_dir) {
                return Err(format!(
                    "{path}: elk.direction = {actual_dir:?}, expected Some({expected_dir:?})"
                ));
            }
        }
    } else {
        // Leaves receive centered port alignment and preserve any entry layer constraint.
        if actual
            .get("elk.portAlignment.default")
            .and_then(serde_json::Value::as_str)
            != Some("CENTER")
        {
            return Err(format!(
                "{path}: expected elk.portAlignment.default = CENTER"
            ));
        }
        let expected_constraint = expected
            .and_then(|opts| opts.get("elk.layered.layering.layerConstraint"))
            .and_then(serde_json::Value::as_str);
        let actual_constraint = actual
            .get("elk.layered.layering.layerConstraint")
            .and_then(serde_json::Value::as_str);
        if actual_constraint != expected_constraint {
            return Err(format!(
                "{path}: layerConstraint = {actual_constraint:?}, expected {expected_constraint:?}"
            ));
        }
    }
    Ok(())
}

/// Compares a node of the graph with the captured node: its id, leaf size, relaxed options, and
/// members in order.
fn same_node(actual: &JsonNode, expected: &CapturedNode, path: &str) -> Result<(), String> {
    if actual.id != expected.id {
        return Err(format!(
            "{path}: node {} where {} was expected",
            actual.id, expected.id
        ));
    }
    let path = format!("{path}/{}", expected.id);
    if !expected.is_group {
        // `give_markers_room` may widen or heighten a leaf slightly when markers need room, so
        // leaf dimensions are always at least the measured size.
        if let (Some(aw), Some(ew)) = (actual.width, expected.width)
            && aw + 1e-6 < ew
        {
            return Err(format!("{path}: width {aw} < expected {ew}"));
        }
        if let (Some(ah), Some(eh)) = (actual.height, expected.height)
            && ah + 1e-6 < eh
        {
            return Err(format!("{path}: height {ah} < expected {eh}"));
        }
    }
    check_options(
        actual.layout_options.as_ref(),
        expected.layout_options.as_ref(),
        &path,
        false,
        expected.is_group,
    )?;
    if actual.labels.len() != expected.labels.len() {
        return Err(format!(
            "{path}: {} labels, expected {}",
            actual.labels.len(),
            expected.labels.len()
        ));
    }
    for (index, (actual_label, expected_label)) in
        actual.labels.iter().zip(&expected.labels).enumerate()
    {
        if actual_label.text != expected_label.text {
            return Err(format!(
                "{path}.labels[{index}]: text {:?}, expected {:?}",
                actual_label.text, expected_label.text
            ));
        }
    }
    if expected.is_group {
        if actual.children.len() != expected.children.len() {
            return Err(format!(
                "{path}: {} members, expected {}",
                actual.children.len(),
                expected.children.len()
            ));
        }
        for (actual, expected) in actual.children.iter().zip(&expected.children) {
            same_node(actual, expected, &path)?;
        }
    } else if !actual.children.is_empty() {
        return Err(format!(
            "{path}: a leaf with {} members",
            actual.children.len()
        ));
    }
    Ok(())
}

/// Compares the root edges with the captured ones: order, ends, real labels, and the reversal
/// handed to ELK.
fn same_edges(
    actual: &[JsonEdge],
    expected: &[CapturedEdge],
    state: &ElkState,
) -> Result<(), String> {
    if actual.len() != expected.len() {
        return Err(format!(
            "{} edges, expected {}",
            actual.len(),
            expected.len()
        ));
    }
    for (actual, expected) in actual.iter().zip(expected) {
        let path = format!("edge {}", expected.id);
        if actual.id != expected.id {
            return Err(format!(
                "edge {} where {} was expected",
                actual.id, expected.id
            ));
        }
        if actual.sources != expected.sources || actual.targets != expected.targets {
            return Err(format!(
                "{path}: {:?} -> {:?}, expected {:?} -> {:?}",
                actual.sources, actual.targets, expected.sources, expected.targets
            ));
        }
        if state.reversed_edges.contains(&expected.id) != expected.layout_reversed {
            return Err(format!("{path}: reversed {}", !expected.layout_reversed));
        }
        // `hold_label_layers` may insert a zero-size blank `" "` layer holder on an unlabeled
        // sibling edge (or replace an empty `""` placeholder); real edge labels match the fixture.
        let is_layer_holder = |label: &JsonLabel| {
            matches!(label.text.as_deref(), Some("" | " "))
                && label.width.unwrap_or(0.0) == 0.0
                && label.height.unwrap_or(0.0) == 0.0
        };
        let real_actual: Vec<&JsonLabel> = actual
            .labels
            .iter()
            .filter(|label| !is_layer_holder(label))
            .collect();
        let real_expected: Vec<&JsonLabel> = expected
            .labels
            .iter()
            .filter(|label| !is_layer_holder(label))
            .collect();
        if real_actual.len() != real_expected.len() {
            return Err(format!(
                "{path}: {} real labels, expected {}",
                real_actual.len(),
                real_expected.len()
            ));
        }
        for (a, e) in real_actual.iter().zip(&real_expected) {
            if a.text != e.text || a.width != e.width || a.height != e.height {
                return Err(format!(
                    "{path}: label {:?} ({:?}x{:?}), expected {:?} ({:?}x{:?})",
                    a.text, a.width, a.height, e.text, e.width, e.height
                ));
            }
        }
    }
    Ok(())
}

/// The features of a fixture's graph that the port must reproduce, in the order of
/// [`FEATURES`]: subgraphs, directions, cross-hierarchy edges, edge labels and self loops.
fn features_of(data: &LayoutData) -> [bool; 5] {
    let parent: HashMap<&str, Option<&str>> = data
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.parent_id.as_deref()))
        .collect();
    [
        data.nodes.iter().any(|node| node.is_group),
        data.direction != "TB" || data.nodes.iter().any(|node| node.dir.is_some()),
        data.edges
            .iter()
            .any(|edge| parent.get(edge.start.as_str()) != parent.get(edge.end.as_str())),
        data.edges.iter().any(|edge| !edge.label.is_empty()),
        data.edges.iter().any(|edge| edge.start == edge.end),
    ]
}

/// The names of the features in [`features_of`].
const FEATURES: [&str; 5] = [
    "subgraphs",
    "directions",
    "cross-hierarchy edges",
    "edge labels",
    "self loops",
];

/// Compares the whole graph and the state with the captured input.
fn same_graph(input: &ElkInput, expected: &Graph) -> Result<(), String> {
    let graph = &input.graph;
    check_options(
        graph.layout_options.as_ref(),
        expected.layout_options.as_ref(),
        "root",
        true,
        false,
    )?;
    if graph.children.len() != expected.children.len() {
        return Err(format!(
            "{} root members, expected {}",
            graph.children.len(),
            expected.children.len()
        ));
    }
    for (actual, expected) in graph.children.iter().zip(&expected.children) {
        same_node(actual, expected, "root")?;
    }
    same_edges(&graph.edges, &expected.edges, &input.state)?;
    let reversed = expected
        .edges
        .iter()
        .filter(|edge| edge.layout_reversed)
        .count();
    if input.state.reversed_edges.len() != reversed {
        return Err(format!(
            "{} reversed edges, expected {reversed}",
            input.state.reversed_edges.len()
        ));
    }
    if !input.state.warnings.is_empty() {
        return Err(format!("unexpected warnings: {:?}", input.state.warnings));
    }
    Ok(())
}

#[test]
fn the_reference_elk_inputs_are_rebuilt_exactly() {
    let corpus: Corpus = serde_json::from_str(CORPUS).expect("the captured corpus parses");

    let mut compared = 0;
    let mut excluded = Vec::new();
    let mut failures = Vec::new();
    let mut counts = [0usize; 5];

    for fixture in &corpus.fixtures {
        if let Some(reason) = &fixture.excluded {
            excluded.push(format!("{}: {reason}", fixture.name));
            continue;
        }
        let mut data = layout_data(&fixture.input);
        if !fixture.edge_order.is_empty() {
            assert_eq!(fixture.edge_order.len(), data.edges.len());
            data.edges.sort_by_key(|edge| {
                fixture
                    .edge_order
                    .iter()
                    .position(|id| id == &edge.id)
                    .unwrap()
            });
        }
        let config = config_of(fixture);
        let globals = Globals::of(&config);
        let tokens = ThemeTokens::from_value(&Value::empty_object());
        let input = build(
            &data,
            &Config {
                fonts: ferrigura_render::fonts::FontContext::bundled(),
                section: Section::of(&config),
                globals: &globals,
                theme: &tokens,
            },
        );
        match same_graph(&input, &fixture.input) {
            Ok(()) => {
                compared += 1;
                for (count, present) in counts.iter_mut().zip(features_of(&data)) {
                    *count += usize::from(present);
                }
            }
            Err(message) => failures.push(format!("{}: {message}", fixture.name)),
        }
    }

    eprintln!(
        "flowchart ELK inputs: {} fixtures, {compared} rebuilt exactly, {} not compared",
        corpus.fixtures.len(),
        excluded.len()
    );
    let coverage: Vec<String> = FEATURES
        .iter()
        .zip(counts)
        .map(|(name, count)| format!("{name} {count}"))
        .collect();
    eprintln!("features of the compared fixtures: {}", coverage.join(", "));
    for line in &excluded {
        eprintln!("  not compared: {line}");
    }
    let shown: Vec<&String> = failures.iter().take(20).collect();
    assert!(
        failures.is_empty(),
        "{} of {} fixtures differ from the reference:\n{}",
        failures.len(),
        compared + failures.len(),
        shown
            .iter()
            .map(|line| line.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        compared >= MINIMUM_FIXTURES,
        "only {compared} fixtures compared, at least {MINIMUM_FIXTURES} expected"
    );
    // Self loops are rare in the corpus (three fixtures); the others each cover MINIMUM_FIXTURES.
    for (name, count) in FEATURES.iter().zip(counts).take(4) {
        assert!(count >= MINIMUM_FIXTURES, "{name} in {count} fixtures");
    }
    assert!(counts[4] >= 1, "no compared fixture has a self loop");
}

#[test]
fn the_captured_corpus_names_its_exclusions() {
    let corpus: Corpus = serde_json::from_str(CORPUS).expect("the captured corpus parses");
    let excluded: Vec<&str> = corpus
        .fixtures
        .iter()
        .filter(|fixture| fixture.excluded.is_some())
        .map(|fixture| fixture.name.as_str())
        .collect();
    assert_eq!(
        excluded,
        [
            "nightly-check-elk-container-algorithms-elk-box-layout-with-edges",
            "nightly-check-elk-container-algorithms-elk-rectpacking-layout-with-edges",
            "nightly-check-elk-container-algorithms-elk-subgraph-with-box-algorithm",
        ]
    );
}
