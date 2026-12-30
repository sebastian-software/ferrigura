//! The quadrant chart renderer's output for the reference's quirks (`docs/diagrams/quadrant.md`): the groups in their order, the points at the scale's digits, a
//! coordinate the scale cannot read, the NaN fill of the redux themes, the border styles, an empty
//! chart, an entity placeholder and the accessible texts. The snapshots pin the full output of the
//! quadrant chart fixtures; these tests pin its structure.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::quadrant_chart::render;
use ferrigura_syntax::quadrant_chart::parse;

/// The complete chart of `should-render-a-complete-quadrant-chart`, without the theme directive.
const COMPLETE: &str = "quadrantChart
  title Reach and engagement of campaigns
  x-axis Low Reach --> High Reach
  y-axis Low Engagement --> High Engagement
  quadrant-1 We should expand
  quadrant-2 Need to promote
  quadrant-3 Re-evaluate
  quadrant-4 May be improved
  Campaign A: [0.3, 0.6]
  Campaign B: [0.45, 0.23]
  Campaign C: [0.57, 0.69]
";

/// Renders a chart with the given `quadrantChart` settings and the redux-color theme.
fn draw_with(text: &str, quadrant_chart: &[(&str, Value)]) -> String {
    let diagram = parse(text).expect("the diagram parses");
    let mut value = defaults();
    for (key, setting) in quadrant_chart {
        value
            .get_mut("quadrantChart")
            .and_then(Value::as_object_mut)
            .expect("the quadrantChart section")
            .insert((*key).to_owned(), setting.clone());
    }
    let config = typed(&value).expect("the configuration");
    let variables = Theme::ReduxColor.variables(None);
    let tokens = ThemeTokens::from_value(&variables);
    let globals = Globals::of(&config);
    render(&Context {
        fonts: None,
        diagram: &diagram,
        section: &config.quadrant_chart,
        globals: &globals,
        theme: ThemeView {
            light: &tokens,
            dark: None,
        },
        id: "chart",
    })
    .expect("the diagram renders")
}

fn draw(text: &str) -> String {
    draw_with(text, &[])
}

/// The tags of the elements with the given name, in document order, as their markup.
fn tags<'a>(svg: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}");
    svg.match_indices(&open)
        .filter_map(|(start, _)| {
            let rest = &svg[start..];
            let end = rest.find('>')?;
            Some(&rest[..=end])
        })
        .collect()
}

/// The class names of the groups, in document order.
fn group_classes(svg: &str) -> Vec<String> {
    tags(svg, "g")
        .iter()
        .filter_map(|tag| {
            let start = tag.find("class=\"")? + "class=\"".len();
            let end = tag[start..].find('"')?;
            Some(tag[start..start + end].to_owned())
        })
        .collect()
}

#[test]
fn the_groups_of_the_chart_come_in_the_reference_order() {
    let svg = draw(COMPLETE);
    let classes = group_classes(&svg);
    let main = classes
        .iter()
        .position(|class| class == "main")
        .expect("the main group");
    assert_eq!(
        &classes[main + 1..],
        [
            "quadrants",
            "quadrant",
            "quadrant",
            "quadrant",
            "quadrant",
            "border",
            "data-points",
            "data-point",
            "data-point",
            "data-point",
            "labels",
            "label",
            "label",
            "label",
            "label",
            "title"
        ]
        .map(String::from)
    );
}

#[test]
fn a_point_is_placed_with_the_scale_digits_of_the_reference() {
    let svg = draw(COMPLETE);
    // `Campaign C: [0.57, 0.69]` keeps the d3 scale digits on its halo and point circle, with its
    // label placed below the point without colliding with the quadrant edges.
    assert!(
        svg.contains("cx=\"295.47999999999996\" cy=\"176.44\""),
        "{svg}"
    );
    assert!(
        svg.contains("translate(303.6171875, 197.44) rotate(0)\">Campaign C</text>"),
        "{svg}"
    );
}

#[test]
fn a_coordinate_the_scale_cannot_read_drops_its_attribute_and_writes_undefined() {
    // `0,5` reads as NaN: both the halo and point circle drop `cx`, and the label's transform has
    // `undefined`.
    let svg = draw("quadrantChart\n  Comma: [0,5, 0.5]\n");
    let circles = tags(&svg, "circle");
    assert_eq!(circles.len(), 2);
    for circle in &circles {
        assert!(!circle.contains("cx="), "{circle}");
        // `0.5` on the y axis of the bare chart (5 to 495) is 250.
        assert!(circle.contains("cy=\"250\""), "{circle}");
    }
    assert!(svg.contains("transform=\"translate(undefined, "), "{svg}");
}

