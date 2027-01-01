//! The JSON diagram and the YAML diagram as SVG: the boxes and rows of a document, the places of the
//! boxes and the lines, and what the settings, the classes and the folds change
//! (`docs/diagrams/json.md`, `docs/diagrams/yaml.md`).

use std::fmt::Write as _;
use std::sync::Arc;

use ferrigura_model::config::{effective, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::json::{JsonSection, render};
use ferrigura_render::style::Tone;
use ferrigura_syntax::{DiagramType, json};
use ferrigura_text::{FontFamily, FontRegistry, FontStyle, FontWeight, face};
use roxmltree::{Document, Node};

fn with(settings: serde_json::Value, text: &str) -> String {
    let (parsed, name) = match ferrigura_syntax::detect(text) {
        Some(DiagramType::Yaml) => (json::yaml::parse(text), "yaml"),
        _ => (json::parse(text), "json"),
    };
    let diagram = parsed.unwrap_or_else(|error| panic!("{text}\n{error}"));
    let settings = Value::from(settings);
    let config = effective(Some(&settings), Some("json"), &Value::empty_object());
    let config = typed(&config).unwrap();
    let light = Theme::ReduxColor.variables(settings.get("themeVariables"));
    let dark = Theme::ReduxDarkColor.variables(settings.get("themeVariables"));
    render(&Context {
        fonts: None,
        diagram: &diagram,
        section: &JsonSection {
            config: &config.json,
            tone: Tone::Light,
            name,
        },
        globals: &Globals::of(&config),
        theme: ThemeView {
            light: &ThemeTokens::from_value(&light),
            dark: Some(&ThemeTokens::from_value(&dark)),
        },
        id: "json",
    })
    .unwrap()
}

fn draw(text: &str) -> String {
    with(serde_json::json!({}), text)
}

fn has_class(node: Node<'_, '_>, class: &str) -> bool {
    node.attribute("class")
        .is_some_and(|all| all.split(' ').any(|name| name == class))
}

fn all<'a, 'i>(svg: &'a Document<'i>, class: &str) -> Vec<Node<'a, 'i>> {
    svg.descendants()
        .filter(|node| has_class(*node, class))
        .collect()
}

/// The lines of a text element, one after the other.
fn lines(node: Node<'_, '_>) -> Vec<String> {
    let spans: Vec<_> = node.children().filter(Node::is_element).collect();
    if spans.is_empty() {
        vec![node.text().unwrap_or_default().to_owned()]
    } else {
        spans
            .iter()
            .map(|span| span.text().unwrap_or_default().to_owned())
            .collect()
    }
}

/// The texts of each box, the lines of a wrapped text joined by `|`.
fn boxes(svg: &str) -> Vec<Vec<String>> {
    let svg = Document::parse(svg).unwrap();
    all(&svg, "json-box")
        .iter()
        .map(|node| {
            node.descendants()
                .filter(|node| node.has_tag_name("text"))
                .map(|text| lines(text).join("|"))
                .collect()
        })
        .collect()
}

fn number(node: Node<'_, '_>, name: &str) -> f64 {
    node.attribute(name)
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("no number {name}: {node:?}"))
}

type Point = (f64, f64);

/// The left, upper, right and lower edge of each box.
fn places(svg: &Document<'_>) -> Vec<[f64; 4]> {
    all(svg, "json-box")
        .iter()
        .map(|node| {
            let (x, y) = node
                .attribute("transform")
                .and_then(|value| value.strip_prefix("translate(")?.strip_suffix(')'))
                .and_then(|value| value.split_once(", "))
                .map(|(x, y)| (x.parse::<f64>().unwrap(), y.parse::<f64>().unwrap()))
                .expect("a place");
            let card = node
                .children()
                .find(|node| has_class(*node, "json-card"))
                .expect("a card");
            [x, y, x + number(card, "width"), y + number(card, "height")]
        })
        .collect()
}

