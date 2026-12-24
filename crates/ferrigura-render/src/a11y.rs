//! Accessibility of the SVG: the role, the accessible title and the description, as Mermaid's
//! `accessibility.ts` writes them. The title and the description are the first children of the root
//! element, the title first, and the root refers to them by id.

use ferrigura_syntax::has_entity_placeholders;

use crate::svg::escape_into;

/// The role of every diagram's SVG: `graphics-document` per the SVG standard, and `document` for the
/// browsers that only know ARIA 1.0.
pub const SVG_ROLE: &str = "graphics-document document";

/// The id of the title element of a diagram with the given base id.
#[must_use]
pub fn title_id(base_id: &str) -> String {
    let mut out = String::with_capacity("chart-title-".len() + base_id.len());
    out.push_str("chart-title-");
    out.push_str(base_id);
    out
}

/// The id of the description element of a diagram with the given base id.
#[must_use]
pub fn description_id(base_id: &str) -> String {
    let mut out = String::with_capacity("chart-desc-".len() + base_id.len());
    out.push_str("chart-desc-");
    out.push_str(base_id);
    out
}

/// Appends [`root_attributes`] directly into `out` without intermediate allocations.
pub(crate) fn push_root_attributes_into(
    out: &mut String,
    base_id: &str,
    diagram_type: &str,
    title: &str,
    description: &str,
) {
    out.push_str(" role=\"");
    out.push_str(SVG_ROLE);
    out.push('"');
    if !diagram_type.is_empty() {
        out.push_str(" aria-roledescription=\"");
        escape_into(out, diagram_type);
        out.push('"');
    }
    if !description.is_empty() {
        out.push_str(" aria-describedby=\"chart-desc-");
        escape_into(out, base_id);
        out.push('"');
    }
    if !title.is_empty() {
        out.push_str(" aria-labelledby=\"chart-title-");
        escape_into(out, base_id);
        out.push('"');
    }
}

/// The attributes of the root `<svg>` element for the role and the names: `role`, the diagram type
/// as `aria-roledescription` (not when it is empty), and `aria-labelledby` and `aria-describedby` for
/// the title and the description when they are not empty. Each attribute is written with a leading
/// space, so the result can be placed after the other attributes.
#[must_use]
pub fn root_attributes(
    base_id: &str,
    diagram_type: &str,
    title: &str,
    description: &str,
) -> String {
    let mut out = String::with_capacity(
        64 + diagram_type.len()
            + if title.is_empty() {
                0
            } else {
                32 + base_id.len()
            }
            + if description.is_empty() {
                0
            } else {
                32 + base_id.len()
            },
    );
    push_root_attributes_into(&mut out, base_id, diagram_type, title, description);
    out
}

/// The `<title>` and `<desc>` children of the root element without decoding Mermaid entity
/// placeholders, for renderers (such as sequence diagrams) that decode entities once across the
/// complete SVG output.
#[must_use]
pub(crate) fn children_raw(base_id: &str, title: &str, description: &str) -> String {
    if title.is_empty() && description.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(
        (if title.is_empty() {
            0
        } else {
            34 + base_id.len() + title.len()
        }) + (if description.is_empty() {
            0
        } else {
            32 + base_id.len() + description.len()
        }),
    );
    if !title.is_empty() {
        out.push_str("<title id=\"chart-title-");
        escape_into(&mut out, base_id);
        out.push_str("\">");
        escape_into(&mut out, title);
        out.push_str("</title>");
    }
    if !description.is_empty() {
        out.push_str("<desc id=\"chart-desc-");
        escape_into(&mut out, base_id);
        out.push_str("\">");
        escape_into(&mut out, description);
        out.push_str("</desc>");
    }
    out
}

/// Appends [`children`] directly into `out` without intermediate allocations.
pub(crate) fn push_children_into(out: &mut String, base_id: &str, title: &str, description: &str) {
    if !title.is_empty() {
        out.push_str("<title id=\"chart-title-");
        escape_into(out, base_id);
        out.push_str("\">");
        if has_entity_placeholders(title) {
            let resolved = crate::common::shown_text(title);
            escape_into(out, &resolved);
        } else {
            escape_into(out, title);
        }
        out.push_str("</title>");
    }
    if !description.is_empty() {
        out.push_str("<desc id=\"chart-desc-");
        escape_into(out, base_id);
        out.push_str("\">");
        if has_entity_placeholders(description) {
            let resolved = crate::common::shown_text(description);
            escape_into(out, &resolved);
        } else {
            escape_into(out, description);
        }
        out.push_str("</desc>");
    }
}

