//! SVG text helpers: escaping, numbers, the paths of arc segments and the embedded font faces.

use std::f64::consts::PI;
use std::fmt::Write as _;

use ferrigura_jsmath::{cos, sin};
use ferrigura_text::EmbeddedFamily;

use crate::common::d3::d3_number;

/// Returns `value` unchanged when it cannot terminate or break out of a CSS declaration
/// (`;`, `{`, `}`, `\`, `\n`, `\r`), or `fallback` otherwise.
#[must_use]
pub(crate) fn css_declaration_value<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value
        .bytes()
        .any(|b| matches!(b, b';' | b'{' | b'}' | b'\\' | b'\n' | b'\r'))
    {
        fallback
    } else {
        value
    }
}

/// Escapes text for an XML element or attribute value. A character that XML 1.0 cannot hold (a
/// control other than tab, line feed and carriage return) is written as U+FFFD.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape_into(&mut out, text);
    out
}

/// Registered chart runs embed the exact measured face. A synthetic weight
/// would request a different design from the one selected by the caller.
pub(crate) fn chart_emphasis(face: &ferrigura_text::Face) -> &'static str {
    if face.css_variable().is_some() {
        "400"
    } else {
        "600"
    }
}

/// Writes a visible label with the same face and fallback cascade used for measurement.
pub(crate) fn label_text(text: &str, face: &ferrigura_text::Face) -> String {
    crate::missing_glyphs::label_markup(text, face, || escape(text))
}

/// Appends [`label_text`] directly into `out`, avoiding an intermediate `String` in the common
/// case where all characters are covered.
pub(crate) fn label_text_into(out: &mut String, text: &str, face: &ferrigura_text::Face) {
    crate::missing_glyphs::label_markup_into(out, text, face, |buf| escape_into(buf, text));
}

/// Writes a visible label whose XML spelling can differ from its decoded text.
pub(crate) fn label_markup(raw: &str, face: &ferrigura_text::Face) -> String {
    let plain = crate::common::shown_text(raw);
    crate::missing_glyphs::label_markup(&plain, face, || escape(&plain))
}

/// Lookup table marking bytes that require inspection in [`escape_into`]: XML specials
/// (`&`, `<`, `>`, `"`, `'`), invalid XML 1.0 ASCII controls (`0x00..=0x1f` except `\t`, `\n`,
/// `\r`), and `0xef` (the leading byte of U+FFFE and U+FFFF in UTF-8).
const ESCAPE_BYTE_NEEDS_CHECK: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut b = 0usize;
    while b < 0x20 {
        if b != b'\t' as usize && b != b'\n' as usize && b != b'\r' as usize {
            table[b] = 1;
        }
        b += 1;
    }
    table[b'&' as usize] = 1;
    table[b'<' as usize] = 1;
    table[b'>' as usize] = 1;
    table[b'"' as usize] = 1;
    table[b'\'' as usize] = 1;
    table[0xef] = 1;
    table
};

#[inline]
const fn swar_has_byte(word: u64, byte: u8) -> u64 {
    let x = word ^ u64::from_ne_bytes([byte; 8]);
    x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080
}

/// Returns `true` when all 8 bytes in `word` are printable ASCII (`0x20..=0x7f`) and none is an
/// XML special character (`&`, `<`, `>`, `"`, `'`).
#[inline]
const fn swar_all_clean_ascii(word: u64) -> bool {
    let hi = word & 0x8080_8080_8080_8080;
    let lt20 = word.wrapping_sub(0x2020_2020_2020_2020) & !word & 0x8080_8080_8080_8080;
    let specials = swar_has_byte(word, b'&')
        | swar_has_byte(word, b'<')
        | swar_has_byte(word, b'>')
        | swar_has_byte(word, b'"')
        | swar_has_byte(word, b'\'');
    (hi | lt20 | specials) == 0
}