#[test]
fn a_y_coordinate_the_scale_cannot_read_writes_nan_in_the_label() {
    // `0a5` reads as NaN on the y axis: the label is at `NaN`, and `cy` is dropped.
    let svg = draw("quadrantChart\n  Letter: [0.5, 0a5]\n");
    assert!(svg.contains(", NaN) rotate(0)\""), "{svg}");
    let circle = tags(&svg, "circle")[0];
    assert!(!circle.contains("cy="), "{circle}");
}

#[test]
fn a_point_takes_the_redux_nan_fill_and_stroke() {
    // The redux themes give the point fill `hsl(240, 90%, NaN%)` (`theme-redux-color.js` 350-352).
    // Each point emits a soft halo circle followed by the point circle itself.
    let svg = draw(COMPLETE);
    let circles = tags(&svg, "circle");
    let halo = circles[0];
    let circle = circles[1];
    assert!(halo.contains("fill-opacity=\"0.14\""), "{halo}");
    assert!(circle.contains("fill=\"hsl(240, 90%, NaN%)\""), "{circle}");
    assert!(
        circle.contains("stroke=\"hsl(240, 90%, NaN%)\""),
        "{circle}"
    );
    assert!(circle.contains("stroke-width=\"0px\""), "{circle}");
}

#[test]
fn the_borders_carry_their_stroke_as_the_browser_writes_it() {
    // The style of a border is a CSS declaration: `#181818` is `rgb(24, 24, 24)` and the width is
    // a number (the reference's fixture).
    let svg = draw(COMPLETE);
    let lines = tags(&svg, "line");
    assert_eq!(lines.len(), 6);
    assert!(
        lines[0].contains("style=\"stroke: rgb(24, 24, 24); stroke-width: 2;\""),
        "{}",
        lines[0]
    );
    assert!(
        lines[4].contains("style=\"stroke: rgb(24, 24, 24); stroke-width: 1;\""),
        "{}",
        lines[4]
    );
}

/// The texts of the lines of the label that holds `word`, without their markup.
fn label_lines(svg: &str, word: &str) -> Vec<String> {
    let at = svg.find(word).expect("the label");
    let start = svg[..at].rfind("<text").expect("its text element");
    let end = start + svg[start..].find("</text>").expect("its end");
    svg[start..end]
        .split("<tspan x=")
        .skip(1)
        .map(|line| {
            let mut text = String::new();
            let mut inside = true;
            for character in line.chars() {
                match character {
                    '<' => inside = true,
                    '>' => inside = false,
                    _ if !inside => text.push(character),
                    _ => {}
                }
            }
            text
        })
        .collect()
}

#[test]
fn a_long_quadrant_text_wraps_in_its_quadrant() {
    let svg = draw(
        "quadrantChart\n  quadrant-1 We should expand these campaigns into more regions soon\n  \
         quadrant-2 Need to promote\n  A point label that is far wider than its quadrant is: [0.5, 0.5]\n",
    );
    let lines = label_lines(&svg, "campaigns");
    assert!(lines.len() > 1, "{lines:?}");
    assert_eq!(
        lines.join(" "),
        "We should expand these campaigns into more regions soon"
    );
    // A text that fits and the label of a point stay one line.
    assert!(svg.contains(">Need to promote</text>"), "{svg}");
    assert!(
        svg.contains(">A point label that is far wider than its quadrant is</text>"),
        "{svg}"
    );
}

#[test]
fn the_title_makes_room_for_the_lines_of_an_x_axis_text_below_it() {
    let title = |x_axis: &str| {
        let text = format!("quadrantChart\n  title Reach\n  x-axis {x_axis} --> High\n");
        place(&draw(&text), "Reach").1
    };
    // The text wraps to two lines, one line pitch (1.1 times 16 pixels) higher than one line.
    let lifted = title("Low reach among the readers of the newspapers");
    assert!((title("Low") - lifted - 17.6).abs() < 1e-9, "{lifted}");
}

/// The place of the label `text`: its element's `translate`.
fn place(svg: &str, text: &str) -> (f64, f64) {
    let end = svg.find(&format!(">{text}</text>")).expect("the label");
    let start = svg[..end].rfind("translate(").expect("its place") + "translate(".len();
    let (x, y) = svg[start..start + svg[start..].find(')').expect("its end")]
        .split_once(", ")
        .expect("two numbers");
    (x.parse().expect("an x"), y.parse().expect("a y"))
}

