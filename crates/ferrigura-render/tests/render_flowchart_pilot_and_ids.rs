//! Integration tests for flowchart pilot geometry, compacting, retry/side-exit turns,
//! unified pipeline ID normalization and fragment remapping, curve generators, missing glyphs,
//! and Markdown label lexing.

use ferrigura_model::config::{defaults, typed};
use ferrigura_model::theme::{Theme, ThemeTokens};
use ferrigura_model::value::Value;
use ferrigura_render::context::{Context, Globals, ThemeView};
use ferrigura_render::flowchart;
use ferrigura_render::flowchart::pilot;
use ferrigura_render::missing_glyphs::with_glyph_output;
use ferrigura_render::style::Tone;
use ferrigura_render::unified::data::{Edge, LayoutData, Node};
use ferrigura_render::unified::geom::Point;
use ferrigura_render::unified::markdown::{MarkdownWordType, markdown_to_lines};
use ferrigura_render::unified::path::{
    Curve, curve_path, marker_offset, marker_offset2, path_bounds, path_length,
};
use ferrigura_render::unified::{Config, Section, pipeline};
use ferrigura_syntax::class::parse as parse_class;
use ferrigura_syntax::flowchart::parse as parse_flowchart;
use serde_json::{Value as JsonValue, json};

fn make_setup(
    mutate: impl FnOnce(&mut Value),
) -> (ferrigura_model::config::MermaidConfig, Globals, ThemeTokens) {
    let mut val = defaults();
    mutate(&mut val);
    let config = typed(&val).expect("valid config");
    let globals = Globals::of(&config);
    let light = ThemeTokens::from_value(&Theme::ReduxColor.variables(None));
    (config, globals, light)
}

