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

/// An attribute value stored without heap allocation for short strings, static strings,
/// and numeric values.
#[derive(Debug, Clone)]
pub struct AttrValue(AttrValueInner);

#[derive(Debug, Clone)]
enum AttrValueInner {
    /// A static string literal.
    Static(&'static str),
    /// A short ASCII-only value (such as a formatted number) stored inline; needs no XML escaping.
    InlineSafe { len: u8, bytes: [u8; 22] },
    /// A short UTF-8 string stored inline; escaped on output.
    Inline { len: u8, bytes: [u8; 22] },
    /// A dynamically allocated string.
    Owned(String),
}

impl AttrValue {
    #[inline]
    fn from_number(value: f64) -> Self {
        ferrigura_model::value::with_number_text(value, |text| {
            let src = text.as_bytes();
            if src.len() <= 22 {
                let mut bytes = [0u8; 22];
                bytes[..src.len()].copy_from_slice(src);
                Self(AttrValueInner::InlineSafe {
                    len: src.len() as u8,
                    bytes,
                })
            } else {
                Self(AttrValueInner::Owned(text.to_owned()))
            }
        })
    }

    /// The string value of this attribute.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            AttrValueInner::Static(s) => s,
            AttrValueInner::InlineSafe { len, bytes } | AttrValueInner::Inline { len, bytes } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or("")
            }
            AttrValueInner::Owned(s) => s.as_str(),
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match &self.0 {
            AttrValueInner::Static(s) => s.len(),
            AttrValueInner::InlineSafe { len, .. } | AttrValueInner::Inline { len, .. } => {
                usize::from(*len)
            }
            AttrValueInner::Owned(s) => s.len(),
        }
    }
}

impl PartialEq for AttrValue {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for AttrValue {}

impl From<&str> for AttrValue {
    #[inline]
    fn from(value: &str) -> Self {
        let src = value.as_bytes();
        if src.len() <= 22 {
            let mut bytes = [0u8; 22];
            bytes[..src.len()].copy_from_slice(src);
            Self(AttrValueInner::Inline {
                len: src.len() as u8,
                bytes,
            })
        } else {
            Self(AttrValueInner::Owned(value.to_owned()))
        }
    }
}

impl From<String> for AttrValue {
    #[inline]
    fn from(value: String) -> Self {
        Self(AttrValueInner::Owned(value))
    }
}

impl From<&String> for AttrValue {
    #[inline]
    fn from(value: &String) -> Self {
        Self::from(value.as_str())
    }
}

impl From<Cow<'static, str>> for AttrValue {
    #[inline]
    fn from(value: Cow<'static, str>) -> Self {
        match value {
            Cow::Borrowed(s) => Self(AttrValueInner::Static(s)),
            Cow::Owned(s) => Self(AttrValueInner::Owned(s)),
        }
    }
}

/// An SVG element: its tag, its attributes in the order they were set, its text and its children.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    tag: &'static str,
    attributes: Vec<(Cow<'static, str>, AttrValue)>,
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
    pub fn with(mut self, name: impl Into<Cow<'static, str>>, value: impl Into<AttrValue>) -> Self {
        self.set(name, value);
        self
    }

    /// Sets a numeric attribute without heap allocation, as a builder: see [`Element::set_num`].
    #[must_use]
    pub fn with_num(mut self, name: impl Into<Cow<'static, str>>, value: f64) -> Self {
        self.set_num(name, value);
        self
    }

    /// Sets an attribute. A name that is already set keeps its place and takes the new value.
    pub fn set(&mut self, name: impl Into<Cow<'static, str>>, value: impl Into<AttrValue>) {
        self.set_attr(name.into(), value.into());
    }

    /// Sets a numeric attribute formatted with JavaScript number text, stored inline without
    /// allocating a `String`.
    pub fn set_num(&mut self, name: impl Into<Cow<'static, str>>, value: f64) {
        self.set_attr(name.into(), AttrValue::from_number(value));
    }

    fn set_attr(&mut self, name: Cow<'static, str>, value: AttrValue) {
        if self.attributes.is_empty() {
            // Most SVG elements carry 4-8 attributes; reserving 8 avoids a 4 -> 8 reallocation.
            self.attributes.reserve(8);
            self.attributes.push((name, value));
            return;
        }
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

    /// The first child of the element, to change after it was placed.
    pub(crate) fn first_child_mut(&mut self) -> Option<&mut Element> {
        self.children.first_mut()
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

    /// Lower bound on serialized byte length to pre-size the output buffer once.
    fn estimated_len(&self) -> usize {
        let mut len = self.tag.len() * 2 + 5;
        for (name, value) in &self.attributes {
            len += name.len() + value.len() + 4;
        }
        len += match &self.content {
            Content::Empty => 0,
            Content::Text(s) | Content::Raw(s) | Content::SequenceLabel(s, _) => s.len(),
        };
        for child in &self.children {
            len += child.estimated_len();
        }
        len
    }

    /// The markup of the element: the attributes in order, then the text and the children. An
    /// element with neither text nor children is written with `/>`.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(self.estimated_len());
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
            match &value.0 {
                AttrValueInner::InlineSafe { .. } => out.push_str(value.as_str()),
                AttrValueInner::Static(_)
                | AttrValueInner::Inline { .. }
                | AttrValueInner::Owned(_) => {
                    let s = value.as_str();
                    if matches!(name.as_ref(), "xlink:href" | "href") {
                        escape_url_attr_into(out, s);
                    } else {
                        escape_into(out, s);
                    }
                }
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
                // Fast path: when there is no `&`, entity placeholder, or XML-disallowed byte,
                // `decode_references(&entity_markup(text))` equals `text` and we avoid 4-5 String
                // allocations per label.
                let plain_fast = !text.contains('&')
                    && !ferrigura_syntax::has_entity_placeholders(text)
                    && !text
                        .bytes()
                        .any(|b| (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r')) || b == 0xef);
                if plain_fast {
                    crate::missing_glyphs::label_markup_into(out, text, face, |buf| {
                        escape_into(buf, text);
                    });
                } else {
                    let xml = crate::svg::entity_markup(text);
                    let plain = ferrigura_syntax::sanitize::decode_references(&xml);
                    crate::missing_glyphs::label_markup_into(out, &plain, face, |buf| {
                        escape_into(buf, text);
                    });
                }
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

    #[test]
    fn attributes_accept_borrowed_strings_and_compare_by_value() {
        let dynamic = String::from("12.5");
        let borrowed: &str = dynamic.as_str();
        let from_borrowed = Element::new("rect").with("x", borrowed);
        let from_string_ref = Element::new("rect").with("x", &dynamic);
        let from_owned = Element::new("rect").with("x", dynamic.clone());
        let from_static = Element::new("rect").with("x", Cow::Borrowed("12.5"));
        let from_num = Element::new("rect").with_num("x", 12.5);

        assert_eq!(from_borrowed, from_string_ref);
        assert_eq!(from_borrowed, from_owned);
        assert_eq!(from_borrowed, from_static);
        assert_eq!(from_borrowed, from_num);
        assert_eq!(from_num.render(), "<rect x=\"12.5\"/>");
    }
}
