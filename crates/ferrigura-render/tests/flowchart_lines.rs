//! The default rendering's boxes in one line and the edges off a chain's axis
//! (`docs/decisions/0023-the-default-rendering.md`): what the layout is given.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::flowchart::FlowchartDiagram;
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart;
use ferrigura_render::style::Roles;
use ferrigura_render::unified::Section;
use ferrigura_syntax::flowchart as syntax;
use serde_json::Value;

/// Calls `check` with the context of a flowchart in the default rendering.
fn with_flowchart(text: &str, check: impl FnOnce(&Context<'_, FlowchartDiagram, Section<'_>>)) {
    let mut value = defaults();
    if let Some(map) = value.as_object_mut() {
        map.insert(
            "theme".to_owned(),
            ferrigura_model::value::Value::String("redux-color".to_owned()),
        );
    }
    let config = typed(&value).expect("the default configuration");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    let mut section = Section::of(&config);
    section.roles = Roles::Flowchart;
    let diagram = syntax::parse(text).expect("a flowchart");
    let context = Context {
        fonts: None,
        diagram: &diagram,
        section: &section,
        globals: &globals,
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        id: "lines",
    };
    check(&context);
}

/// The measured size of each node of a measured graph, by id.
fn sizes(graph: &Value) -> Vec<(String, f64, f64)> {
    graph
        .get("nodes")
        .and_then(Value::as_array)
        .expect("the nodes")
        .iter()
        .map(|node| {
            let number = |key: &str| node.get(key).and_then(Value::as_f64).unwrap_or_default();
            let id = node.get("id").and_then(Value::as_str).unwrap_or_default();
            (id.to_owned(), number("width"), number("height"))
        })
        .collect()
}

#[test]
fn a_shortcut_beside_an_edge_back_is_given_before_the_chains_edge() {
    let review = "flowchart TD\n  W[Write the guide] --> R[Review it]\n  R --> A[Approve it]\n  A --> P[Publish it]\n  W -->|typo fix| P\n  R -->|changes requested| W\n";
    with_flowchart(review, |context| {
        let stages = flowchart::elk_stages(context).expect("the layout");
        let ids: Vec<&str> = stages
            .input
            .edges
            .iter()
            .map(|edge| edge.id.as_str())
            .collect();
        let at = |id: &str| ids.iter().position(|edge| *edge == id).expect("the edge");
        assert!(at("L_W_P_0") < at("L_W_R_0"), "{ids:?}");
        // The twins' nodes keep the room for the label beside the axis.
        let graph = flowchart::pilot::measured_graph(context).expect("the measured graph");
        let sizes = sizes(&graph);
        let width = |id: &str| sizes.iter().find(|size| size.0 == id).expect("the node").1;
        assert!(width("W") > 200.0 && width("W") == width("R"), "{sizes:?}");
        // The label beside the axis wraps onto two lines, so that it stands within the boxes:
        // the 24 from the axis and its length, 6 of it margin, reach no farther than half the box.
        let edges = graph
            .get("edges")
            .and_then(Value::as_array)
            .expect("the edges");
        let label = edges
            .iter()
            .find(|edge| edge.get("label").and_then(Value::as_str) == Some("changes requested"))
            .expect("the label");
        let length = label
            .get("labelWidth")
            .and_then(Value::as_f64)
            .expect("its width");
        let height = label
            .get("labelHeight")
            .and_then(Value::as_f64)
            .expect("its height");
        assert!(height > 30.0, "two lines: {label}");
        assert!(24.0 + length - 6.0 <= width("W") / 2.0, "{label}");
    });
    // Without an edge back, the order stays as written.
    let plain = "flowchart TD\n  W --> R\n  R --> P\n  W --> P\n";
    with_flowchart(plain, |context| {
        let stages = flowchart::elk_stages(context).expect("the layout");
        let ids: Vec<&str> = stages
            .input
            .edges
            .iter()
            .map(|edge| edge.id.as_str())
            .collect();
        assert_eq!(ids, ["L_W_R_0", "L_R_P_0", "L_W_P_0"]);
    });
}

#[test]
fn a_label_wraps_again_where_its_box_grows_wider() {
    let fan = "flowchart LR\n  A[Start] --> B[Lay out another type]\n  A --> C[Measure_every_single_label]\n";
    with_flowchart(fan, |context| {
        let graph = flowchart::pilot::measured_graph(context).expect("the measured graph");
        let sizes = sizes(&graph);
        let size = |id: &str| {
            let size = sizes.iter().find(|size| size.0 == id).expect("the node");
            (size.1, size.2)
        };
        assert_eq!(size("B"), size("C"));
        assert_eq!(size("B").1, 46.0, "one line");
    });
}

#[test]
fn the_edge_back_from_a_retry_takes_no_room_on_its_side() {
    let retry = "flowchart LR\n  D([Draft]) --> R[Review] --> A{Approved?}\n  A -->|Yes| P[Publish] --> L([Live])\n  A -->|No| V[Revise] --> R\n";
    with_flowchart(retry, |context| {
        let graph = flowchart::pilot::measured_graph(context).expect("the measured graph");
        let sizes = sizes(&graph);
        let height = |id: &str| sizes.iter().find(|size| size.0 == id).expect("the node").2;
        // The edge back from `V` enters `R` from below, beside the edge from `D`: `R` stands as
        // high as `P`, which has one edge on each side.
        assert_eq!(height("R"), height("P"), "{sizes:?}");
        assert_eq!(height("R"), 46.0);
    });
}

#[test]
fn a_wrapped_label_beside_single_lines_takes_a_wider_class() {
    // From left to right the three steps share their width; the third label wraps at the wrapping
    // width and fits on one line in the next class, so all three take it.
    let fan = "flowchart LR\n  M[Measure the labels] --> F[Lay out a flowchart]\n  M --> S[Lay out a sequence]\n  M --> O[Lay out another type]\n  F --> P[Paint]\n  S --> P\n  O --> P\n";
    with_flowchart(fan, |context| {
        let graph = flowchart::pilot::measured_graph(context).expect("the measured graph");
        let sizes = sizes(&graph);
        let size = |id: &str| {
            let size = sizes.iter().find(|size| size.0 == id).expect("the node");
            (size.1, size.2)
        };
        assert_eq!(size("O"), size("F"), "{sizes:?}");
        assert_eq!(size("O"), size("S"));
        assert_eq!(size("O").1, 46.0, "one line");
    });
    // From top to bottom the branches share their height: the wrapped one grows wider alone, and
    // both stand on one line.
    let branches = "flowchart TD\n  D{In the cache?} -->|yes| T[Take the stored page]\n  D -->|no| R[Render the page]\n  T --> S[Send the page]\n  R --> S\n";
    with_flowchart(branches, |context| {
        let graph = flowchart::pilot::measured_graph(context).expect("the measured graph");
        let sizes = sizes(&graph);
        let size = |id: &str| {
            let size = sizes.iter().find(|size| size.0 == id).expect("the node");
            (size.1, size.2)
        };
        assert_eq!(size("T").1, 46.0, "{sizes:?}");
        assert_eq!(size("R").1, 46.0);
        assert!(size("T").0 > size("R").0);
    });
}
