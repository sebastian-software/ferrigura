//! The labels of the charts read as Mermaid 13 reads them: a written `\n` and `<br>` break the
//! line, the drawn tags style their runs, and a quoted markdown string is Markdown (pie D225 and
//! #1368, gantt D803, XY chart D385, quadrant chart). The inputs are those of Mermaid 13's layout
//! specs where it has them. These are not ports of 12.4.1 specs and do not count toward the spec
//! coverage.

use ferrigura::render;
use ferrigura_model::value::Value;

fn svg(source: &str) -> String {
    render(source, &Value::empty_object()).expect("renders")
}

/// One drawn `<text>`: its lines, each with its text and its `y` (`None` for a one-line text
/// written without line `tspan`s).
#[derive(Debug)]
struct Text {
    lines: Vec<(String, Option<f64>)>,
    /// The opening tag of the element.
    tag: String,
}

impl Text {
    fn texts(&self) -> Vec<&str> {
        self.lines.iter().map(|(text, _)| text.as_str()).collect()
    }
}

fn attribute(tag: &str, name: &str) -> Option<f64> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = at + tag[at..].find('"')?;
    tag[at..end].parse().ok()
}

/// Every `<text>` element of the SVG. A line of a label of several lines or styled runs is a
/// `tspan` with its own `x` and `y`; its runs are `tspan`s inside it.
fn texts(svg: &str) -> Vec<Text> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<text") {
        let open_end = start + rest[start..].find('>').expect("a closed tag");
        let tag = rest[start..open_end].to_owned();
        let body_start = open_end + 1;
        let end = body_start + rest[body_start..].find("</text>").expect("a closed text");
        let body = &rest[body_start..end];
        let mut lines: Vec<(String, Option<f64>)> = Vec::new();
        let mut in_tag = false;
        let mut current_tag = String::new();
        for c in body.chars() {
            match (in_tag, c) {
                (false, '<') => {
                    in_tag = true;
                    current_tag.clear();
                }
                (true, '>') => {
                    in_tag = false;
                    if current_tag.starts_with("tspan x=") {
                        lines.push((String::new(), attribute(&current_tag, "y")));
                    }
                }
                (true, c) => current_tag.push(c),
                (false, c) => {
                    if lines.is_empty() {
                        lines.push((String::new(), None));
                    }
                    lines.last_mut().expect("a line").0.push(c);
                }
            }
        }
        for line in &mut lines {
            line.0 = line
                .0
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&")
                .trim()
                .to_owned();
        }
        out.push(Text { lines, tag });
        rest = &rest[end..];
    }
    out
}

fn find<'a>(texts: &'a [Text], first_line: &str) -> &'a Text {
    texts
        .iter()
        .find(|text| {
            text.lines
                .first()
                .is_some_and(|(line, _)| line == first_line)
        })
        .unwrap_or_else(|| panic!("a text starting with {first_line:?} in {texts:#?}"))
}

/// The words drawn in `font-weight="bold"` or in `font-style="italic"` runs.
fn styled(svg: &str, attribute: &str) -> Vec<String> {
    svg.split(attribute)
        .skip(1)
        .filter_map(|after| {
            let body = &after[after.find('>')? + 1..];
            let end = body.find('<')?;
            Some(body[..end].trim().to_owned())
        })
        .filter(|word| !word.is_empty())
        .collect()
}

/// The `y` of each `translate(x, y)` of the elements with `class`, in order.
fn translate_ys(svg: &str, class: &str) -> Vec<f64> {
    svg.split(&format!("class=\"{class}\""))
        .skip(1)
        .filter_map(|after| {
            let at = after.find("translate(")? + "translate(".len();
            let end = at + after[at..].find(')')?;
            let (_, y) = after[at..end].split_once(',')?;
            y.trim().parse().ok()
        })
        .collect()
}

const CLASSIC_PIE: &str = "%%{init: {\"pie\": {\"textPosition\": 0.5}}}%%\n";