fn point(text: &str) -> Point {
    let (x, y) = text.split_once(',').unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

/// The parts of a line that hang together, as points. A rounded corner is as it was before the
/// rounding.
fn strokes(line: Node<'_, '_>) -> Vec<Vec<Point>> {
    let path = line.attribute("d").unwrap();
    path.split('M')
        .skip(1)
        .map(|stroke| {
            // A quadratic corner starts with its control point, the corner itself.
            let steps: Vec<Vec<Point>> = stroke
                .split(['L', 'Q'])
                .map(|step| step.split(' ').map(point).collect())
                .collect();
            let end = steps.last().and_then(|step| step.get(1)).copied();
            steps.iter().map(|step| step[0]).chain(end).collect()
        })
        .collect()
}

/// The straight parts of a line, without its rounded corners.
fn straight(line: Node<'_, '_>) -> Vec<(Point, Point)> {
    let path = line.attribute("d").unwrap();
    let mut parts = Vec::new();
    let mut at = (0.0, 0.0);
    for (start, step) in path.match_indices(['M', 'L', 'Q']) {
        let points = &path[start + 1..];
        let end = points.find(['M', 'L', 'Q']).unwrap_or(points.len());
        let to = point(points[..end].rsplit(' ').next().unwrap());
        if step == "L" {
            parts.push((at, to));
        }
        at = to;
    }
    parts
}

/// The parts of each line of the tree, or of each line of aliases, with their corners.
fn paths(svg: &Document<'_>, aliases: bool) -> Vec<Vec<(Point, Point)>> {
    all(svg, "json-edge")
        .into_iter()
        .filter(|node| has_class(*node, "json-alias") == aliases)
        .map(|node| {
            let strokes = strokes(node);
            let parts = strokes.iter().flat_map(|points| points.windows(2));
            parts.map(|pair| (pair[0], pair[1])).collect()
        })
        .collect()
}

/// Whether two parts that run along an axis have a point in common, or come closer than `room`.
fn meet((a, b): (Point, Point), (c, d): (Point, Point), room: f64) -> bool {
    let apart =
        |a: f64, b: f64, c: f64, d: f64| a.max(b) + room <= c.min(d) || c.max(d) + room <= a.min(b);
    !apart(a.0, b.0, c.0, d.0) && !apart(a.1, b.1, c.1, d.1)
}

/// Checks that the boxes keep apart and hold their texts, that every line runs along the axes, and
/// that none crosses a box or another line.
fn check_drawing(text: &str, svg: &str) {
    let svg = Document::parse(svg).unwrap();
    let boxes = places(&svg);
    for (node, of) in all(&svg, "json-box").iter().zip(&boxes) {
        let baselines = node.descendants().filter(|node| {
            matches!(node.tag_name().name(), "text" | "tspan") && node.has_attribute("y")
        });
        for line in baselines {
            let y = number(line, "y");
            assert!(
                (10.0..=of[3] - of[1] - 5.0).contains(&y),
                "{line:?} is not in {of:?}\n{text}"
            );
        }
    }
    for (index, a) in boxes.iter().enumerate() {
        for b in &boxes[index + 1..] {
            let apart = |a: [f64; 2], b: [f64; 2]| b[0] - a[1] >= 23.9 || a[0] - b[1] >= 23.9;
            assert!(
                apart([a[0], a[2]], [b[0], b[2]]) || apart([a[1], a[3]], [b[1], b[3]]),
                "{a:?} and {b:?} are too close\n{text}"
            );
        }
    }
    let paths = paths(&svg, false);
    for (index, path) in paths.iter().enumerate() {
        for part in path {
            let ((x, y), (to_x, to_y)) = *part;
            assert!(
                (x - to_x).abs() < 1e-6 || (y - to_y).abs() < 1e-6,
                "{part:?} is slanted\n{text}"
            );
            for of in &boxes {
                // A line ends at the edge of a box.
                let inside = ((of[0] + 0.01, of[1] + 0.01), (of[2] - 0.01, of[3] - 0.01));
                assert!(
                    !meet(*part, inside, 0.0),
                    "{part:?} runs through {of:?}\n{text}"
                );
            }
            for other in paths[index + 1..].iter().flatten() {
                assert!(
                    !meet(*part, *other, 1.0),
                    "{part:?} and {other:?} meet\n{text}"
                );
            }
        }
    }
    // Every box but the document's is entered by a line that ends at its edge.
    let ends: Vec<Point> = paths.iter().flatten().map(|(_, end)| *end).collect();
    for of in &boxes[1..] {
        let entered = ends.iter().any(|&(x, y)| {
            let on = |value: f64, edge: f64| (value - edge).abs() < 0.01;
            let between = |value: f64, start: f64, end: f64| start < value && value < end;
            (between(y, of[1], of[3]) && (on(x, of[0]) || on(x, of[2])))
                || (between(x, of[0], of[2]) && (on(y, of[1]) || on(y, of[3])))
        });
        assert!(entered, "{of:?} has no line\n{text}");
    }
    check_aliases(text, &svg, &boxes);
}

/// Checks that every line of aliases runs along the axes, around the boxes and not along with
/// another line, and that its parts hang together.
fn check_aliases(text: &str, svg: &Document<'_>, boxes: &[[f64; 4]]) {
    let lines = paths(svg, true);
    // How long two parts run along with each other.
    let along = |(a, b): (Point, Point), (c, d): (Point, Point)| {
        let shared =
            |a: f64, b: f64, c: f64, d: f64| b.max(a).min(d.max(c)) - a.min(b).max(c.min(d));
        let is_level = |a: Point, b: Point| (a.1 - b.1).abs() < 0.01;
        let is_upright = |a: Point, b: Point| (a.0 - b.0).abs() < 0.01;
        if is_level(a, b) && is_level(c, d) && (a.1 - c.1).abs() < 3.0 {
            shared(a.0, b.0, c.0, d.0)
        } else if is_upright(a, b) && is_upright(c, d) && (a.0 - c.0).abs() < 3.0 {
            shared(a.1, b.1, c.1, d.1)
        } else {
            0.0
        }
    };
    for line in &lines {
        for part in line {
            let ((x, y), (to_x, to_y)) = *part;
            assert!(
                (x - to_x).abs() < 1e-6 || (y - to_y).abs() < 1e-6,
                "{part:?} is slanted\n{text}"
            );
            for of in boxes {
                // Where the corner of a box is round, a line ends at the outline.
                let inside = ((of[0] + 4.0, of[1] + 4.0), (of[2] - 4.0, of[3] - 4.0));
                assert!(
                    !meet(*part, inside, 0.0),
                    "{part:?} runs through {of:?}\n{text}"
                );
            }
        }
    }
    let drawn: Vec<(Point, Point)> = all(svg, "json-edge")
        .into_iter()
        .flat_map(straight)
        .collect();
    for (index, part) in drawn.iter().enumerate() {
        for other in &drawn[index + 1..] {
            assert!(
                along(*part, *other) < 0.5,
                "{part:?} runs along with {other:?}\n{text}"
            );
        }
    }
    let on_box = |(x, y): Point| {
        boxes.iter().any(|of| {
            let near = |value: f64, edge: f64| (value - edge).abs() < 4.0;
            let between = |value: f64, start: f64, end: f64| start <= value && value <= end;
            (between(y, of[1], of[3]) && (near(x, of[0]) || near(x, of[2])))
                || (between(x, of[0], of[2]) && (near(y, of[1]) || near(y, of[3])))
        })
    };
    for node in all(svg, "json-alias") {
        let strokes = strokes(node);
        for (index, stroke) in strokes.iter().enumerate() {
            for end in [stroke[0], stroke[stroke.len() - 1]] {
                let others = strokes
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index);
                let mut others = others.flat_map(|(_, points)| points.windows(2));
                assert!(
                    on_box(end) || others.any(|pair| meet((pair[0], pair[1]), (end, end), 0.01)),
                    "a line ends at {end:?}\n{text}"
                );
            }
        }
    }
    // Each ring has a line that starts there.
    let starts: Vec<Point> = all(svg, "json-edge")
        .into_iter()
        .flat_map(strokes)
        .map(|stroke| stroke[0])
        .collect();
    let corners = all(svg, "json-box").into_iter().zip(boxes);
    for (node, of) in corners {
        for ring in node.children().filter(|node| has_class(*node, "json-port")) {
            let (x, y) = (of[0] + number(ring, "cx"), of[1] + number(ring, "cy"));
            assert!(
                starts
                    .iter()
                    .any(|start| (start.0 - x).abs() < 0.01 && (start.1 - y).abs() < 0.01),
                "no line at the ring {x}, {y}\n{text}"
            );
        }
    }
}