/// The left, top, width and height of the view box.
fn view_box(svg: &str) -> [f64; 4] {
    let start = svg.find("viewBox=\"").expect("a view box") + "viewBox=\"".len();
    let numbers: Vec<f64> = svg[start..start + svg[start..].find('"').expect("its end")]
        .split(' ')
        .map(|number| number.parse().expect("a number"))
        .collect();
    numbers.try_into().expect("four numbers")
}

#[test]
fn a_point_label_stands_below_the_wrapped_text_its_point_lies_in() {
    let svg = draw(
        "quadrantChart\n  quadrant-1 We should expand these campaigns into more regions soon\n  \
         Near: [0.75, 0.93]\n",
    );
    // Three lines of 17.6 pixels hang from 21, so the last one ends above 74.
    assert_eq!(label_lines(&svg, "campaigns").len(), 3);
    let (_, y) = place(&svg, "Near");
    assert!(y - 6.0 >= 74.0, "{y}");
    // A lower quadrant has no room under the marker, so the label stands beside it.
    let svg = draw_with(
        "quadrantChart\n  quadrant-1 We should expand these campaigns into more regions soon\n  \
         Near: [0.75, 0.64]\n",
        &[("chartHeight", Value::from(serde_json::json!(220)))],
    );
    let (x, y) = place(&svg, "Near");
    assert!(y - 6.0 >= 74.0 && y + 6.0 <= 110.0, "{y}");
    assert!((x - 372.5).abs() > 20.0, "{x}");
}

#[test]
fn a_point_label_keeps_off_its_own_marker_in_a_chart_of_many_points() {
    // Above 512 points, the labels are no longer kept apart from one another.
    let near = |others: usize| {
        let mut text = String::from(
            "quadrantChart\n  quadrant-1 We should expand these campaigns into more regions soon\n  \
             Near: [0.75, 0.64]\n",
        );
        text.push_str(&"  Other: [0.2, 0.2]\n".repeat(others));
        let height = [("chartHeight", Value::from(serde_json::json!(220)))];
        place(&draw_with(&text, &height), "Near")
    };
    assert_eq!(near(511), near(512));
    assert!((near(512).0 - 372.5).abs() > 20.0);
}