#[test]
fn a_pie_legend_row_takes_the_height_of_its_label() {
    // Mermaid 13: `a legend row takes its label's height; rows of one line keep v12's 22 px`.
    let svg = svg(&format!(
        "{CLASSIC_PIE}pie\n  \"One<br>two<br>three\" : 1\n  \"B\" : 1\n  \"C\" : 1\n"
    ));
    let all = texts(&svg);
    let label = find(&all, "One");
    assert_eq!(label.texts(), ["One", "two", "three"]);
    let ys: Vec<f64> = label.lines.iter().map(|(_, y)| y.expect("a y")).collect();
    let pitch = ys[1] - ys[0];
    assert!(pitch > 0.0 && (ys[2] - ys[1] - pitch).abs() < 1e-9);
    let rows = translate_ys(&svg, "legend");
    assert_eq!(rows.len(), 3);
    assert!(
        (rows[1] - rows[0] - (22.0 + 2.0 * pitch)).abs() < 1e-9,
        "{rows:?}"
    );
    assert!((rows[2] - rows[1] - 22.0).abs() < 1e-9, "{rows:?}");
    // Still centered on the pie: three rows of 22 px and two extra lines.
    assert!(
        (rows[0] + (3.0 * 22.0 + 2.0 * pitch) / 2.0).abs() < 1e-9,
        "{rows:?}"
    );
}

#[test]
fn a_pie_title_of_several_lines_grows_up_from_the_one_line_baseline() {
    // Mermaid 13: `a title of several lines grows up from v12's baseline, clear of the pie`.
    let svg = svg(&format!(
        "{CLASSIC_PIE}pie title L1<br>L2<br>L3\n  \"A\" : 1\n  \"B\" : 1\n"
    ));
    let all = texts(&svg);
    let title = find(&all, "L1");
    assert_eq!(title.texts(), ["L1", "L2", "L3"]);
    let last = title.lines[2].1.expect("a y");
    // The last line's baseline is where a title of one line is drawn.
    let one = svg_one_line_title_y();
    assert!((last - one).abs() < 1e-9, "{last} {one}");
    // The view box grows up by the lines.
    let first = title.lines[0].1.expect("a y");
    let view_y: f64 = svg
        .split("viewBox=\"")
        .nth(1)
        .and_then(|rest| rest.split(' ').nth(1))
        .and_then(|y| y.parse().ok())
        .expect("a view box y");
    assert!((view_y - (first - last)).abs() < 1e-9, "{view_y}");
}

fn svg_one_line_title_y() -> f64 {
    let svg = svg(&format!(
        "{CLASSIC_PIE}pie title L1\n  \"A\" : 1\n  \"B\" : 1\n"
    ));
    attribute(&find(&texts(&svg), "L1").tag, "y").expect("a y")
}

#[test]
fn a_pie_markdown_string_is_markdown_in_the_legend_and_the_title() {
    // Mermaid 13: `lays out a markdown string as markdown in the legend and the title (#1368)`.
    let svg = svg(&format!(
        "{CLASSIC_PIE}pie showData title \"`*T* y`\"\n  \"`**md** x`\" : 1\n  \"B\" : 1\n"
    ));
    let all = texts(&svg);
    assert_eq!(find(&all, "md x [1]").texts(), ["md x [1]"]);
    assert_eq!(find(&all, "T y").texts(), ["T y"]);
    assert!(styled(&svg, "font-weight=\"bold\"").contains(&"md".to_owned()));
    assert!(styled(&svg, "font-style=\"italic\"").contains(&"T".to_owned()));
    // A plain row is drawn as before.
    assert_eq!(find(&all, "B [1]").lines[0].1, None);
}

#[test]
fn a_pie_label_of_one_plain_line_keeps_its_one_line_text() {
    let svg = svg(&format!("{CLASSIC_PIE}pie title Pets\n  \"Dogs\" : 1\n"));
    assert!(!svg.contains("<tspan"), "{svg}");
}

fn gantt(label: &str) -> String {
    svg(&format!(
        "gantt\n  dateFormat YYYY-MM-DD\n  title title {label}\n  section section {label}\n  task {label} :a, 2014-01-01, 1d\n"
    ))
}

#[test]
fn gantt_draws_the_tags_of_its_title_section_names_and_task_labels() {
    // Mermaid 13: `draws the common tags in the title, section names and task labels` (D803).
    let svg = gantt("<b>b</b> <i>i</i><br>H<sub>2</sub>O");
    let all = texts(&svg);
    for kind in ["title", "section", "task"] {
        assert_eq!(
            find(&all, &format!("{kind} b i")).texts(),
            [&format!("{kind} b i") as &str, "H2O"]
        );
    }
    assert_eq!(
        styled(&svg, "font-weight=\"bold\"")
            .iter()
            .filter(|word| *word == "b")
            .count(),
        3
    );
    assert_eq!(
        styled(&svg, "font-style=\"italic\"")
            .iter()
            .filter(|word| *word == "i")
            .count(),
        3
    );
    assert_eq!(svg.matches(">2</tspan>").count(), 3, "{svg}");
}