/// Random documents from a linear congruential generator.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }

    fn value(&mut self, out: &mut String, depth: u64) {
        match self.below(if depth == 0 { 3 } else { 9 }) {
            0 => out.push_str("null"),
            1 => {
                let _ = write!(out, "{}", self.below(100_000));
            }
            2 => {
                let words = self.below(12);
                out.push('"');
                (0..words).for_each(|_| out.push_str("a word "));
                out.push('"');
            }
            3 | 4 => {
                out.push('[');
                for index in 0..self.below(5) {
                    if index > 0 {
                        out.push(',');
                    }
                    self.value(out, depth - 1);
                }
                out.push(']');
            }
            _ => self.object(out, depth),
        }
    }

    fn object(&mut self, out: &mut String, depth: u64) {
        out.push('{');
        for index in 0..=self.below(6) {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{}{index}\":", "key".repeat(1 + index as usize % 3));
            self.value(out, depth - 1);
        }
        out.push('}');
    }
}

impl Random {
    /// A value of a YAML document. `names` counts the anchors before it.
    fn yaml(&mut self, out: &mut String, depth: u64, names: &mut u64) {
        let choice = self.below(if depth == 0 { 4 } else { 9 });
        if *names > 0 && choice < 3 {
            let _ = write!(out, "*a{} ", self.below(*names));
            return;
        }
        if self.below(3) > 0 {
            let _ = write!(out, "&a{names} ");
            *names += 1;
        }
        match choice {
            0..4 => out.push_str("text"),
            4 | 5 => {
                out.push('[');
                for _ in 0..self.below(5) {
                    self.yaml(out, depth - 1, names);
                    out.push(',');
                }
                out.push(']');
            }
            _ => self.yaml_mapping(out, depth, names),
        }
    }

    fn yaml_mapping(&mut self, out: &mut String, depth: u64, names: &mut u64) {
        out.push('{');
        for index in 0..=self.below(6) {
            let _ = write!(out, "{}{index}: ", "key".repeat(1 + index as usize % 3));
            self.yaml(out, depth - 1, names);
            out.push(',');
        }
        out.push('}');
    }
}

