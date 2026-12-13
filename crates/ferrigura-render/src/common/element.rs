//! An SVG element written the way the reference's d3 calls write it.
//!
//! Mermaid sets attributes with d3's `attr` and `style`: a name that is set again keeps the place it
//! had and takes the new value. Attribute order does not change the geometry, but the shared helpers
//! keep it, so the markup reads as the reference's does and the tests can compare it.

use std::borrow::Cow;

use crate::svg::{escape_into, escape_url_attr_into};

/// What an element holds between its tags.
#[derive(Debug, Clone, PartialEq)]
enum Content {
    /// Nothing: the element is written with `/>`.
    Empty,
    /// Text, escaped on output.
    Text(String),
    /// Sequence label, whose entity placeholders are decoded in the final SVG pass.
    SequenceLabel(String, crate::fonts::FontFace),
    /// Text the caller has escaped already, written as it is (a `<style>` element).
    Raw(String),
}

/// An SVG element: its tag, its attributes in the order they were set, its text and its children.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    tag: &'static str,
    attributes: Vec<(Cow<'static, str>, String)>,
    content: Content,
    children: Vec<Element>,
}

impl Element {
    /// A new element with no attributes, text or children.
    #[must_use]
    pub fn new(tag: &'static str) -> Self {
        Self {
            tag,
            attributes: Vec::new(),
            content: Content::Empty,
            children: Vec::new(),
        }
    }

    /// Sets an attribute, as a builder: see [`Element::set`].
    #[must_use]
    pub fn with(mut self, name: impl Into<Cow<'static, str>>, value: impl Into<String>) -> Self {
        self.set(name, value);
        self
    }

    /// Sets an attribute. A name that is already set keeps its place and takes the new value.
    pub fn set(&mut self, name: impl Into<Cow<'static, str>>, value: impl Into<String>) {
        let name = name.into();
        let value = value.into();
        match self
            .attributes
            .iter_mut()
            .find(|(key, _)| key.as_ref() == name.as_ref())
        {
            Some(entry) => entry.1 = value,
            None => self.attributes.push((name, value)),
        }
    }

    /// Removes an attribute, as d3 does when it is given `undefined`.
    pub fn remove(&mut self, name: &str) {
        self.attributes.retain(|(key, _)| key.as_ref() != name);
    }

    /// The value of an attribute, if it is set.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.as_ref() == name)
            .map(|(_, value)| value.as_str())
    }

    /// Sets the text of the element, escaped on output.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.content = Content::Text(text.into());
        self
    }

    pub(crate) fn sequence_label(
        mut self,
        text: &str,
        face: Option<&crate::fonts::FontFace>,
    ) -> Self {
        self.content = match face {
            Some(face) => Content::SequenceLabel(text.to_owned(), face.clone()),
            None => Content::Text(text.to_owned()),
        };
        self
    }

    /// Sets text that is written as it is. The caller escapes it for XML, as a `<style>` element
    /// takes its rules.
    #[must_use]
    pub fn raw_text(mut self, text: impl Into<String>) -> Self {
        self.content = Content::Raw(text.into());
        self
    }

    /// Appends a child element.
    #[must_use]
    pub fn child(mut self, child: Element) -> Self {
        self.children.push(child);
        self
    }

    /// The children of the element, in order.
    #[must_use]
    pub fn children(&self) -> &[Element] {
        &self.children
    }

    /// Appends a child to an element that is already built, as d3's `append` does to a selection.
    pub fn push_child(&mut self, child: Element) {
        self.children.push(child);
    }

    /// Appends the text of this element and of the elements below it, in document order, to `out`.
    /// Used to collect the characters a diagram draws, to embed the fonts it needs.
    pub fn collect_text(&self, out: &mut String) {
        match &self.content {
            Content::Empty | Content::Raw(_) => {}
            Content::Text(text) | Content::SequenceLabel(text, _) => out.push_str(text),
        }
        for child in &self.children {
            child.collect_text(out);
        }
    }

    /// Whether this element or one below it has an `xlink:` attribute, so that the root declares
    /// the prefix. Raw text is not read.
    #[must_use]
    pub fn uses_xlink(&self) -> bool {
        self.attributes
            .iter()
            .any(|(name, _)| name.starts_with("xlink:"))
            || self.children.iter().any(Element::uses_xlink)
    }

    /// Visits this element and every element below it, parents first. Used to set an attribute on
    /// an element that was built earlier, as the reference's `select('#id').attr(...)` does.
    pub fn visit_mut(&mut self, visit: &mut dyn FnMut(&mut Element)) {
        visit(self);
        for child in &mut self.children {
            child.visit_mut(visit);
        }
    }

    /// The markup of the element: the attributes in order, then the text and the children. An
    /// element with neither text nor children is written with `/>`.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.render_into(&mut out);
        out
    }

    /// Appends the markup of the element, as [`Element::render`] writes it, to `out`.
    pub fn render_into(&self, out: &mut String) {
        out.push('<');
        out.push_str(self.tag);
        for (name, value) in &self.attributes {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            if matches!(name.as_ref(), "xlink:href" | "href") {
                escape_url_attr_into(out, value);
            } else {
                escape_into(out, value);
            }
            out.push('"');
        }
        if matches!(self.content, Content::Empty) && self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        match &self.content {
            Content::Empty => {}
            Content::Text(text) => escape_into(out, text),
            Content::SequenceLabel(text, face) => {
                let xml = crate::svg::entity_markup(text);
                let plain = ferrigura_syntax::sanitize::decode_references(&xml);
                out.push_str(&crate::missing_glyphs::label_markup(&plain, face, || {
                    crate::svg::escape(text)
                }));
            }
            Content::Raw(text) => out.push_str(text),
        }
        for child in &self.children {
            child.render_into(out);
        }
        out.push_str("</");
        out.push_str(self.tag);
        out.push('>');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_set_again_keeps_its_place() {
        let element = Element::new("rect")
            .with("x", "1")
            .with("fill", "red")
            .with("x", "2")
            .with("y", "3");
        assert_eq!(element.render(), "<rect x=\"2\" fill=\"red\" y=\"3\"/>");
    }

    #[test]
    fn static_keys_stay_borrowed_and_dynamic_keys_work() {
        let dynamic = format!("data-{}", "id");
        let element = Element::new("rect")
            .with("x", "1")
            .with(dynamic, "abc")
            .with("x".to_owned(), "2");
        assert!(matches!(element.attributes[0].0, Cow::Borrowed("x")));
        assert!(matches!(element.attributes[1].0, Cow::Owned(_)));
        assert_eq!(element.get("x"), Some("2"));
        assert_eq!(element.get("data-id"), Some("abc"));
        assert_eq!(element.render(), "<rect x=\"2\" data-id=\"abc\"/>");
    }

    #[test]
    fn a_removed_attribute_is_not_written() {
        let mut element = Element::new("rect").with("fill", "red").with("x", "1");
        element.remove("fill");
        assert_eq!(element.render(), "<rect x=\"1\"/>");
    }

    #[test]
    fn text_is_escaped_and_raw_text_is_not() {
        let text = Element::new("text").text("a<b & c");
        assert_eq!(text.render(), "<text>a&lt;b &amp; c</text>");
        let style = Element::new("style").raw_text("a>b{}");
        assert_eq!(style.render(), "<style>a>b{}</style>");
    }

    #[test]
    fn children_follow_the_text() {
        let group = Element::new("g").child(Element::new("rect").with("x", "1"));
        assert_eq!(group.render(), "<g><rect x=\"1\"/></g>");
    }
}