/// The `<title>` and `<desc>` children of the root element, the title first, for the texts that are
/// not empty.
#[must_use]
pub fn children(base_id: &str, title: &str, description: &str) -> String {
    if title.is_empty() && description.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(
        (if title.is_empty() {
            0
        } else {
            34 + base_id.len() + title.len()
        }) + (if description.is_empty() {
            0
        } else {
            32 + base_id.len() + description.len()
        }),
    );
    push_children_into(&mut out, base_id, title, description);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // The cases of `packages/mermaid/src/accessibility.spec.ts`, under the same names.

    #[test]
    fn should_set_svg_element_role_to_graphics_document_document() {
        assert!(
            root_attributes("id", "flowchart", "", "")
                .contains("role=\"graphics-document document\"")
        );
    }

    #[test]
    fn should_set_aria_roledescription_to_the_diagram_type() {
        assert!(
            root_attributes("id", "flowchart", "", "")
                .contains("aria-roledescription=\"flowchart\"")
        );
    }

    #[test]
    fn should_not_set_aria_roledescription_if_the_diagram_type_is_empty() {
        assert!(!root_attributes("id", "", "", "").contains("aria-roledescription"));
    }

    #[test]
    fn should_set_aria_labelledby_to_the_title_id_inserted_as_a_child() {
        let attributes = root_attributes("theBaseId", "pie", "a11y title", "a11y description");
        assert!(attributes.contains("aria-labelledby=\"chart-title-theBaseId\""));
    }

    #[test]
    fn should_set_aria_describedby_to_the_description_id_inserted_as_a_child() {
        let attributes = root_attributes("theBaseId", "pie", "a11y title", "a11y description");
        assert!(attributes.contains("aria-describedby=\"chart-desc-theBaseId\""));
    }

    #[test]
    fn should_insert_title_tag_as_the_first_child_with_the_text_set_to_the_acc_title_given() {
        let children = children("theBaseId", "a11y title", "a11y description");
        assert!(children.starts_with("<title id=\"chart-title-theBaseId\">a11y title</title>"));
    }

    #[test]
    fn should_insert_desc_tag_as_the_2nd_child_with_the_text_set_to_acc_description_given() {
        let children = children("theBaseId", "a11y title", "a11y description");
        assert!(children.contains("<desc id=\"chart-desc-theBaseId\">a11y description</desc>"));
        assert!(
            children.find("<title").unwrap_or(usize::MAX) < children.find("<desc").unwrap_or(0)
        );
    }

    #[test]
    fn without_a_description_should_not_set_aria_describedby() {
        let attributes = root_attributes("theBaseId", "pie", "a11y title", "");
        assert!(!attributes.contains("aria-describedby"));
        assert!(attributes.contains("aria-labelledby=\"chart-title-theBaseId\""));
    }

    #[test]
    fn without_a_description_should_not_insert_desc_tag() {
        let children = children("theBaseId", "a11y title", "");
        assert!(children.contains("<title"));
        assert!(!children.contains("<desc"));
    }

    #[test]
    fn without_a_title_should_not_set_aria_labelledby() {
        let attributes = root_attributes("theBaseId", "pie", "", "a11y description");
        assert!(!attributes.contains("aria-labelledby"));
        assert!(attributes.contains("aria-describedby=\"chart-desc-theBaseId\""));
    }

    #[test]
    fn without_a_title_should_not_insert_title_tag() {
        let children = children("theBaseId", "", "a11y description");
        assert!(!children.contains("<title"));
        assert!(children.contains("<desc id=\"chart-desc-theBaseId\">a11y description</desc>"));
    }

    #[test]
    fn the_texts_are_escaped() {
        let children = children("id", "a < b", "x & y");
        assert!(children.contains("a &lt; b"));
        assert!(children.contains("x &amp; y"));
    }

    #[test]
    fn the_base_id_is_escaped_in_attributes_and_children() {
        let id = "a\"&<b>";
        let attrs = root_attributes(id, "pie", "Title", "Desc");
        assert!(attrs.contains("aria-labelledby=\"chart-title-a&quot;&amp;&lt;b&gt;\""));
        assert!(attrs.contains("aria-describedby=\"chart-desc-a&quot;&amp;&lt;b&gt;\""));
        for kids in [
            children(id, "Title", "Desc"),
            children_raw(id, "Title", "Desc"),
        ] {
            assert!(kids.contains("<title id=\"chart-title-a&quot;&amp;&lt;b&gt;\">Title</title>"));
            assert!(kids.contains("<desc id=\"chart-desc-a&quot;&amp;&lt;b&gt;\">Desc</desc>"));
        }
    }
}
