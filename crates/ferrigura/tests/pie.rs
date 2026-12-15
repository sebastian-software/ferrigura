//! Pie diagrams through the public entry point: the slices, their labels, the legend and the text.

use ferrigura::render;
use ferrigura_model::value::Value;

fn svg(text: &str) -> String {
    render(text, &Value::empty_object()).expect("the pie renders")
}

/// The labels of the slices, in document order, from the `class="slice"` texts.
fn slice_labels(svg: &str) -> Vec<String> {
    svg.split("class=\"slice\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('>'))
        .filter_map(|(_, after)| after.split_once('<'))
        .map(|(label, _)| label.to_owned())
        .collect()
}

#[test]
fn should_render_slices_in_input_order_not_sorted_by_size() {
    let out = svg("pie\n  \"A\" : 10\n  \"B\" : 100\n  \"C\" : 50\n");
    assert_eq!(out.matches("class=\"pieCircle ").count(), 3);
    assert_eq!(slice_labels(&out), ["6%", "63%", "31%"]);
}

#[test]
fn should_leave_out_slices_that_round_to_zero_percent_but_keep_their_legend() {
    let out = svg("pie\n  \"A\" : 10\n  \"B\" : 100\n  \"C\" : 0.1\n  \"D\" : 50\n");
    assert_eq!(out.matches("class=\"pieCircle ").count(), 3);
    assert_eq!(out.matches("class=\"legend\"").count(), 4);
    assert!(slice_labels(&out).iter().any(|label| label == "&lt;1%"));
}

#[test]
fn should_write_one_legend_entry_per_section_with_its_value_when_show_data_is_set() {
    let out = svg("pie showData\n  \"Dogs\" : 386\n  \"Cats\" : 85\n");
    assert_eq!(out.matches("class=\"legend\"").count(), 2);
    assert!(out.contains(">Dogs [386]</text>"), "{out}");
    assert!(out.contains(">Cats [85]</text>"), "{out}");
}

#[test]
fn should_escape_the_title_and_the_labels() {
    let out = svg("pie title Tom & \"Jerry\" <3\n  \"a<b\" : 1\n");
    assert!(out.contains("Tom &amp; &quot;Jerry&quot; &lt;3"), "{out}");
    assert!(out.contains(">a&lt;b</text>"), "{out}");
}

#[test]
fn should_embed_the_font_as_a_subset_family() {
    let out = svg("pie\n  \"A\" : 1\n");
    assert!(out.contains("@font-face{font-family:\"fg-"), "{out}");
    assert!(out.contains("text{white-space: pre;}"), "{out}");
}

#[test]
fn should_emit_valid_full_circle_arc_paths_for_single_slice_pie_and_donut() {
    let source = "pie\n  \"Only\" : 100\n";
    let ring = svg(source);
    assert!(ring.contains("class=\"pie-total\""));
    assert!(ring.contains("A136,136,0,1,1,0,136"));
    let pie = render(
        source,
        &Value::from(serde_json::json!({"pie":{"donutHole":0}})),
    )
    .unwrap();
    assert!(
        pie.contains("d=\"M0,-185A185,185,0,1,1,0,185A185,185,0,1,1,0,-185Z\""),
        "{pie}"
    );

    let donut_config = Value::from(serde_json::json!({ "pie": { "donutHole": 0.5 } }));
    let donut = render("pie\n  \"Only\" : 100\n", &donut_config).expect("the donut renders");
    assert!(
        donut.contains(
            "d=\"M0,-185A185,185,0,1,1,0,185A185,185,0,1,1,0,-185M0,-92.5A92.5,92.5,0,1,0,0,92.5A92.5,92.5,0,1,0,0,-92.5Z\""
        ),
        "{donut}"
    );
}
