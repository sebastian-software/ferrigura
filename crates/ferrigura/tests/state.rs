//! State diagrams through the public entry point: the root element, the markers of the look and the
//! title, as `stateRenderer-v3-unified.ts` writes them.

use ferrigura::render;
use ferrigura_model::value::Value;

/// The root element's start tag, up to its closing `>`.
fn root_tag(svg: &str) -> &str {
    let end = svg.find('>').expect("the root element closes");
    &svg[..end]
}

#[test]
fn a_state_diagram_is_a_statediagram_root_with_its_barb_markers() {
    let svg = render(
        "stateDiagram-v2\n  [*] --> A\n  A --> B\n",
        &Value::empty_object(),
    )
    .expect("renders");
    let root = root_tag(&svg);
    assert!(root.contains("class=\"statediagram\""), "{root}");
    assert!(
        root.contains("aria-roledescription=\"stateDiagram\""),
        "{root}"
    );
    // The neo look is the default: the margin variant is the one the edges point at.
    assert!(svg.contains("_stateDiagram-barbEnd-margin\""), "{svg}");
    assert!(svg.contains("marker-end=\"url(#"), "{svg}");
    assert!(svg.contains("_stateDiagram-barbEnd-margin)\""), "{svg}");
}

#[test]
fn a_classic_state_diagram_points_its_edges_at_the_plain_barb() {
    let site = Value::from(serde_json::json!({ "look": "classic" }));
    let svg = render("stateDiagram\n  A --> B\n", &site).expect("renders");
    assert!(svg.contains("_stateDiagram-barbEnd\""), "{svg}");
    assert!(svg.contains("_stateDiagram-barbEnd)\""), "{svg}");
    assert!(!svg.contains("_stateDiagram-barbEnd-margin\""), "{svg}");
}

#[test]
fn diagram_text_cannot_change_the_look() {
    // Mermaid 13 ignores `look` in diagram text; only the site sets it.
    let text = "%%{init: {\"look\":\"classic\"}}%%\nstateDiagram\n  A --> B\n";
    let svg = render(text, &Value::empty_object()).expect("renders");
    assert!(svg.contains("_stateDiagram-barbEnd-margin)\""), "{svg}");
}

#[test]
fn a_state_diagram_title_is_written_at_the_title_margin() {
    let text = "---\ntitle: Machine\n---\nstateDiagram-v2\n  A --> B\n";
    let svg = render(text, &Value::empty_object()).expect("renders");
    assert!(svg.contains("class=\"statediagramTitleText\""), "{svg}");
    assert!(svg.contains(">Machine</text>"), "{svg}");
}

/// The `<g>` of the node whose id ends with `suffix`, up to the next node.
fn node<'a>(svg: &'a str, suffix: &str) -> &'a str {
    let start = svg
        .find(&format!("{suffix}\" data-look"))
        .expect("the node is drawn");
    let rest = &svg[start..];
    let end = rest[1..]
        .find("<g class=\"node")
        .map_or(rest.len(), |end| end + 1);
    &rest[..end]
}

#[test]
fn state_notes_choices_and_end_states_carry_their_styling() {
    let text = "stateDiagram-v2
  state paid <<choice>>
  [*] --> Cart
  Cart --> paid
  paid --> [*]
  note right of Cart: Text
";
    let svg = render(text, &Value::empty_object()).expect("renders");
    let note = node(&svg, "Cart----note-3");
    assert!(note.contains("var(--noteBkgColor)"), "{note}");
    assert!(note.contains("var(--noteBorderColor)"), "{note}");
    let choice = node(&svg, "state-paid-2");
    assert!(choice.contains("data-role=\"decision\""), "{choice}");
    let end = node(&svg, "root_end-2");
    assert!(end.contains("data-role=\"terminal\""), "{end}");
}

#[test]
fn the_nested_text_rule_of_a_state_note_is_written_flat() {
    let svg = render("stateDiagram-v2\n  A --> B\n", &Value::empty_object()).expect("renders");
    assert!(svg.contains(" .state-note text{"), "{svg}");
}