#[test]
fn gantt_reads_a_quoted_markdown_string_and_breaks_a_written_line_break() {
    // Mermaid 13: `reads a quoted markdown string as markdown, without its wrapper` and
    // `breaks a written \n in the title, section names and task labels` (D803).
    let svg = svg(concat!(
        "gantt\n  dateFormat YYYY-MM-DD\n",
        "  title \"`title **b** _i_`\"\n",
        "  section \"`section **b** _i_`\"\n",
        "  task one\\ntwo :a, 2014-01-01, 1d\n",
    ));
    let all = texts(&svg);
    assert_eq!(find(&all, "title b i").texts(), ["title b i"]);
    assert_eq!(find(&all, "section b i").texts(), ["section b i"]);
    assert_eq!(find(&all, "task one").texts(), ["task one", "two"]);
    assert_eq!(
        styled(&svg, "font-weight=\"bold\"")
            .iter()
            .filter(|word| *word == "b")
            .count(),
        2
    );
}

#[test]
fn gantt_draws_plain_markdown_as_written() {
    // Mermaid 13: `draws plain markdown, bare backticks and a code span as written by default`.
    let svg = gantt("**b** _i_");
    let all = texts(&svg);
    assert_eq!(find(&all, "title **b** _i_").lines[0].1, None);
    assert_eq!(find(&all, "task **b** _i_").lines[0].1, None);
}

#[test]
fn an_xy_chart_breaks_a_category_and_its_titles_and_gives_them_room() {
    // Mermaid 13: `lays out author text by core label layout (D385): <br> breaks a category` and
    // `breaks the title and the axis titles at <br> too, and gives them the room (D385)`.
    let category = svg("xychart\n  x-axis [\"one<br>two\", b]\n  bar [1, 2]\n");
    assert_eq!(find(&texts(&category), "one").texts(), ["one", "two"]);
    assert_eq!(find(&texts(&category), "b").lines[0].1, None);

    let one =
        svg("xychart\n  title \"T\"\n  x-axis \"X\" [a]\n  y-axis \"Y\" 0 --> 5\n  bar [1]\n");
    let two = svg(
        "xychart\n  title \"T<br>t\"\n  x-axis \"X<br>x\" [a]\n  y-axis \"Y<br>y\" 0 --> 5\n  bar [1]\n",
    );
    let all = texts(&two);
    for first in ["T", "X", "Y"] {
        assert_eq!(find(&all, first).lines.len(), 2, "{first}");
    }
    // The plot is smaller: the bar's base, where its path starts, stands higher.
    let base = |svg: &str| -> f64 {
        let rest = svg.split("bar-plot-0").nth(1).expect("a bar plot");
        let path = &rest[rest.find("d=\"M").expect("a bar") + 4..];
        let point = &path[..path.find('V').expect("the side of the bar")];
        point
            .split(',')
            .nth(1)
            .and_then(|y| y.parse().ok())
            .expect("the y of the base")
    };
    let (one_base, two_base) = (base(&one), base(&two));
    assert!(two_base <= one_base - 1.0, "{one_base} {two_base}");
}

#[test]
fn an_xy_chart_spaces_legend_rows_by_the_extra_lines_of_a_name() {
    // Mermaid 13: `spaces legend rows by a name's extra lines, single lines as v12 (D385)`.
    let source = |name: &str| {
        format!("xychart\n  line \"{name}\" [1, 2]\n  line \"b\" [2, 1]\n  bar \"c\" [1, 1]\n")
    };
    let rows = |svg: &str| -> Vec<f64> {
        let legend = svg.split("class=\"legend\"").nth(1).expect("a legend");
        let labels = &legend[legend.find("class=\"label\"").expect("legend labels")..];
        labels
            .split("<text")
            .skip(1)
            .map(|text| {
                let at = text.find("translate(").expect("a transform") + "translate(".len();
                let end = at + text[at..].find(')').expect("a closed transform");
                text[at..end]
                    .split(',')
                    .nth(1)
                    .and_then(|y| y.trim().parse().ok())
                    .expect("a y")
            })
            .collect()
    };
    let plain = rows(&svg(&source("a")));
    let step = plain[1] - plain[0];
    assert!((step - 14.0 * 1.5).abs() < 1e-9, "{step}");
    let broken_svg = svg(&source("a<br>two<br>three"));
    assert_eq!(
        find(&texts(&broken_svg), "a").texts(),
        ["a", "two", "three"]
    );
    let broken = rows(&broken_svg);
    assert!(broken[1] - broken[0] > step, "{broken:?}");
    assert!((broken[2] - broken[1] - step).abs() < 1e-9, "{broken:?}");
}