#[test]
fn lines_of_aliases_keep_apart_from_boxes_and_other_lines() {
    let mut random = Random(5);
    for round in 0..80 {
        let mut document = String::new();
        random.yaml_mapping(&mut document, 2 + round % 4, &mut 0);
        for direction in ["LR", "RL", "TB", "BT"] {
            let text = format!("yaml\ndirection {direction}\n---\n{document}\n");
            check_drawing(&text, &draw(&text));
        }
        let settings = serde_json::json!({ "json": { "collapseDepth": 1 + round % 3 } });
        let text = format!("yaml\n{document}\n");
        check_drawing(&text, &with(settings, &text));
    }
}

#[test]
fn boxes_keep_apart_and_lines_do_not_cross() {
    let mut random = Random(11);
    for round in 0..60 {
        let mut document = String::new();
        random.object(&mut document, 2 + round % 4);
        for direction in ["LR", "RL", "TB", "BT"] {
            let text = format!("json\ndirection {direction}\n{document}\n");
            check_drawing(&text, &draw(&text));
        }
        let settings = serde_json::json!({
            "json": { "maxValueWidth": 20 + 10 * (round % 5), "collapseDepth": 1 + round % 3 }
        });
        let text = format!("json\n{document}\n");
        check_drawing(&text, &with(settings, &text));
    }
}

#[test]
fn a_row_with_very_many_lines_beside_it_still_crosses_none() {
    let mut document = String::from("{");
    for index in 0..70 {
        let _ = write!(document, "\"k{index}\":{{\"a\":{{\"b\":[1,2,3]}}}},");
    }
    document.push_str("\"last\":[[1],[2],[3]]}");
    for direction in ["LR", "TB", "BT"] {
        let text = format!("json\ndirection {direction}\n{document}\n");
        let svg = draw(&text);
        check_drawing(&text, &svg);
    }
}

#[test]
fn the_boxes_stand_where_the_direction_says() {
    let text = |direction| format!("json\ndirection {direction}\n{{\"a\": {{\"b\": 1}}}}");
    let place = |direction| {
        let svg = draw(&text(direction));
        let places = places(&Document::parse(&svg).unwrap());
        (places[0], places[1])
    };
    let (root, child) = place("LR");
    assert!(child[0] - root[2] >= 64.0);
    let (root, child) = place("RL");
    assert!(root[0] - child[2] >= 64.0);
    let (root, child) = place("TB");
    assert!(child[1] - root[3] >= 64.0);
    let (root, child) = place("BT");
    assert!(root[1] - child[3] >= 64.0);
}

#[test]
fn a_document_is_boxes_of_rows() {
    let svg = draw(
        "---\ntitle: A title\n---\njson\n{\"a\": 1.50, \"b\": {\"c\": true}, \"d\": [\"x\", null], \"e\": [{\"f\": 1}, [2, 3]], \"g\": {}, \"h\": []}",
    );
    assert_eq!(
        boxes(&svg),
        [
            vec![
                "A title",
                "a",
                "1.50",
                "b",
                "{1 key}",
                "d",
                "[2 items]",
                "e",
                "[2 items]",
                "g",
                "{ }",
                "h",
                "[ ]"
            ],
            vec!["b", "c", "true"],
            vec!["d", "0", "x", "1", "null"],
            vec!["e[0]", "f", "1"],
            vec!["e[1]", "0", "2", "1", "3"],
        ]
    );
    assert_eq!(svg.matches("class=\"json-port\"").count(), 3);
}

#[test]
fn a_document_without_entries_is_one_row() {
    assert_eq!(boxes(&draw("json\n\"a text\"")), [["a text"]]);
    assert_eq!(boxes(&draw("json\n{}")), [["{ }"]]);
    assert_eq!(boxes(&draw("json\n[ ]")), [["[ ]"]]);
    assert_eq!(
        boxes(&draw("json\n[{\"a\": 1}]")),
        [vec!["0", "{1 key}"], vec!["$[0]", "a", "1"]]
    );
}