/// Appends the text to `out`, escaped as [`escape`] escapes it. The runs between the characters
/// that need a replacement are copied whole.
pub fn escape_into(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut start = 0;
    let mut i = 0;
    while i < len {
        // Fast 8-byte SWAR scan over clean printable ASCII runs without table loads.
        while i + 8 <= len {
            let word = u64::from_ne_bytes([
                bytes[i],
                bytes[i + 1],
                bytes[i + 2],
                bytes[i + 3],
                bytes[i + 4],
                bytes[i + 5],
                bytes[i + 6],
                bytes[i + 7],
            ]);
            if !swar_all_clean_ascii(word) {
                break;
            }
            i += 8;
        }
        while i < len && ESCAPE_BYTE_NEEDS_CHECK[usize::from(bytes[i])] == 0 {
            i += 1;
        }
        if i >= len {
            break;
        }
        let b = bytes[i];
        let (replacement, step) = match b {
            b'&' => ("&amp;", 1),
            b'<' => ("&lt;", 1),
            b'>' => ("&gt;", 1),
            b'"' => ("&quot;", 1),
            b'\'' => ("&#39;", 1),
            0x00..=0x1f => ("\u{fffd}", 1),
            // In valid UTF-8, the only non-ASCII scalars outside XML 1.0's Char production are
            // U+FFFE (EF BF BE) and U+FFFF (EF BF BF).
            0xef if i + 2 < len && bytes[i + 1] == 0xbf && matches!(bytes[i + 2], 0xbe | 0xbf) => {
                ("\u{fffd}", 3)
            }
            _ => {
                i += 1;
                continue;
            }
        };
        out.push_str(&text[start..i]);
        out.push_str(replacement);
        i += step;
        start = i;
    }
    out.push_str(&text[start..]);
}

/// Escapes a URL for an XML attribute (`href` / `xlink:href`), additionally encoding tab, line
/// feed, and carriage return as numeric character references so XML 1.0 attribute-value
/// normalization does not turn them into spaces.
#[must_use]
pub(crate) fn escape_url_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape_url_attr_into(&mut out, text);
    out
}

/// Appends `text` to `out`, escaped as [`escape_url_attr`] escapes it.
pub(crate) fn escape_url_attr_into(out: &mut String, text: &str) {
    let mut start = 0;
    for (at, c) in text.char_indices() {
        let replacement = match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&#39;",
            '\t' => "&#9;",
            '\n' => "&#10;",
            '\r' => "&#13;",
            other if !is_xml_char(other) => "\u{fffd}",
            _ => continue,
        };
        out.push_str(&text[start..at]);
        out.push_str(replacement);
        start = at + c.len_utf8();
    }
    out.push_str(&text[start..]);
}

/// The markup of a text: the text as [`crate::common::shown_text`] reads it, escaped.
#[must_use]
pub fn entity_markup(text: &str) -> String {
    escape(&crate::common::shown_text(text))
}

/// Markup with every character reference that XML does not read as HTML does replaced by the text
/// that the HTML parser reads from it. The placeholders of the entities a user types decode to
/// references by name (`#nbsp;` to `&nbsp;`), which the browser's HTML parser reads and an XML
/// parser rejects. The five references XML defines and a numeric reference to a character that XML
/// allows and HTML reads as itself are kept. Any other numeric reference is decoded as the HTML
/// parser's text state decodes it and escaped again (`&#128;` becomes `€`). A reference by name is
/// decoded as Mermaid 13's labels decode it (`&nbsp;` becomes U+00A0), and a name they do not
/// decode is kept as written text, `&amp;name;`.
#[must_use]
pub fn xml_references(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let reference = reference_at_start(rest);
        if is_xml_reference(reference) {
            out.push_str(reference);
        } else if reference.starts_with("&#") {
            out.push_str(&escape(&ferrigura_syntax::sanitize::decode_references(
                reference,
            )));
        } else {
            // A name: decoded as Mermaid 13's labels decode it, or kept as written.
            out.push_str(&escape(&ferrigura_syntax::label::decode_label_entities(
                reference,
            )));
        }
        rest = &rest[reference.len()..];
    }
    out.push_str(rest);
    out
}