#[test]
fn an_xy_chart_reads_a_quoted_markdown_string_and_keeps_numbers_plain() {
    let svg = svg(
        "xychart\n  title \"`**Sales** 2024`\"\n  x-axis [\"`*Jan*`\", \"1.\"]\n  bar [1, 2]\n",
    );
    let all = texts(&svg);
    assert_eq!(find(&all, "Sales 2024").texts(), ["Sales 2024"]);
    assert_eq!(find(&all, "Jan").texts(), ["Jan"]);
    assert_eq!(find(&all, "1.").lines[0].1, None);
}

#[test]
fn a_quadrant_chart_reads_markdown_strings_and_line_breaks_in_its_labels() {
    let svg = svg(concat!(
        "quadrantChart\n",
        "  title Reach\\nof campaigns\n",
        "  x-axis \"Low<br>reach\" --> Far\n",
        "  y-axis Low --> \"High\\nengagement\"\n",
        "  quadrant-1 \"`We should **expand**`\"\n",
        "  quadrant-2 Plain\n",
        "  \"`**Campaign** A`\": [0.3, 0.6]\n",
    ));
    let all = texts(&svg);
    assert_eq!(find(&all, "Reach").texts(), ["Reach", "of campaigns"]);
    assert_eq!(find(&all, "Low").texts(), ["Low", "reach"]);
    assert_eq!(find(&all, "High").texts(), ["High", "engagement"]);
    assert_eq!(find(&all, "We should expand").texts(), ["We should expand"]);
    assert_eq!(find(&all, "Campaign A").texts(), ["Campaign A"]);
    assert_eq!(find(&all, "Plain").lines[0].1, None);
    let bold = styled(&svg, "font-weight=\"bold\"");
    assert!(bold.contains(&"Campaign".to_owned()), "{bold:?}");
    // The title's lines grow up from its one-line place, and the view box with them.
    let view_y: f64 = svg
        .split("viewBox=\"")
        .nth(1)
        .and_then(|rest| rest.split(' ').nth(1))
        .and_then(|y| y.parse().ok())
        .expect("a view box y");
    assert!(view_y < 0.0, "{view_y}");
}

#[test]
fn chart_titles_share_the_default_size_weight_and_alignment() {
    for source in [
        "gantt\n  title Revenue\n  dateFormat YYYY-MM-DD\n  Sales :a, 2026-03-02, 1d\n",
        "pie title Revenue\n  \"Sales\" : 2\n",
        "quadrantChart\n  title Revenue\n  Sales: [0.2, 0.3]\n",
        "xychart\n  title Revenue\n  bar [1, 2]\n",
    ] {
        let svg = svg(source);
        let all = texts(&svg);
        let title = &find(&all, "Revenue").tag;
        assert!(title.contains("font-weight=\"600\""), "{title}");
        if source.starts_with("pie") {
            assert!(svg.contains(".pieTitleText{text-anchor: start;font-size: 20px;"));
        } else {
            assert_eq!(attribute(title, "font-size"), Some(20.0), "{title}");
            if source.starts_with("gantt") {
                assert!(svg.contains(".titleText{text-anchor: start;"));
                assert_eq!(attribute(title, "x"), Some(10.0));
            } else {
                assert!(title.contains("text-anchor=\"start\""), "{title}");
            }
        }
    }
}

#[test]
fn chart_titles_keep_explicit_theme_settings() {
    let settings = Value::from(serde_json::json!({
        "themeVariables": {"titleColor": "#123456", "pieTitleTextSize": "22px"}
    }));
    let gantt = render(
        "gantt\n  title Revenue\n  dateFormat YYYY-MM-DD\n  Sales :a, 2026-03-02, 1d\n",
        &settings,
    )
    .unwrap();
    let all = texts(&gantt);
    let title = &find(&all, "Revenue").tag;
    assert!(title.contains("fill=\"#123456\""), "{title}");
    let pie = render("pie title Revenue\n  \"Sales\" : 2\n", &settings).unwrap();
    assert!(pie.contains(".pieTitleText{text-anchor: start;font-size: 22px;"));
}

#[test]
fn quadrant_points_follow_the_default_and_the_explicit_size() {
    let source = "quadrantChart\n  Setup: [0.8, 0.75]\n";
    for (settings, size) in [
        (serde_json::json!({}), 14.0),
        (
            serde_json::json!({"quadrantChart":{"pointLabelFontSize":12}}),
            12.0,
        ),
    ] {
        let drawing = render(source, &Value::from(settings)).unwrap();
        assert_eq!(
            attribute(&find(&texts(&drawing), "Setup").tag, "font-size"),
            Some(size)
        );
    }
}