#[test]
fn a_fold_leaves_a_mark() {
    let document =
        "{\"a\": {\"b\": {\"c\": 1}}, \"d\": [{\"e\": {\"f\": 2}}, {\"g\": 3}], \"h\": [[1]]}";
    let folds = |svg: &str| svg.matches("class=\"json-fold\"").count();

    let svg = draw(&format!(
        "json\na@{{ view: collapsed }}\nd[0]@{{ view: collapsed }}\nh@{{ view: collapsed }}\n{document}"
    ));
    assert_eq!(
        boxes(&svg),
        [
            vec!["a", "{1 key}", "d", "[2 items]", "h", "[1 item]"],
            vec!["d[0]", "{1 key}"],
            vec!["d[1]", "g", "3"],
        ]
    );
    assert_eq!(folds(&svg), 3);

    let settings = serde_json::json!({ "json": { "collapseDepth": 1 } });
    let svg = with(settings.clone(), &format!("json\n{document}"));
    assert_eq!(boxes(&svg).len(), 5);
    assert_eq!(folds(&svg), 2);
    let open = format!("json\nd@{{ view: expanded }}\n{document}");
    let svg = with(settings, &open);
    assert_eq!(boxes(&svg).len(), 6);
    assert_eq!(folds(&svg), 1);

    let settings = serde_json::json!({ "json": { "collapseDepth": 0 } });
    let svg = with(settings, &format!("json\n{document}"));
    assert_eq!(boxes(&svg).len(), 1);
    assert_eq!(folds(&svg), 3);
    assert!(!svg.contains("json-edge\""));

    // What a folded box holds can take more lines than its header, and the other way around.
    let settings = serde_json::json!({ "json": { "maxValueWidth": 34 } });
    let text = "json\na[0]@{ view: collapsed }\nlong name[0]@{ view: collapsed }\n{\"a\": [{\"b\": 1}], \"long name\": [{\"b\": 1}]}";
    let text = text.replace("long name[0]", "[\"long name\"][0]");
    let svg = with(settings, &text);
    check_drawing(&text, &svg);
    assert_eq!(
        boxes(&svg)[1..],
        [vec!["a[0]", "{1|key}"], vec!["long|nam|e[0]", "{1|key}"]]
    );
}

#[test]
fn a_wide_text_wraps_at_the_configured_width() {
    let document = "json\n{\"a key of words\": \"one two three four five\"}";
    let wrapped = with(
        serde_json::json!({ "json": { "maxValueWidth": 60 } }),
        document,
    );
    assert_eq!(
        boxes(&wrapped),
        [["a key of|words", "one two|three|four five"]]
    );
    let row = |svg: &str| {
        let places = places(&Document::parse(svg).unwrap());
        places[0][3] - places[0][1]
    };
    assert!(row(&wrapped) > row(&draw(document)));
    // A width that holds no character still draws them all.
    let narrow = with(
        serde_json::json!({ "json": { "maxValueWidth": 0 } }),
        "json\n[\"abc\"]",
    );
    assert_eq!(boxes(&narrow), [["0", "a|b|c"]]);
}

#[test]
fn an_item_header_does_not_repeat_a_long_name_whole() {
    let name = "k".repeat(500);
    let svg = with(
        serde_json::json!({ "json": { "maxValueWidth": 100_000 } }),
        &format!("json\n{{\"{name}\": [[1], [2]]}}"),
    );
    let boxes = boxes(&svg);
    assert_eq!(boxes[0][0], name);
    assert_eq!(boxes[2][0], format!("{}…[1]", &name[..120]));
}

#[test]
fn a_text_is_drawn_as_it_is() {
    let svg = draw(
        "json\n{\"a\": \"x\\ty\\n\\u0001\\u007f\\r\\b\\f\", \"b\": \"  two  \", \"<b>\": \"&amp; `c` #quot;\", \"c\": false}",
    );
    assert_eq!(
        boxes(&svg),
        [[
            "a",
            "x\\ty\\n\\u0001\\u007f\\r\\b\\f",
            "b",
            "  two  ",
            "<b>",
            "&amp; `c` #quot;",
            "c",
            "false"
        ]]
    );
    let document = Document::parse(&svg).unwrap();
    let kept: Vec<_> = document
        .descendants()
        .filter(|node| {
            node.attribute(("http://www.w3.org/XML/1998/namespace", "space"))
                .is_some()
        })
        .map(|node| node.text().unwrap())
        .collect();
    assert_eq!(kept, ["  two  "]);
}

#[test]
fn a_color_has_a_swatch() {
    let svg = draw("json\n[\"#f90\", \"#12ab9F\", \"#12\", \"#12345g\", \"red\", {\"#f90\": 1}]");
    let document = Document::parse(&svg).unwrap();
    let fills: Vec<_> = all(&document, "json-swatch")
        .iter()
        .map(|node| node.attribute("fill").unwrap())
        .collect();
    assert_eq!(fills, ["#f90", "#12ab9F"]);
}