/// Whether [`xml_references`] returns `markup` as it is.
pub(crate) fn has_only_xml_references(markup: &str) -> bool {
    memchr::memchr_iter(b'&', markup.as_bytes())
        .all(|at| is_xml_reference(reference_at_start(&markup[at..])))
}

/// The reference at the start of `rest`: the `&`, a `#` for a number, the letters and digits, and
/// the `;` that ends them.
fn reference_at_start(rest: &str) -> &str {
    let bytes = rest.as_bytes();
    let start = if bytes.get(1) == Some(&b'#') { 2 } else { 1 };
    let end = bytes[start..]
        .iter()
        .position(|c| !c.is_ascii_alphanumeric())
        .map_or(rest.len(), |offset| start + offset);
    &rest[..end + usize::from(bytes.get(end) == Some(&b';'))]
}

/// Whether XML reads the reference as the HTML parser does: one of the five that XML defines, or a
/// numeric reference to a character that XML allows and HTML reads as itself.
fn is_xml_reference(reference: &str) -> bool {
    // `&#39;` is the reference that `escape` writes for an apostrophe.
    if matches!(
        reference,
        "&amp;" | "&lt;" | "&gt;" | "&quot;" | "&apos;" | "&#39;"
    ) {
        return true;
    }
    let Some(number) = reference
        .strip_prefix("&#")
        .and_then(|rest| rest.strip_suffix(';'))
    else {
        return false;
    };
    let value = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => number.parse(),
    };
    value.ok().and_then(char::from_u32).is_some_and(|c| {
        is_xml_char(c) && ferrigura_syntax::sanitize::decode_references(reference) == c.to_string()
    })
}

/// Whether XML 1.0 allows the character in a document.
pub(crate) fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

/// The declaration of the `xlink` prefix that a root needs when the drawing writes `xlink:href`,
/// with a space before it, or nothing. Without it the prefix is unbound, and an XML parser rejects
/// the SVG. The reference declares it after `xmlns` on the root that `mermaid.run` draws
/// (`appendDivSvgG` with `XMLNS_XLINK_STD`, `mermaidAPI.ts:414-416`); the root of `mermaid.render`
/// has none, and the HTML serialization writes `xlink:href` without it.
#[must_use]
pub fn xlink_declaration(links: bool) -> &'static str {
    if links {
        " xmlns:xlink=\"http://www.w3.org/1999/xlink\""
    } else {
        ""
    }
}

/// Text for a `<style>` element: the characters that would end the element or start a reference
/// are escaped, and the quotes of CSS are kept as they are.
pub fn css_text(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    css_text_into(&mut out, css);
    out
}

/// Appends the style text to `out`, escaped as [`css_text`] escapes it. The runs between the
/// characters that need a replacement are copied whole.
pub(crate) fn css_text_into(out: &mut String, css: &str) {
    let mut rest = css;
    while let Some(at) = memchr::memchr3(b'&', b'<', b'>', rest.as_bytes()) {
        out.push_str(&rest[..at]);
        let replacement = match rest.as_bytes()[at] {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => unreachable!(),
        };
        out.push_str(replacement);
        rest = &rest[at + 1..];
    }
    out.push_str(rest);
}

/// Escapes `out[from..]` for an XML `<style>` element in place, without scanning or copying
/// `out[..from]` (for example, already-written `@font-face` blocks). When `out[from..]` holds none
/// of `&`, `<`, or `>`, this is a single scan with no allocation.
pub(crate) fn escape_css_tail_in_place(out: &mut String, from: usize) {
    let Some(first) = memchr::memchr3(b'&', b'<', b'>', &out.as_bytes()[from..]) else {
        return;
    };
    let split = from + first;
    let tail = out.split_off(split);
    out.reserve(tail.len() + 8);
    css_text_into(out, &tail);
}

/// A number as the reference writes it in an attribute: JavaScript's `String(number)`, written by
/// [`ferrigura_model::value::number_text`], which the theme tokens read with.
#[must_use]
pub fn number(value: f64) -> String {
    ferrigura_model::value::number_text(value)
}