#[test]
fn pilot_captured_geometry_resize_compact_and_errors() {
    let source = "\
flowchart TD
    S([Start]) --> A[Step One]
    A -->|go| D{Check}
    D -->|yes| H{{Hex}}
    H --> H
    subgraph G [Box]
        X[Inner]
    end
    H --> X
";
    let diagram = parse_flowchart(source).expect("parse flowchart");
    let (config, globals, light) = make_setup(|_| {});
    let mut section = Section::of(&config);
    section.tone = Tone::Light;
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        id: "pilot-svg",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };

    let exported = pilot::elk_geometry(&ctx).expect("elk_geometry");
    let roundtrip = pilot::captured_geometry(&ctx, exported.clone()).expect("captured_geometry");
    assert!(roundtrip["nodes"].is_array());
    let painted = pilot::paint_captured(&ctx, exported.clone()).expect("paint_captured");
    assert!(painted.starts_with("<svg"));

    // Custom rectilinear capture that resizes rect, stadium, diamond, and hexagon and leaves
    // wide empty corridors so flowchart::compact::compact and grid::align run.
    let mut resized = exported.clone();
    for node in resized["nodes"].as_array_mut().unwrap() {
        let id = node["id"].as_str().unwrap().to_owned();
        if id == "S" || id == "A" || id == "D" || id == "H" {
            let w = node["width"].as_f64().unwrap();
            let h = node["height"].as_f64().unwrap();
            node["width"] = json!(w + 40.0);
            node["height"] = json!(h + 24.0);
        }
        if id == "X" {
            node["x"] = json!(node["x"].as_f64().unwrap() + 400.0);
            node["y"] = json!(node["y"].as_f64().unwrap() + 300.0);
        }
    }
    for edge in resized["edges"].as_array_mut().unwrap() {
        if let Some(pts) = edge["points"].as_array_mut()
            && let (Some(first), Some(last)) = (pts.first().cloned(), pts.last().cloned())
        {
            let x0 = first["x"].as_f64().unwrap();
            let y0 = first["y"].as_f64().unwrap();
            let x1 = last["x"].as_f64().unwrap();
            let y1 = last["y"].as_f64().unwrap();
            *pts = vec![
                json!({"x": x0, "y": y0}),
                json!({"x": x1, "y": y0}),
                json!({"x": x1, "y": y1}),
            ];
        }
    }
    let compact_svg = pilot::paint_captured(&ctx, resized).expect("resized & compacted paint");
    assert!(compact_svg.starts_with("<svg"));

    // Error paths in pilot::apply & layout_time_ns.
    assert!(pilot::captured_geometry(&ctx, json!({"bad": true})).is_err());
    assert!(pilot::paint_captured(&ctx, json!("not an object")).is_err());

    let mut missing_node = exported.clone();
    missing_node["nodes"].as_array_mut().unwrap().pop();
    assert!(pilot::captured_geometry(&ctx, missing_node).is_err());

    let mut neg_dim = exported.clone();
    neg_dim["nodes"][0]["width"] = json!(-10.0);
    assert!(pilot::captured_geometry(&ctx, neg_dim).is_err());

    let mut tiny_rect = exported.clone();
    for node in tiny_rect["nodes"].as_array_mut().unwrap() {
        if node["id"].as_str() == Some("A") {
            node["width"] = json!(1.0);
            node["height"] = json!(1.0);
        }
    }
    assert!(pilot::captured_geometry(&ctx, tiny_rect).is_err());

    let mut tiny_diamond = exported.clone();
    for node in tiny_diamond["nodes"].as_array_mut().unwrap() {
        if node["id"].as_str() == Some("D") {
            node["width"] = json!(1.0);
            node["height"] = json!(1.0);
        }
    }
    assert!(pilot::captured_geometry(&ctx, tiny_diamond).is_err());

    let mut short_edge = exported.clone();
    short_edge["edges"][0]["points"] = json!([{"x": 0.0, "y": 0.0}]);
    assert!(pilot::captured_geometry(&ctx, short_edge).is_err());

    let mut missing_label = exported.clone();
    for edge in missing_label["edges"].as_array_mut().unwrap() {
        if edge["label"].is_object() {
            edge["label"] = JsonValue::Null;
        }
    }
    assert!(pilot::captured_geometry(&ctx, missing_label).is_err());

    #[cfg(not(feature = "tala"))]
    assert!(pilot::layout_time_ns(&ctx, true).is_err());
}