#[test]
fn a_style_is_on_the_box_of_a_value_or_on_its_row() {
    let svg = draw(
        "json\nclassDef default stroke:#111\nclassDef a fill:#abc,color:#222,font-weight:bold\nclass box,list,text a\nstyle box stroke:#333,stroke-width:3px\n{\"box\": {\"x\": 1}, \"list\": [[1]], \"text\": \"t\", \"plain\": 1}",
    );
    let document = Document::parse(&svg).unwrap();
    let styles: Vec<_> = all(&document, "json-box")
        .iter()
        .map(|node| node.attribute("style").unwrap())
        .collect();
    assert_eq!(
        styles,
        [
            "--jsonStroke:#111;",
            "--jsonFill:#abc;--jsonStroke:#333;--jsonInk:#222;--jsonBlue:var(--jsonStroke,var(--nodeBorder));",
            "--jsonStroke:#111;",
        ]
    );
    let cards = all(&document, "json-card");
    assert_eq!(cards[1].attribute("style"), Some("stroke-width:3px;"));
    let rows: Vec<_> = all(&document, "json-row")
        .iter()
        .map(|row| {
            assert!(row.children().any(|node| has_class(node, "json-band")));
            let texts: Vec<_> = row
                .children()
                .filter(|node| node.has_tag_name("text"))
                .collect();
            assert!(
                texts
                    .iter()
                    .all(|text| text.attribute("style") == Some("font-weight:700;"))
            );
            (row.attribute("style").unwrap(), lines(texts[0]).join("|"))
        })
        .collect();
    let style = "--jsonRowFill:#abc;--jsonInk:#222;";
    assert_eq!(
        rows,
        [(style, "list".to_owned()), (style, "text".to_owned())]
    );
}