/// Appends [`number`] directly into `out` without allocating an intermediate `String`.
#[inline]
pub(crate) fn push_number(out: &mut String, value: f64) {
    ferrigura_model::value::push_number_text(out, value);
}

/// Exact byte length of [`font_faces`] for `id` and `families`, used to pre-size a stylesheet
/// buffer before writing `@font-face` rules and the diagram's own rules into one allocation.
pub(crate) fn font_faces_capacity(id: &str, families: &[EmbeddedFamily]) -> usize {
    let faces = families
        .iter()
        .map(|family| family.css.len())
        .sum::<usize>()
        + families.len().saturating_sub(1);
    let mut variables_len = 0usize;
    let mut has_variables = false;
    for (name, value) in families.iter().flat_map(|family| &family.variables) {
        has_variables = true;
        variables_len += name.len() + value.len() + 2;
    }
    if has_variables {
        faces + 1 + id.len() + "{font-synthesis:none;}".len() + variables_len
    } else {
        faces
    }
}

/// The `@font-face` rules of the embedded families, in the order given.
#[must_use]
pub fn font_faces(id: &str, families: &[EmbeddedFamily]) -> String {
    let mut css = String::with_capacity(font_faces_capacity(id, families));
    for (index, family) in families.iter().enumerate() {
        if index > 0 {
            css.push('\n');
        }
        css.push_str(&family.css);
    }
    let mut variables = families
        .iter()
        .flat_map(|family| &family.variables)
        .peekable();
    if variables.peek().is_some() {
        let _ = write!(css, "#{id}{{font-synthesis:none;");
        for (name, value) in variables {
            let _ = write!(css, "{name}:{value};");
        }
        css.push('}');
    }
    css
}

/// Combines embedded `@font-face` rules with already-built CSS `rules` in one exact-sized buffer
/// so the font payload is never reallocated or copied while `rules` grows.
pub(crate) fn assemble_stylesheet(
    svg_id: &str,
    families: &[EmbeddedFamily],
    mut rules: String,
    wrap_style_tag: bool,
) -> String {
    escape_css_tail_in_place(&mut rules, 0);
    if families.is_empty() && !wrap_style_tag {
        return rules;
    }
    let tag_len = if wrap_style_tag {
        "<style></style>".len()
    } else {
        0
    };
    let mut out =
        String::with_capacity(tag_len + font_faces_capacity(svg_id, families) + rules.len());
    if wrap_style_tag {
        out.push_str("<style>");
    }
    font_faces_css_into(&mut out, svg_id, families);
    out.push_str(&rules);
    if wrap_style_tag {
        out.push_str("</style>");
    }
    out
}

/// Appends the `@font-face` rules and font-variable declarations of `families` to `out`, escaped
/// for an XML `<style>` element. Each `family.css` is written directly into `out` without
/// intermediate copies, while still escaping any `&`, `<`, or `>` in `family.css`, `id`, or
/// variable declarations.
pub(crate) fn font_faces_css_into(out: &mut String, id: &str, families: &[EmbeddedFamily]) {
    for (index, family) in families.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        css_text_into(out, &family.css);
    }
    let mut variables = families
        .iter()
        .flat_map(|family| &family.variables)
        .peekable();
    if variables.peek().is_some() {
        out.push('#');
        css_text_into(out, id);
        out.push_str("{font-synthesis:none;");
        for (name, value) in variables {
            css_text_into(out, name);
            out.push(':');
            css_text_into(out, value);
            out.push(';');
        }
        out.push('}');
    }
}