#[test]
fn state_click_urls_are_sanitized_under_default_security_level() {
    for unsafe_url in [
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "javascript&colon;alert(1)",
        "%6aavascript:alert(1)",
        "java\tscript:alert(1)",
        "java\\tscript:alert(1)",
    ] {
        let href_input = format!("stateDiagram-v2\n  s1\n  click s1 href \"{unsafe_url}\"\n");
        let href_svg = render(&href_input, &Value::empty_object()).expect("renders");
        assert!(
            href_svg.contains("xlink:href=\"about:blank\""),
            "href url={unsafe_url:?}: {href_svg}"
        );
        assert!(
            !href_svg.contains("javascript:") && !href_svg.contains("vbscript:"),
            "href url={unsafe_url:?}: {href_svg}"
        );

        let tooltip_input =
            format!("stateDiagram-v2\n  s1\n  click s1 \"{unsafe_url}\" \"Open\"\n");
        let tooltip_svg = render(&tooltip_input, &Value::empty_object()).expect("renders");
        assert!(
            tooltip_svg.contains("xlink:href=\"about:blank\""),
            "tooltip url={unsafe_url:?}: {tooltip_svg}"
        );
    }

    let valid = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"https://google.com\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        valid.contains("xlink:href=\"https://google.com\""),
        "{valid}"
    );

    let encoded = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"https://example.com/A%23B\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        encoded.contains("xlink:href=\"https://example.com/A%23B\""),
        "{encoded}"
    );

    let relative_colon = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"data/chart.svg?time=12:30\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        relative_colon.contains("xlink:href=\"data/chart.svg?time=12:30\""),
        "{relative_colon}"
    );

    for unsupported in [
        "notes://do-your-thing/id",
        "javascript%25253Aalert(1)",
        "data%3Afoo%FF",
        "notes#58;meeting",
        "javascript#58;alert(1)",
    ] {
        let unsupported_scheme = render(
            &format!("stateDiagram-v2\n  s1\n  click s1 href \"{unsupported}\"\n"),
            &Value::empty_object(),
        )
        .expect("renders");
        assert!(
            unsupported_scheme.contains("xlink:href=\"about:blank\""),
            "url={unsupported:?}: {unsupported_scheme}"
        );
    }

    let entity_https = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"https#58;//example.org/\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        entity_https.contains("xlink:href=\"https://example.org/\""),
        "{entity_https}"
    );

    let named_colon_https = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"https&colon;//example.org\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        named_colon_https.contains("xlink:href=\"https&amp;colon;//example.org\""),
        "{named_colon_https}"
    );

    // Placeholders are resolved only once at the SVG sink, not re-interpreted by a second pass.
    let single_pass = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"/docs/#64258;°copy;\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        single_pass.contains("xlink:href=\"/docs/ﬂ°copy;\""),
        "{single_pass}"
    );
    assert!(
        !single_pass.contains("xlink:href=\"/docs/©\""),
        "{single_pass}"
    );

    // HTML attribute-value entity rules keep legacy prefixes like `&not` literal when followed by
    // ASCII alphanumerics.
    let attr_entity = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"/docs/#notebook_1;\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    assert!(
        attr_entity.contains("xlink:href=\"/docs/&amp;notebook_1;\""),
        "{attr_entity}"
    );
    assert!(!attr_entity.contains("¬ebook_1;"), "{attr_entity}");

    // Decoded tab/newline/CR characters in URLs are serialized as numeric XML references so XML
    // attribute normalization preserves them rather than turning them into spaces.
    let tab_svg = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"https://example.org/a#9;b\"\n",
        &Value::empty_object(),
    )
    .expect("renders");
    let tab_doc = roxmltree::Document::parse(&tab_svg).expect("well-formed SVG XML");
    let anchor = tab_doc
        .descendants()
        .find(|n| n.has_tag_name("a"))
        .expect("anchor");
    let href = anchor
        .attribute(("http://www.w3.org/1999/xlink", "href"))
        .expect("xlink:href");
    assert_eq!(href, "https://example.org/a\tb");

    // Encoded delimiters revealed during sink decoding stop decoding before the query or fragment.
    for encoded_rel in [
        "item%3Fq=A%2525252525252525252541",
        "item%3Fq=A%2525252525252525252541#123",
        "item%23section%2525252525252525252541",
        "item%23section%2525252525252525252541#123",
        "rate%25x%23123%2525252525252525252541",
        "rate%25%23123%2525252525252525252541",
        "foo%2525252525252523123%2525252525252525252541",
    ] {
        let rendered = render(
            &format!("stateDiagram-v2\n  s1\n  click s1 href \"{encoded_rel}\"\n"),
            &Value::empty_object(),
        )
        .expect("renders");
        assert!(
            rendered.contains(&format!("xlink:href=\"{encoded_rel}\"")),
            "url={encoded_rel:?}: {rendered}"
        );
    }

    for (raw, escaped) in [
        (
            "cid:asset%2525252525252525252541@example.com",
            "cid:asset%2525252525252525252541@example.com",
        ),
        (
            "cid&colon;asset%2525252525252525252541@example.org",
            "cid&amp;colon;asset%2525252525252525252541@example.org",
        ),
    ] {
        let opaque_cid = render(
            &format!("stateDiagram-v2\n  s1\n  click s1 href \"{raw}\"\n"),
            &Value::empty_object(),
        )
        .expect("renders");
        assert!(
            opaque_cid.contains(&format!("xlink:href=\"{escaped}\"")),
            "raw={raw:?}: {opaque_cid}"
        );
    }

    for (raw, escaped) in [
        ("R&#section:1", "R&amp;#section:1"),
        (
            "R&D#A%2525252525252525252541",
            "R&amp;D#A%2525252525252525252541",
        ),
        (
            "my%20notes#A%2525252525252525252541",
            "my%20notes#A%2525252525252525252541",
        ),
        ("%20", "%20"),
    ] {
        let fragment = render(
            &format!("stateDiagram-v2\n  s1\n  click s1 href \"{raw}\"\n"),
            &Value::empty_object(),
        )
        .expect("renders");
        assert!(
            fragment.contains(&format!("xlink:href=\"{escaped}\"")),
            "raw={raw:?}: {fragment}"
        );
    }

    let loose_cfg = Value::from(serde_json::json!({ "securityLevel": "loose" }));
    let loose = render(
        "stateDiagram-v2\n  s1\n  click s1 href \"javascript:alert(1)\"\n",
        &loose_cfg,
    )
    .expect("renders");
    assert!(
        loose.contains("xlink:href=\"javascript:alert(1)\""),
        "{loose}"
    );

    // An empty state link still declares xmlns:xlink whenever an anchor is emitted.
    for config in [Value::empty_object(), loose_cfg] {
        let empty =
            render("stateDiagram-v2\n  s1\n  click s1 href \"\"\n", &config).expect("renders");
        assert!(empty.contains("xmlns:xlink="), "{empty}");
        roxmltree::Document::parse(&empty).expect("well-formed SVG XML");
    }

    // Leading/trailing URL whitespace in state click links still remaps to resolved node IDs.
    let ws_fragment = ferrigura::Renderer::new(&Value::empty_object())
        .render_with(
            "stateDiagram-v2\n  state \"A\" as A#37;41\n  click A#37;41 href \" #graph-state-A#37;41-0\"\n",
            &ferrigura::RenderOptions {
                id: Some("graph".to_owned()),
                ..ferrigura::RenderOptions::default()
            },
        )
        .expect("renders");
    let ws_doc = roxmltree::Document::parse(&ws_fragment).expect("well-formed SVG XML");
    assert!(
        ws_doc
            .descendants()
            .any(|n| n.attribute("id") == Some("graph-state-A%41-0")),
        "{ws_fragment}"
    );
    let ws_href = ws_doc
        .descendants()
        .find_map(|n| n.attribute(("http://www.w3.org/1999/xlink", "href")))
        .expect("xlink:href");
    assert_eq!(ws_href, "#graph-state-A%2541-0");
}

/// The `translate(…)` of the first group title in an SVG.
fn group_title_place(svg: &str) -> &str {
    let start = svg
        .find("class=\"cluster-label\" transform=\"")
        .expect("a group title");
    let start = start + "class=\"cluster-label\" transform=\"".len();
    let end = svg[start..].find('"').expect("the transform closes") + start;
    &svg[start..end]
}

#[test]
fn a_state_diagram_keeps_group_titles_on_the_top_border() {
    let text = "stateDiagram-v2\n  state Active {\n    Idle --> Busy\n  }\n";
    let default = render(text, &Value::empty_object()).expect("renders");
    // Bottom positions are not offered to state diagrams, from either key.
    let bottom = render(
        text,
        &Value::from(serde_json::json!({
            "groupTitlePosition": "bottom-right",
            "state": { "groupTitlePosition": "bottom-center" }
        })),
    )
    .expect("renders");
    assert_eq!(group_title_place(&bottom), group_title_place(&default));
    // A top position is.
    let right = render(
        text,
        &Value::from(serde_json::json!({ "state": { "groupTitlePosition": "top-right" } })),
    )
    .expect("renders");
    assert_ne!(group_title_place(&right), group_title_place(&default));
}
