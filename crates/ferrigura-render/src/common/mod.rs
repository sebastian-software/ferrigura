//! What the custom renderers of the reference share: the text measurement of `utils.ts`
//! ([`text`]), the drawing helpers of `diagrams/common/svgDrawCommon.ts` ([`draw`], whose URL
//! sanitizer is [`ferrigura_syntax::url::sanitize_url`]), the sizing of `setupGraphViewbox.js`
//! ([`viewbox`]), the title of `insertTitle` ([`title`]), and `decodeEntities`
//! ([`decode_entities`]), which the unified renderer's labels use as well. The element they write
//! is [`element::Element`].

pub mod d3;
pub mod draw;
pub mod element;
pub mod style;
pub mod text;
pub mod title;
pub mod viewbox;

use std::borrow::Cow;

pub use element::Element;
pub use ferrigura_syntax::decode_entities;
pub use text::{BreakString, MeasureError, TextDimensions, TextMemo, TextStyle, WrapStyle};

/// JavaScript's `\s`: white space and the line terminators, as `String.prototype.trim` removes them.
#[must_use]
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `String.prototype.trim`.
#[must_use]
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

/// The text an SVG text node shows for a string of the diagram, as Mermaid 13 reads text drawn
/// without label layout (`decodeEntities` of its core, decisions D561 and D563 of its log): the
/// placeholders of the codes the user typed (`#name;`) become references, and every reference that
/// labels decode, typed or not, becomes its character. A code or reference by a name that labels
/// do not decode stays as written.
#[must_use]
pub fn shown_text(text: &str) -> String {
    ferrigura_syntax::label::decode_label_entities(&decode_entities(text)).into_owned()
}

/// Resolves Mermaid's internal entity placeholders (`ﬂ°°<digits>¶ß` and `ﬂ°<name>¶ß`) into their
/// characters using HTML attribute-value reference rules while leaving literal `&`, `<`, and `>`
/// outside placeholders unchanged. Returns a borrowed slice without allocating when no placeholder
/// is present.
#[must_use]
pub(crate) fn resolve_entity_placeholders(text: &str) -> Cow<'_, str> {
    if !ferrigura_syntax::has_entity_placeholders(text) {
        return Cow::Borrowed(text);
    }
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    Cow::Owned(ferrigura_syntax::sanitize::decode_attribute_references(
        &decode_entities(&escaped),
    ))
}

/// `${value}`: the text that a template literal of the reference writes for a theme value. A number
/// is written as JavaScript writes it, a list as its items joined with commas (`null` items empty), an
/// object as `[object Object]`, and `null` as `null`. A theme value that is text is written as it is.
#[must_use]
pub fn template_text(value: &ferrigura_model::value::Value) -> String {
    use ferrigura_model::value::Value;
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => crate::svg::number(*number),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_owned(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => template_text(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}