/// The path of an annular sector, as `d3-shape`'s `arc` writes it: the outer arc from `start` to
/// `end`, then the inner arc back. Angles are in radians, measured clockwise from twelve o'clock.
/// Every number has three decimals at most (`Math.round(x * 1000) / 1000`), the default `digits`
/// of the shapes since `d3-shape` 3.2.0, so a point on an axis is `0` and not `1e-14`.
///
/// A full circle is drawn as two half arcs, as `d3-path` does, so that it is not a zero-length arc.
#[must_use]
pub fn arc_path(inner: f64, outer: f64, start: f64, end: f64) -> String {
    const TAU: f64 = 2.0 * PI;
    const EPSILON: f64 = 1e-12;
    let half_pi = PI / 2.0;
    let a0 = start - half_pi;
    let a1 = end - half_pi;
    let da = (a1 - a0).abs();
    let clockwise = a1 > a0;
    let point = |radius: f64, angle: f64| (radius * cos(angle), radius * sin(angle));

    if outer.is_nan() || outer <= EPSILON {
        return "M0,0Z".to_owned();
    }

    let mut path = String::new();
    if da > TAU - EPSILON {
        let (x0, y0) = point(outer, a0);
        let sweep = u8::from(clockwise);
        let r_outer = d3_number(outer);
        let x0_s = d3_number(x0);
        let y0_s = d3_number(y0);
        let _ = write!(
            path,
            "M{x0_s},{y0_s}A{r_outer},{r_outer},0,1,{sweep},{},{}A{r_outer},{r_outer},0,1,{sweep},{x0_s},{y0_s}",
            d3_number(-x0),
            d3_number(-y0),
        );
        if inner > EPSILON {
            let (xi, yi) = point(inner, a1);
            let back = 1 - sweep;
            let r_inner = d3_number(inner);
            let xi_s = d3_number(xi);
            let yi_s = d3_number(yi);
            let _ = write!(
                path,
                "M{xi_s},{yi_s}A{r_inner},{r_inner},0,1,{back},{},{}A{r_inner},{r_inner},0,1,{back},{xi_s},{yi_s}Z",
                d3_number(-xi),
                d3_number(-yi),
            );
        } else {
            path.push('Z');
        }
        return path;
    }

    let large = u8::from(da >= PI);
    let sweep = u8::from(clockwise);
    let (x0, y0) = point(outer, a0);
    let (x1, y1) = point(outer, a1);
    path.push_str(&format!(
        "M{},{}A{},{},0,{},{},{},{}",
        d3_number(x0),
        d3_number(y0),
        d3_number(outer),
        d3_number(outer),
        large,
        sweep,
        d3_number(x1),
        d3_number(y1),
    ));
    if inner > EPSILON {
        let (xi1, yi1) = point(inner, a1);
        let (xi0, yi0) = point(inner, a0);
        path.push_str(&format!(
            "L{},{}A{},{},0,{},{},{},{}",
            d3_number(xi1),
            d3_number(yi1),
            d3_number(inner),
            d3_number(inner),
            large,
            1 - sweep,
            d3_number(xi0),
            d3_number(yi0),
        ));
    } else {
        path.push_str("L0,0");
    }
    path.push('Z');
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_css_tail_escapes_xml_and_reuses_buffer_when_safe() {
        let mut safe =
            String::from("@font-face{src:url(data:font/ttf;base64,AA==)}a{content:\"é\"}");
        let ptr = safe.as_ptr();
        escape_css_tail_in_place(&mut safe, 46);
        assert_eq!(safe.as_ptr(), ptr);
        assert_eq!(
            safe,
            "@font-face{src:url(data:font/ttf;base64,AA==)}a{content:\"é\"}"
        );

        let mut with_specials = String::with_capacity(128);
        with_specials.push_str("@font-face{src:url(data:font/ttf;base64,AA==)}");
        let prefix_len = with_specials.len();
        let ptr = with_specials.as_ptr();
        with_specials.push_str("a>b{content:\"&<é\"}");
        escape_css_tail_in_place(&mut with_specials, prefix_len);
        assert_eq!(with_specials.as_ptr(), ptr);
        assert_eq!(
            with_specials,
            "@font-face{src:url(data:font/ttf;base64,AA==)}a&gt;b{content:\"&amp;&lt;é\"}"
        );
    }

    #[test]
    fn font_faces_css_into_escapes_special_characters_and_matches_capacity() {
        let family = EmbeddedFamily {
            family: ferrigura_text::FontFamily::Sans,
            source_name: "Test".to_owned(),
            weight: None,
            style: None,
            data_fingerprint: None,
            name: "fg-0123456789abcdef-sans".to_owned(),
            css_family: "\"fg-0123456789abcdef-sans\"".to_owned(),
            css: "@font-face{font-family:\"fg-0123456789abcdef-sans\";src:url(data:font/ttf;base64,AA==)}".to_owned(),
            variables: vec![("--fg-font-0".to_owned(), "\"fg-0123456789abcdef-sans\"".to_owned())],
        };
        let families = std::slice::from_ref(&family);
        assert_eq!(
            font_faces_capacity("diag", families),
            font_faces("diag", families).len()
        );

        let mut escaped = String::new();
        font_faces_css_into(&mut escaped, "id</style><script>", families);
        assert!(!escaped.contains("</style><script>"));
        assert!(escaped.contains("#id&lt;/style&gt;&lt;script&gt;{font-synthesis:none;"));
    }

    #[test]
    fn escapes_markup_and_quotes() {
        assert_eq!(
            escape("a<b & \"c\" 'd'"),
            "a&lt;b &amp; &quot;c&quot; &#39;d&#39;"
        );
        assert_eq!(escape("a\u{1}b\tc\u{fffe}"), "a\u{fffd}b\tc\u{fffd}");
    }

    #[test]
    fn references_xml_reads_as_html_does_are_kept() {
        let markup = "&amp; &lt; &gt; &quot; &apos; &#39; &#9829; &#x2665;";
        assert_eq!(xml_references(markup), markup);
    }

    #[test]
    fn other_references_are_read_by_mermaid_13s_table() {
        assert_eq!(xml_references("a&nbsp;b"), "a\u{a0}b");
        // `LT` and `not` are not names of the table, `copy` is.
        assert_eq!(xml_references("&LT;&copy;"), "&amp;LT;\u{a9}");
        assert_eq!(xml_references("&#128;&#0;&#1;"), "\u{20ac}\u{fffd}\u{fffd}");
        assert_eq!(
            xml_references("&unknown; &not_x;"),
            "&amp;unknown; &amp;not_x;"
        );
        assert_eq!(xml_references("& x &"), "&amp; x &amp;");
    }

    #[test]
    fn typed_entities_are_xml() {
        assert_eq!(
            entity_markup(
                "Plan\u{fb02}\u{b0}nbsp\u{b6}\u{df}A <\u{fb02}\u{b0}\u{b0}9829\u{b6}\u{df}>"
            ),
            "Plan\u{a0}A &lt;\u{2665}&gt;"
        );
    }

    #[test]
    fn a_half_slice_is_a_large_arc_free_sector() {
        let path = arc_path(0.0, 10.0, 0.0, PI);
        assert!(path.starts_with("M0,-10A10,10,0,"), "{path}");
        assert!(path.ends_with("L0,0Z"), "{path}");
    }

    /// The start of a slice at twelve o'clock is `185 * cos(-π / 2)`, `1.1327982892113017e-14`,
    /// which d3 writes as `0`, as it writes every number with three decimals (the path is
    /// `arc().outerRadius(185)` of `d3-shape` 3.2.0 in Node).
    #[test]
    fn numbers_have_three_decimals_as_d3_writes_them() {
        assert_eq!(
            arc_path(0.0, 185.0, 0.0, 1.2),
            "M0,-185A185,185,0,0,1,172.427,-67.036L0,0Z"
        );
    }

    #[test]
    fn a_full_circle_is_two_half_arcs() {
        let clockwise = arc_path(0.0, 10.0, 0.0, 2.0 * PI);
        assert_eq!(clockwise, "M0,-10A10,10,0,1,1,0,10A10,10,0,1,1,0,-10Z");
        assert_eq!(
            ferrigura_path::bounding_box(&clockwise),
            ferrigura_path::Rect {
                x: -10.0,
                y: -10.0,
                width: 20.0,
                height: 20.0,
            }
        );

        let counter_clockwise = arc_path(0.0, 10.0, 0.0, -2.0 * PI);
        assert_eq!(
            counter_clockwise,
            "M0,-10A10,10,0,1,0,0,10A10,10,0,1,0,0,-10Z"
        );
        assert_eq!(
            ferrigura_path::bounding_box(&counter_clockwise),
            ferrigura_path::Rect {
                x: -10.0,
                y: -10.0,
                width: 20.0,
                height: 20.0,
            }
        );
    }

    #[test]
    fn a_full_donut_has_two_half_arcs_on_each_ring() {
        let clockwise = arc_path(5.0, 10.0, 0.0, 2.0 * PI);
        assert_eq!(
            clockwise,
            "M0,-10A10,10,0,1,1,0,10A10,10,0,1,1,0,-10M0,-5A5,5,0,1,0,0,5A5,5,0,1,0,0,-5Z"
        );
        assert_eq!(
            ferrigura_path::bounding_box(&clockwise),
            ferrigura_path::Rect {
                x: -10.0,
                y: -10.0,
                width: 20.0,
                height: 20.0,
            }
        );
        let inner = &clockwise[clockwise.rfind('M').expect("inner subpath")..];
        assert_eq!(
            ferrigura_path::bounding_box(inner),
            ferrigura_path::Rect {
                x: -5.0,
                y: -5.0,
                width: 10.0,
                height: 10.0,
            }
        );

        let counter_clockwise = arc_path(5.0, 10.0, 0.0, -2.0 * PI);
        assert_eq!(
            counter_clockwise,
            "M0,-10A10,10,0,1,0,0,10A10,10,0,1,0,0,-10M0,-5A5,5,0,1,1,0,5A5,5,0,1,1,0,-5Z"
        );
        assert_eq!(
            ferrigura_path::bounding_box(&counter_clockwise),
            ferrigura_path::Rect {
                x: -10.0,
                y: -10.0,
                width: 20.0,
                height: 20.0,
            }
        );
        let inner_ccw = &counter_clockwise[counter_clockwise.rfind('M').expect("inner subpath")..];
        assert_eq!(
            ferrigura_path::bounding_box(inner_ccw),
            ferrigura_path::Rect {
                x: -5.0,
                y: -5.0,
                width: 10.0,
                height: 10.0,
            }
        );

        // Matches `d3-shape`: the inner ring starts at `endAngle`, even when `da > 2π`.
        assert_eq!(
            arc_path(5.0, 10.0, 0.0, 3.0 * PI),
            "M0,-10A10,10,0,1,1,0,10A10,10,0,1,1,0,-10M0,5A5,5,0,1,0,0,-5A5,5,0,1,0,0,5Z"
        );
    }

    #[test]
    fn swar_escape_matches_char_reference_across_all_ascii_and_alignments() {
        let reference = |text: &str| -> String {
            let mut out = String::new();
            for c in text.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&#39;"),
                    '\u{0000}'..='\u{0008}'
                    | '\u{000b}'
                    | '\u{000c}'
                    | '\u{000e}'..='\u{001f}'
                    | '\u{fffe}'
                    | '\u{ffff}' => out.push('\u{fffd}'),
                    _ => out.push(c),
                }
            }
            out
        };

        for byte in 0u8..=127 {
            let ch = char::from(byte);
            for prefix_len in 0..=16 {
                let mut input = "a".repeat(prefix_len);
                input.push(ch);
                input.push_str("0123456789abcdef");
                assert_eq!(
                    escape(&input),
                    reference(&input),
                    "byte=0x{byte:02x}, prefix_len={prefix_len}"
                );
            }
        }
        for special in ['\u{fffe}', '\u{ffff}', '\u{eff0}', 'ä', '→', '🚀'] {
            for prefix_len in 0..=10 {
                let mut input = "x".repeat(prefix_len);
                input.push(special);
                input.push_str("tail01234567");
                assert_eq!(
                    escape(&input),
                    reference(&input),
                    "special=U+{:04X}, prefix_len={prefix_len}",
                    special as u32
                );
            }
        }
    }
}