#[test]
fn edges_end_on_the_drawings_and_captions_of_bpmn_shapes() {
    let source = "\
flowchart TB
    s@{ shape: bpmn-start, label: \"Order received\" } --> a@{ shape: bpmn-activity, label: \"Check\" }
    a --> g@{ shape: bpmn-gateway, label: \"In stock?\" }
    a --> i@{ shape: bpmn-intermediate, label: \"Wait for pickup\" }
    a --> b@{ shape: bpmn-boundary, label: \"Supplier timeout\" }
    a --> d@{ shape: bpmn-data, label: \"Order\" }
    a --> t@{ shape: bpmn-data-store, label: \"Inventory\" }
    n@{ shape: bpmn-annotation, label: \"Checked once per hour by the nightly inventory job\" } --- a
    a --> e@{ shape: bpmn-end, label: \"Order shipped\" }
";
    let diagram = parse_flowchart(source).expect("parse flowchart");
    let (config, globals, light) = make_setup(|_| {});
    let section = Section::of(&config);
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        id: "bpmn",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    let svg = flowchart::render(&ctx).expect("render the shapes");
    for class in [
        "bpmn-gateway-diamond",
        "bpmn-activity-rect",
        "bpmn-data-page",
        "bpmn-store-body",
        "bpmn-annotation-bracket",
    ] {
        assert!(svg.contains(class), "{class}");
    }

    let exported = pilot::elk_geometry(&ctx).expect("elk_geometry");
    let number = |value: &JsonValue| value.as_f64().expect("a number");
    let node = exported["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|node| node["id"] == "e"))
        .expect("the end event");
    let half = number(&node["width"]) / 2.0;
    let x = number(&node["x"]) + half;
    let y = number(&node["y"]) + number(&node["height"]) / 2.0;
    let lower = number(&node["y"]) + number(&node["height"]);
    // The caption is wider than the ring of radius 18, and stands under it.
    assert!(half > 30.0 && lower > y + 40.0, "{half} {lower}");
    let ends_at = |from: (f64, f64), to: (f64, f64)| {
        let mut capture = exported.clone();
        let edge = capture["edges"]
            .as_array_mut()
            .and_then(|edges| edges.last_mut())
            .expect("the edge to the end event");
        edge["points"] = json!([{"x": from.0, "y": from.1}, {"x": to.0, "y": to.1}]);
        let painted = pilot::captured_geometry(&ctx, capture).expect("captured_geometry");
        let points = painted["edges"]
            .as_array()
            .and_then(|edges| edges.last())
            .expect("the edge")["points"]
            .as_array()
            .expect("its points")
            .clone();
        let end = points.last().expect("its end");
        (number(&end["x"]), number(&end["y"]))
    };
    let close = |end: (f64, f64), expected: (f64, f64)| {
        assert!(
            (end.0 - expected.0).abs() < 0.1 && (end.1 - expected.1).abs() < 0.1,
            "{end:?} {expected:?}"
        );
    };
    // From above on the ring, from below on the caption, and from the side on the ring or, at the
    // height of the caption, on its side.
    close(ends_at((x, y - 200.0), (x, y - 41.0)), (x, y - 18.0));
    close(ends_at((x, y + 200.0), (x, lower)), (x, lower));
    close(ends_at((x + 200.0, y), (x + half, y)), (x + 18.0, y));
    close(
        ends_at((x + 200.0, lower - 5.0), (x + half + 9.0, lower - 5.0)),
        (x + half, lower - 5.0),
    );
    // A route that passes over the caption ends on neither of them and turns to the ring.
    close(
        ends_at((x + 200.0, y + 20.0), (x + 60.0, y + 20.0)),
        (x + 17.08, y + 5.69),
    );
}

#[test]
fn flowchart_retry_layout_and_side_exits_all_directions() {
    let (config, globals, light) = make_setup(|_| {});
    let mut section = Section::of(&config);
    section.tone = Tone::Light;

    // Linear flow with a single retry step beside a diamond decision triggers turns::retry_layout.
    for dir in ["TD", "LR", "RL", "BT"] {
        let src = format!(
            "flowchart {dir}\n\
             A[Start] --> B[Validate]\n\
             B --> C{{Valid?}}\n\
             C -->|Yes| D[Finish]\n\
             C -->|No| R[Retry Fix]\n\
             R --> B\n"
        );
        let diagram = parse_flowchart(&src).expect("parse retry flow");
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "retry",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        let svg = flowchart::render(&ctx).expect("render retry flow");
        assert!(svg.contains("Retry") && svg.contains("Fix"));
    }

    // Compact two-branch decision inside a subgraph + beside another subgraph exercises side_exits.
    let compact_src = "\
flowchart TD
    subgraph S1 [Flow]
        A[Start] --> D{Choose}
        D -->|Left| L[Left Branch]
        D -->|Right| R[Right Branch]
        L --> M[Merge]
        R --> M
    end
    subgraph S2 [Other]
        O[Outside]
    end
    M --> O
";
    let diagram = parse_flowchart(compact_src).expect("parse compact decision");
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        id: "side-exit",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    let svg = flowchart::render(&ctx).expect("render compact decision");
    assert!(svg.contains("Choose"));
}

#[test]
fn pipeline_subgraph_self_loop_and_dom_id_normalization() {
    let (config, globals, light) = make_setup(|_| {});
    let section = Section::of(&config);

    // 1. Nested subgraphs with self-loops exercise pipeline::looped_group_sizes.
    let looped_src = "\
flowchart TD
    subgraph Outer [Outer Group]
        subgraph Inner [Inner Group]
            A[Leaf] --> B[Leaf 2]
        end
        Inner --> Inner
    end
    Outer --> Outer
";
    let diagram = parse_flowchart(looped_src).expect("parse looped subgraphs");
    let ctx = Context {
        fonts: None,
        diagram: &diagram,
        id: "loop-svg",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    let svg = flowchart::render(&ctx).expect("render looped subgraphs");
    assert!(svg.starts_with("<svg"));

    // Exercise pipeline::group_sizes + self-loop reservation around groups.
    let mut looped_section = Section::of(&config);
    looped_section.tone = Tone::Light;
    let looped_ctx = Context {
        fonts: None,
        diagram: &diagram,
        id: "loop-svg-groups",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &looped_section,
    };
    let looped_svg = flowchart::render(&looped_ctx).expect("render looped subgraphs");
    assert!(looped_svg.starts_with("<svg"));

    // Direct pipeline::measure -> lay_out_for_render -> paint call.
    let direct_data = LayoutData {
        direction: "LR".to_owned(),
        diagram_type: "flowchart".to_owned(),
        nodes: vec![
            Node {
                id: "N1".to_owned(),
                dom_id: "N1".to_owned(),
                label: "Alpha".to_owned(),
                shape: "squareRect".to_owned(),
                ..Node::default()
            },
            Node {
                id: "N2".to_owned(),
                dom_id: "N2".to_owned(),
                label: "Beta".to_owned(),
                shape: "squareRect".to_owned(),
                ..Node::default()
            },
        ],
        edges: vec![Edge {
            id: "E1".to_owned(),
            start: "N1".to_owned(),
            end: "N2".to_owned(),
            arrow_type_end: "arrow_point".to_owned(),
            ..Edge::default()
        }],
        ..LayoutData::default()
    };
    let unified_cfg = Config::of(&ctx);
    let mut measured = pipeline::measure(direct_data, &unified_cfg).expect("pipeline::measure");
    pipeline::lay_out(&mut measured, &unified_cfg).expect("pipeline::lay_out");
    let painted =
        pipeline::paint(&measured, "direct-paint", &unified_cfg).expect("pipeline::paint");
    assert!(!painted.root.is_empty());

    // 2. DOM ID collisions, entity placeholders, renderer-owned IDs, and fragment link remapping.
    // Subgraph IDs become literal DOM IDs without a `flowchart-` prefix, so they collide directly
    // with renderer-owned IDs (`drop-shadow`, `gradient`, `label-gaps`).
    let id_src = "\
flowchart TD
    accTitle: Accessible Title
    accDescr: Accessible Description
    subgraph drop-shadow [Shadow Collide]
        S1[One]
    end
    subgraph gradient [Grad Collide]
        S2[Two]
    end
    subgraph label-gaps [Gap Collide]
        S3[Three]
    end
    S1 --> S2 --> S3
    A-B[Literal Dash] --> G41[Target]
    click S1 \"#id-svg-drop-shadow\" \"remapped renderer collision\"
    click S2 \"#35;id-svg-gradient\" \"entity hash\"
    click S3 \"  #id-svg-flowchart-A-B-3  \" \"exact match fragment\"
    click A-B \"#id-svg-flowchart-A%2DB-3\" \"percent decoded fragment\"
    click G41 \"#id-svg-label-gaps\" \"remapped gap collision\"
";
    let id_diagram = parse_flowchart(id_src).expect("parse id normalization");
    let (cfg_no_html, globals_no_html, _) = make_setup(|val| {
        if let Some(map) = val.as_object_mut() {
            map.insert("htmlLabels".to_owned(), Value::Bool(false));
        }
    });
    let mut section_no_html = Section::of(&cfg_no_html);
    section_no_html.tone = Tone::Light;

    for svg_id in ["id-svg", "id\twith\r\nws\x08ctrl"] {
        let ctx = Context {
            fonts: None,
            diagram: &id_diagram,
            id: svg_id,
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals_no_html,
            section: &section_no_html,
        };
        let svg = flowchart::render(&ctx).expect("render normalized ids");
        assert!(svg.starts_with("<svg"));
    }

    // Class diagram with entity-encoded IDs (`#45;`), percent-encoded collisions (`G%41` vs
    // `G%2541`), and fragment links exercises every ResolvedDomIds / format_fragment_url_for path.
    let class_id_src = "\
classDiagram
    class `A#45;B`
    class `A-B`
    class `G%41`
    class `G%2541`
    class `GA`
    `A#45;B` --> `A-B`
    `G%41` --> `G%2541`
    `G%2541` --> `GA`
    link `A#45;B` \"#cls-id-classId-A#45;B-0\" \"entity link\"
    link `A-B` \"#35;cls-id-classId-A#45;B-0\" \"entity hash link\"
    link `G%41` \"#cls-id-classId-G%41-2\" \"exact percent match\"
    link `G%2541` \"#cls-id-classId-G%2541-3\" \"double encoded\"
    link `GA` \"#cls-id-classId-A%2DB-1\" \"percent decoded\"
";
    let class_diag = parse_class(class_id_src).expect("parse class id normalization");
    let cls_ctx = Context {
        fonts: None,
        diagram: &class_diag,
        id: "cls-id",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals_no_html,
        section: &section_no_html,
    };
    let cls_svg = ferrigura_render::class::render(&cls_ctx).expect("render class normalized ids");
    assert!(cls_svg.starts_with("<svg"));
}

#[test]
fn ids_with_letters_beyond_ascii_and_tabs_stay_unique_link_targets() {
    let (config, globals, light) = make_setup(|_| {});
    let section = Section::of(&config);
    let theme = ThemeView {
        light: &light,
        dark: None,
    };
    let hrefs = |svg: &str| -> Vec<String> {
        svg.split("href=\"")
            .skip(1)
            .map(|rest| rest[..rest.find('"').expect("the end of the target")].to_owned())
            .collect()
    };

    // Letters of any script are written as they are.
    let diagram =
        parse_flowchart("flowchart TD\n  Größe --> Öl\n  click Größe \"#g-flowchart-Öl-1\"\n")
            .expect("the diagram parses");
    let svg = flowchart::render(&Context {
        fonts: None,
        diagram: &diagram,
        id: "g",
        theme,
        globals: &globals,
        section: &section,
    })
    .expect("renders");
    assert!(svg.contains("id=\"g-flowchart-Größe-0\""), "{svg}");
    assert!(svg.contains("id=\"g-flowchart-Öl-1\""), "{svg}");
    assert_eq!(hrefs(&svg), ["#g-flowchart-Öl-1"]);

    // XML reads a tab in an attribute as a space, so the two names would give one id. The later
    // node takes a suffix, and the link to it follows.
    let diagram = parse_class(
        "classDiagram\n  class `Foo Bar`\n  class `Foo#9;Bar`\n  \
         click `Foo Bar` href \"#g-classId-Foo Bar\"\n  \
         click `Foo#9;Bar` href \"#g-classId-Foo#9;Bar\"\n",
    )
    .expect("the diagram parses");
    let svg = ferrigura_render::class::render(&Context {
        fonts: None,
        diagram: &diagram,
        id: "g",
        theme,
        globals: &globals,
        section: &section,
    })
    .expect("renders");
    assert!(svg.contains("id=\"g-classId-Foo Bar\""), "{svg}");
    assert!(svg.contains("id=\"g-classId-Foo Bar-1\""), "{svg}");
    assert_eq!(
        hrefs(&svg),
        ["#g-classId-Foo Bar", "#g-classId-Foo%20Bar-1"]
    );
}

#[test]
fn unified_path_curves_and_flowchart_curve_styles() {
    let pts1 = [Point::new(0.0, 0.0)];
    let pts2 = [Point::new(0.0, 0.0), Point::new(50.0, 30.0)];
    let pts3 = [
        Point::new(0.0, 0.0),
        Point::new(25.0, 40.0),
        Point::new(80.0, 10.0),
    ];
    let pts5 = [
        Point::new(0.0, 0.0),
        Point::new(20.0, 50.0),
        Point::new(60.0, 10.0),
        Point::new(100.0, 60.0),
        Point::new(140.0, 20.0),
    ];

    let curves = [
        ("linear", Curve::Linear),
        ("basis", Curve::Basis),
        ("cardinal", Curve::Cardinal),
        ("catmullRom", Curve::CatmullRom),
        ("bumpX", Curve::Bump { x: true }),
        ("bumpY", Curve::Bump { x: false }),
        ("monotoneX", Curve::Monotone { y: false }),
        ("monotoneY", Curve::Monotone { y: true }),
        ("natural", Curve::Natural),
        ("step", Curve::Step { t: 0.5 }),
        ("stepBefore", Curve::Step { t: 0.0 }),
        ("stepAfter", Curve::Step { t: 1.0 }),
    ];
    for (name, expected) in curves {
        assert_eq!(Curve::from_name(name), Some(expected));
        assert!(curve_path(expected, &[]).is_none());
        let single = curve_path(expected, &pts1);
        if expected == Curve::Natural {
            assert_eq!(single.as_deref(), Some("M0,0Z"));
        }
        for pts in [&pts2[..], &pts3[..], &pts5[..]] {
            let d = curve_path(expected, pts).expect("curve_path");
            assert!(d.starts_with('M'));
            assert!(path_bounds(&d).is_some());
            assert!(path_length(&d) > 0.0);
        }
    }
    assert_eq!(Curve::from_name("unknown_curve"), None);
    assert!(marker_offset("aggregation").is_some());
    assert!(marker_offset("dependency").is_some());
    assert!(marker_offset("lollipop").is_some());
    assert!(marker_offset("arrow_point").is_some());
    assert!(marker_offset("arrow_barb").is_some());
    assert!(marker_offset("arrow_barb_neo").is_some());
    assert!(marker_offset("none").is_none());
    assert!(marker_offset2("arrow_point").is_some());
    assert!(marker_offset2("arrow_cross").is_some());
    assert!(marker_offset2("none").is_none());

    let diagram = parse_flowchart("flowchart LR\nA --> B --> C\nA --> C\n").expect("parse");
    for curve_name in [
        "natural",
        "bumpX",
        "bumpY",
        "catmullRom",
        "monotoneX",
        "monotoneY",
        "stepBefore",
        "stepAfter",
        "cardinal",
    ] {
        let (config, globals, light) = make_setup(|val| {
            if let Some(fc) = val.get_mut("flowchart").and_then(Value::as_object_mut) {
                fc.insert("curve".to_owned(), Value::String(curve_name.to_owned()));
            }
        });
        let section = Section::of(&config);
        let ctx = Context {
            fonts: None,
            diagram: &diagram,
            id: "curve-svg",
            theme: ThemeView {
                light: &light,
                dark: None,
            },
            globals: &globals,
            section: &section,
        };
        let svg = flowchart::render(&ctx).expect("render curve");
        assert!(svg.starts_with("<svg"));
    }
}

#[test]
fn missing_glyph_output_modes_and_markdown_gfm_constructs() {
    let (config, globals, light) = make_setup(|_| {});
    let section = Section::of(&config);

    // 1. Missing glyphs: CJK + emoji characters not covered by embedded Latin sans font.
    let missing_src = "flowchart LR\nA[Hello 中文 🚀 中文] --> B[World 日本語]\n";
    let missing_diag = parse_flowchart(missing_src).expect("parse missing glyphs");
    let ctx = Context {
        fonts: None,
        diagram: &missing_diag,
        id: "glyphs",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };

    let (svg_off, warn_off) =
        with_glyph_output(false, false, || flowchart::render(&ctx)).expect("glyph output off");
    assert!(svg_off.starts_with("<svg"));
    assert!(warn_off.is_empty());

    let (svg_warn, warnings) =
        with_glyph_output(false, true, || flowchart::render(&ctx)).expect("glyph warn only");
    assert!(svg_warn.starts_with("<svg"));
    assert!(!warnings.is_empty());

    let (svg_embed, warn_embed) =
        with_glyph_output(true, true, || flowchart::render(&ctx)).expect("glyph embed + warn");
    assert!(svg_embed.contains("<style>"));
    assert!(svg_embed.contains("aria-label="));
    assert_eq!(warn_embed.len(), warnings.len());

    let bad = with_glyph_output(true, false, || {
        let _ = flowchart::render(&ctx)?;
        Ok("<not-svg>".to_owned())
    });
    assert!(bad.is_err());

    // 2. Rich GFM Markdown labels exercising marked.rs block & inline rules via both
    // `markdown_to_lines` (full GFM including code spans, tables, blockquotes, lists, reflinks,
    // depth limits) and end-to-end flowchart rendering.
    let basic_lines = markdown_to_lines("**bold** and *em* and ***both***");
    assert!(
        basic_lines
            .iter()
            .flatten()
            .any(|w| w.content == "bold" && w.kind == MarkdownWordType::Strong)
    );
    assert!(
        basic_lines
            .iter()
            .flatten()
            .any(|w| w.content == "em" && w.kind == MarkdownWordType::Em)
    );
    let inline_lines = markdown_to_lines(
        "_u_ __uu__ ~~del~~ `code` [lnk](https://example.com \"t\") \
         ![img](a.png) <https://example.org> https://bare.example.com \\*esc\\* \\🚀 \
         <a href=\"x\">https://inside-a.example.com</a> <span>hi</span> 🚀_em_  \nnext",
    );
    assert!(!inline_lines.is_empty());

    for sample in [
        "[ref]: https://example.com 'Title'\n\nSee [click][ref] and [ref] and [missing] and **bold [ref]**",
        "para before def\n[ref2]: https://example.com\nmore",
        "> outer quote\n> > nested quote\n> lazy continuation\n> - quoted list\n>   continuation\n> heading\n> ---",
        "- [x] task one\n- [ ] task two\n  nested text\n\n    indented code\n- item three\n  ```\n  fenced\n  ```\n- item four\n  # heading\n- item five\n  ---\n1. ordered\n2. second",
        "| Col A | Col B |\n| :--- | ---: |\n| **1** | *2* |\n| 3 | 4 |\n\n| Bad | Table |\n| --- |",
        "Setext Title\n===\n\n# ATX Heading\n\n---\n\n    indented block\n\n```rust\nfn main() {}\n```\n\nline one  \nline two",
        &format!("{}deep", "> ".repeat(70)),
        &format!("{}deep{}", "*".repeat(70), "*".repeat(70)),
    ] {
        let lines = markdown_to_lines(sample);
        assert!(!lines.is_empty());
    }

    // End-to-end flowchart rendering with inline GFM markdown labels.
    let md_src = r#"flowchart TD
    M1["`**bold** *em* ***both*** _u_ __uu__ ~~del~~ [lnk](https://example.com) ![img](a.png) <https://example.org> https://bare.example.com \*esc\* <a href='x'>hi</a> 🚀_em_`"]
    M2["`Plain **strong** and *italic*<br/>Second line`"]
    M1 --> M2
"#;
    let md_diag = parse_flowchart(md_src).expect("parse markdown flowchart");
    let md_ctx = Context {
        fonts: None,
        diagram: &md_diag,
        id: "md-svg",
        theme: ThemeView {
            light: &light,
            dark: None,
        },
        globals: &globals,
        section: &section,
    };
    let md_svg = flowchart::render(&md_ctx).expect("render markdown flowchart");
    assert!(md_svg.starts_with("<svg"));
}