#[test]
fn a_later_declaration_wins_and_an_unsafe_one_is_left_out() {
    let svg = draw(
        "json\nstyle $ stroke-width:1px,opacity:.5,stroke-width:4px,fill:red}x{y,color:#111\nstyle a font-style:italic,font-size:20px,font-size:huge,font-weight:oops\nstyle b font-size:0,text-decoration:underline\n{\"a\": null, \"b\": 1}",
    );
    let document = Document::parse(&svg).unwrap();
    let card = all(&document, "json-card")[0];
    assert_eq!(
        card.attribute("style"),
        Some("stroke-width:4px;opacity:.5;")
    );
    assert_eq!(
        all(&document, "json-box")[0].attribute("style"),
        Some("--jsonInk:#111;")
    );
    let style = |class| {
        all(&document, class)
            .iter()
            .map(|node| node.attribute("style"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        style("json-key"),
        [
            Some("font-style:italic;font-size:20px;"),
            Some("text-decoration:underline;")
        ]
    );
    // `null` is italic by the style sheet.
    assert_eq!(style("json-null"), [Some("font-size:20px;")]);
}

#[test]
fn a_value_that_css_does_not_read_leaves_the_one_before_it() {
    let long = "a".repeat(200);
    let svg = draw(&format!(
        "json\nclassDef a,b fill:red,stroke-width:2px,text-decoration:underline\nclassDef b fill:none,stroke:rgb(1 2 3)!important\nclass a a\nclass b b\nstyle a fill:#12345,fill:none here,fill:var(--{long}),stroke-width:wide,stroke-width:3px !important,text-decoration:under,color:none\n{{\"a\": {{\"x\": 1}}, \"b\": {{\"y\": 2}}}}"
    ));
    let document = Document::parse(&svg).unwrap();
    let style = |class| {
        all(&document, class)
            .iter()
            .filter_map(|node| node.attribute("style"))
            .collect::<Vec<_>>()
    };
    let head = "--jsonBlue:var(--jsonStroke,var(--nodeBorder));";
    assert_eq!(
        style("json-box"),
        [
            format!("--jsonFill:red;{head}"),
            format!("--jsonFill:transparent;--jsonStroke:rgb(1 2 3);{head}"),
        ]
    );
    assert_eq!(
        style("json-card"),
        ["stroke-width:3px;", "stroke-width:2px;"]
    );
    assert_eq!(style("json-key"), ["text-decoration:underline;"; 2]);
    // A color with a channel too many and a sum of words are none, a comma ends a declaration, and
    // the case of the letters does not count.
    let svg = draw(
        "json\nstyle $ fill:lime,fill:rgb(1 2 3 4),stroke:OKLCH(70% 0.1 45) ! IMPORTANT,stroke-width:3,stroke-width:calc(oops),stroke-dasharray:5,2,font-weight:BOLD,font-style:Italic,font-size:20PX\n{\"a\": 1}",
    );
    for part in [
        "--jsonFill:lime;--jsonStroke:OKLCH(70% 0.1 45);",
        "stroke-width:3;stroke-dasharray:5;",
        "font-weight:700;font-style:italic;font-size:20px;",
    ] {
        assert!(svg.contains(part), "{part}");
    }
    // `none` is a paint and no color.
    let svg = draw(
        "json\nstyle $ fill:red,background-color:none,stroke:blue,border-color:none\n{\"a\": 1}",
    );
    assert!(svg.contains("--jsonFill:red;--jsonStroke:blue;"));
}

#[test]
fn the_variables_of_mermaid_apply_only_when_they_are_set() {
    let text = "json\n{\"a\": {\"b\": 1}, \"c\": 2}";
    let plain = draw(text);
    for name in [
        "--jsonHead:",
        "--jsonLine:",
        "--jsonNull:",
        "json-separator",
    ] {
        assert!(!plain.contains(name), "{name}");
    }
    let svg = with(
        serde_json::json!({ "themeVariables": {
            "jsonHeaderBkg1": "#101010",
            "jsonBorder13": "#202020",
            "jsonNullColor": "#303030",
            "jsonRowSeparator": "#404040",
        }}),
        text,
    );
    for rule in [
        " .json-depth-1{--jsonHead:#101010;}",
        "--jsonNull:#303030;",
        "--jsonSeparator:#404040;",
        " .json-separator{stroke:var(--jsonSeparator);",
    ] {
        assert!(svg.contains(rule), "{rule}");
    }
    assert!(!svg.contains("#202020"), "a depth beyond the twelve colors");
    assert_eq!(svg.matches("class=\"json-separator\"").count(), 1);
}

#[test]
fn both_schemes_are_in_one_drawing() {
    let svg = draw("json\n{\"a\": \"text\"}");
    assert!(svg.contains("--jsonString:light-dark(#156346,#9BDAB8);"));
}

#[test]
fn the_root_says_what_the_drawing_is_and_how_large() {
    let text = "json\naccTitle: A title\naccDescr: What it shows\n{\"a\": 1}";
    let svg = draw(text);
    let document = Document::parse(&svg).unwrap();
    let root = document.root_element();
    assert_eq!(root.attribute("aria-roledescription"), Some("json"));
    assert_eq!(root.attribute("width"), Some("100%"));
    assert!(svg.contains(">A title</title>") && svg.contains(">What it shows</desc>"));
    let svg = with(
        serde_json::json!({ "json": { "useMaxWidth": false } }),
        text,
    );
    let document = Document::parse(&svg).unwrap();
    let root = document.root_element();
    assert_eq!(
        root.attribute("viewBox"),
        Some(&*format!(
            "0 0 {} {}",
            root.attribute("width").unwrap(),
            root.attribute("height").unwrap()
        ))
    );
}

#[test]
fn a_registered_face_sets_the_texts_of_its_weight_and_slant() {
    let mut fonts = FontRegistry::new();
    for (weight, style) in [
        (FontWeight::Normal, FontStyle::Normal),
        (FontWeight::Bold, FontStyle::Normal),
        (FontWeight::Normal, FontStyle::Italic),
    ] {
        let data = face(FontFamily::Sans, weight, style).data();
        fonts
            .register("House Sans", data.to_vec(), weight, style)
            .unwrap();
    }
    let settings = Value::from(serde_json::json!({ "fontFamily": "House Sans" }));
    let config = typed(&effective(
        Some(&settings),
        Some("json"),
        &Value::empty_object(),
    ))
    .unwrap();
    let diagram = json::parse(
        "json\nstyle a font-weight:bold\nstyle b font-weight:lighter,font-weight:normal,oblique\nstyle c font-weight:550,font-style:oblique,font-style:normal\n{\"a\": 1, \"b\": null, \"c\": null}",
    )
    .unwrap();
    let svg = render(&Context {
        fonts: Some(&Arc::new(fonts)),
        diagram: &diagram,
        section: &JsonSection {
            config: &config.json,
            tone: Tone::Dark,
            name: "json",
        },
        globals: &Globals::of(&config),
        theme: ThemeView {
            light: &ThemeTokens::from_value(&Theme::ReduxDarkColor.variables(Some(&settings))),
            dark: None,
        },
        id: "json",
    })
    .unwrap();
    assert!(!svg.contains("light-dark("), "one scheme alone");
    let document = Document::parse(&svg).unwrap();
    // Each style, without the name of the face.
    let styles = |class| {
        all(&document, class)
            .iter()
            .map(|node| {
                let style = node.attribute("style").unwrap_or_default();
                style.split_once("--fg-font-").map_or_else(
                    || style.to_owned(),
                    |(before, after)| format!("{before}{}", after.split_once(')').unwrap().1),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(styles("json-number"), ["font-family:var(;font-weight:700;"]);
    // The style sheet makes `null` italic and names the regular face.
    assert_eq!(
        styles("json-null"),
        [
            "font-family:var(;",
            "font-family:var(;font-weight:550;font-style:normal;"
        ]
    );
    assert_eq!(
        styles("json-key"),
        [
            "font-family:var(;font-weight:700;",
            "",
            "font-family:var(;font-weight:550;"
        ]
    );
}

#[test]
fn a_literal_block_keeps_its_lines() {
    let settings = serde_json::json!({ "json": { "maxValueWidth": 69 } });
    let svg = with(
        settings,
        "yaml\nliteral: |\n  one\n\n  one two three\n  tab\there\nkeep: |+\n  end\n\nfolded: >\n  one\n  two\n  three\nquoted: \"a\\nb\"\nempty: |\nnumber: 0x1F\nnothing: ~",
    );
    assert_eq!(
        boxes(&svg),
        [[
            "literal",
            "one||one two|three|tab\\there",
            "keep",
            "end|",
            "folded",
            "one two|three\\n",
            "quoted",
            "a\\nb",
            "empty",
            "",
            "number",
            "0x1F",
            "nothing",
            "null",
        ]]
    );
    assert!(svg.contains("aria-roledescription=\"yaml\""));
    assert!(!svg.contains("json-alias"));
}

#[test]
fn an_alias_shows_a_scalar_and_leads_to_the_box_of_a_nested_value() {
    let svg = draw(
        "yaml\ntext: &t \"#f90\"\nliteral: &l |+\n  a\n\nnone: &n\nempty: &e {}\nblank: &b \"\"\nlist: &list [x]\n&key named: 1\nuse:\n  - *t\n  - *l\n  - *n\n  - *e\n  - *b\n  - *list\n  - *key\n",
    );
    let boxes = boxes(&svg);
    assert_eq!(
        boxes[2],
        [
            "use",
            "0",
            "#f90 (*t)",
            "1",
            "a|(*l)",
            "2",
            "null (*n)",
            "3",
            "{ } (*e)",
            "4",
            "(*b)",
            "5",
            "*list",
            "6",
            "named (*key)"
        ]
    );
    let document = Document::parse(&svg).unwrap();
    assert_eq!(all(&document, "json-alias").len(), 1);
    assert_eq!(all(&document, "json-swatch").len(), 2);
    // Two rows lead to boxes and one refers to a box.
    assert_eq!(all(&document, "json-port").len(), 3);
    assert!(svg.contains(" .json-alias{stroke-dasharray:5 4;}"));
}

#[test]
fn the_aliases_of_a_value_share_one_line_on_each_side_of_it() {
    // The lines, and the rows that lead to a box or refer to one.
    let lines = |text: &str| {
        let svg = draw(text);
        check_drawing(text, &svg);
        let document = Document::parse(&svg).unwrap();
        (
            all(&document, "json-alias").len(),
            all(&document, "json-port").len(),
        )
    };
    // From the same depth and from below, and from above.
    let text = "yaml\na: &a\n  b: 1\n  self: *a\nc:\n  d: *a\n  e: {f: *a}\n";
    assert_eq!(lines(text), (1, 6));
    assert_eq!(lines(&format!("{text}g: *a\n")), (2, 7));
    // The items of an array without a box: one line enters each of them, and an alias of one item
    // has its own.
    let text = "yaml\na: &a\n  - &one {b: 1}\n  - {b: 2}\n  - {b: 3}\nc: *a\n";
    assert_eq!(lines(text), (1, 2));
    assert_eq!(lines(&format!("{text}d: *one\n")), (2, 3));
    // The document itself.
    assert_eq!(lines("yaml\n&all\na: *all\n"), (1, 1));
    assert_eq!(lines("yaml\n&all\na: *all\nb: {c: *all}\n"), (1, 3));
}

#[test]
fn an_alias_of_a_folded_value_has_no_line() {
    let body = "a: &a\n  b: &b {c: 1}\nd: [*a, *b]\nlist: &list\n  - &item {e: 1}\n  - {f: 2}\ng: [*list, *item]\n";
    let count = |statements: &str| {
        let svg = draw(&format!("yaml\n{statements}---\n{body}"));
        svg.matches("class=\"json-edge json-alias\"").count()
    };
    assert_eq!(count(""), 4);
    assert_eq!(count("a.b@{ view: collapsed }\n"), 3);
    assert_eq!(count("a@{ view: collapsed }\n"), 2);
    // A folded item is still there as a header, and a folded array has nothing.
    assert_eq!(count("list[0]@{ view: collapsed }\n"), 4);
    assert_eq!(count("list@{ view: collapsed }\n"), 2);
}

#[test]
fn many_lines_of_aliases_have_a_track_of_their_own() {
    // Each line is around the ones before it, so all of them are beside each other. The second
    // group is below the first one.
    let mut text = String::from("yaml\n");
    for group in ["a", "b"] {
        for index in 0..60 {
            let _ = writeln!(text, "{group}{index}: &{group}{index} {{x: 1}}");
        }
        let _ = writeln!(text, "{group}s:");
        for index in (0..60).rev() {
            let _ = writeln!(text, "  l{index}: *{group}{index}");
        }
    }
    let down = text.replacen('\n', "\ndirection TB\n", 1);
    for text in [text, down] {
        let svg = draw(&text);
        check_drawing(&text, &svg);
        let document = Document::parse(&svg).unwrap();
        assert_eq!(all(&document, "json-alias").len(), 120);
    }
}

#[test]
fn many_aliases_in_a_box_take_linear_time() {
    let started = std::time::Instant::now();
    let svg = draw(&format!("yaml\n&all [{}]", "*all,".repeat(20_000)));
    assert_eq!(svg.matches("json-port").count(), 20_001);
    let elapsed = started.elapsed();
    assert!(elapsed.as_secs() < 20, "{elapsed:?}");
}