#[test]
fn a_label_wider_than_its_quadrant_stands_between_its_text_and_the_marker() {
    let label = "A point label that is wider than the whole quadrant it is in";
    let svg = draw(&format!(
        "quadrantChart\n  quadrant-1 We should expand these campaigns into more regions soon\n  \
         {label}: [0.75, 0.93]\n"
    ));
    let marker: f64 = tags(&svg, "circle")[0]
        .split_once("cy=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .expect("the marker's y")
        .0
        .parse()
        .expect("a number");
    let (_, y) = place(&svg, label);
    assert!(y - 6.0 >= 74.0, "{y}");
    assert!((y - marker).abs() >= 6.0 + 5.0, "{y} {marker}");
}

#[test]
fn the_spaces_that_svg_collapses_take_no_room() {
    let svg = draw(&format!("quadrantChart\n  x-axis A{}B\n", " ".repeat(200)));
    assert_eq!(view_box(&svg), [0.0, 0.0, 500.0, 500.0]);
}

#[test]
fn a_text_wider_than_the_chart_widens_the_view_box_and_the_drawing() {
    let long = "A title that is a good deal wider than the five hundred pixels of the chart";
    let svg = draw(&format!("quadrantChart\n  title {long}\n"));
    let [left, top, width, height] = view_box(&svg);
    assert_eq!((left, top, height), (0.0, 0.0, 500.0));
    assert!(width > 600.0, "{width}");
    assert!(svg.contains(&format!("max-width: {width}px")), "{svg}");
    // A point outside the chart is out of view, and so is its label.
    let svg = draw("quadrantChart\n  Far away: [0x5, 0.5]\n");
    assert_eq!(view_box(&svg), [0.0, 0.0, 500.0, 500.0]);
}

#[test]
fn a_chart_too_small_for_its_texts_keeps_them_in_view_and_apart() {
    let size = |name: &'static str, value: u32| [(name, Value::from(serde_json::json!(value)))];
    // Each letter has a line of its own, wider than the room it has.
    let svg = draw_with(
        "quadrantChart\n  x-axis WWW --> WWW\n",
        &size("chartWidth", 12),
    );
    let [left, _, width, _] = view_box(&svg);
    assert!(left <= -2.0 && left + width >= 14.0, "{left} {width}");
    // A single letter has nothing to wrap and is as wide.
    let svg = draw_with("quadrantChart\n  x-axis W --> W\n", &size("chartWidth", 12));
    let [left, _, width, _] = view_box(&svg);
    assert!(left <= -2.0 && left + width >= 14.0, "{left} {width}");
    // The height is less than the title and the axis take, and the title still moves up.
    let title = |x_axis: &str| {
        let text = format!("quadrantChart\n  title Reach\n  x-axis {x_axis} --> High\n");
        place(&draw_with(&text, &size("chartHeight", 22)), "Reach").1
    };
    let lifted = title("Low reach among the readers of the newspapers");
    assert!((title("Low") - lifted - 17.6).abs() < 1e-9, "{lifted}");
}

#[test]
fn a_bare_chart_writes_its_empty_texts_and_groups() {
    // `quadrantChart` alone: the four quadrant texts are empty and centered, and the point, label
    // and title groups are empty.
    let svg = draw("quadrantChart\n");
    let texts = tags(&svg, "text");
    assert_eq!(texts.len(), 4);
    assert!(
        texts
            .iter()
            .all(|tag| tag.contains("dominant-baseline=\"middle\""))
    );
    assert!(svg.contains("<g class=\"title\"/>"), "{svg}");
    assert!(svg.contains("<g class=\"labels\"/>"), "{svg}");
    assert!(svg.contains("<g class=\"data-points\"/>"), "{svg}");
}

#[test]
fn an_entity_placeholder_is_written_as_its_character_and_the_font_covers_it() {
    // `#35;` is a placeholder in the model; the text is written with the character it names.
    let svg = draw("quadrantChart\n  quadrant-2 #35; hash\n");
    assert!(svg.contains("># hash</text>"), "{svg}");
    assert!(!svg.contains("ﬂ°°"), "{svg}");
    assert!(svg.contains("@font-face"), "{svg}");
}

#[test]
fn the_accessible_title_and_description_come_first_in_the_root() {
    let svg = draw("quadrantChart\n  accTitle: Campaigns\n  accDescr: The reach\n");
    assert!(
        svg.contains("aria-labelledby=\"chart-title-chart\""),
        "{svg}"
    );
    assert!(
        svg.contains("aria-describedby=\"chart-desc-chart\""),
        "{svg}"
    );
    let title = svg.find("<title ").expect("a title element");
    let desc = svg.find("<desc ").expect("a desc element");
    let style = svg.find("<style>").expect("a style element");
    assert!(title < desc && desc < style, "{svg}");
}

#[test]
fn a_chart_without_max_width_has_its_size_in_pixels() {
    let svg = draw_with(
        "quadrantChart\n",
        &[
            ("chartWidth", Value::from(serde_json::json!(320))),
            ("chartHeight", Value::from(serde_json::json!(240))),
            ("useMaxWidth", Value::from(serde_json::json!(false))),
        ],
    );
    assert!(
        svg.starts_with("<svg id=\"chart\" width=\"320\" xmlns=\"http://www.w3.org/2000/svg\" height=\"240\" viewBox=\"0 0 320 240\""),
        "{svg}"
    );
}

#[test]
fn a_text_outside_the_bundled_faces_still_renders() {
    // The text is drawn, and the font subset takes what the faces cover.
    let svg = draw("quadrantChart\n  中文点: [0.5, 0.5]\n");
    assert!(svg.contains("中文点"), "{svg}");
}

#[test]
fn the_style_sheet_writes_each_font_face_once() {
    // The faces come with the base sheet, before the theme's rules, as in the other diagrams.
    let svg = draw(COMPLETE);
    let start = svg.find("<style>").expect("a style sheet") + "<style>".len();
    let sheet = &svg[start..start + svg[start..].find("</style>").expect("its end")];
    let faces: Vec<&str> = sheet
        .match_indices("@font-face")
        .map(|(at, _)| {
            let rule = &sheet[at..];
            &rule[..=rule.find('}').expect("the rule's end")]
        })
        .collect();
    assert!(!faces.is_empty(), "{sheet}");
    let mut distinct = faces.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), faces.len(), "{sheet}");
    assert!(sheet.starts_with("@font-face"), "{sheet}");
}
