//! Helpers shared by the integration tests: the Chromium reference and the style names it uses.

#![allow(dead_code)]

use ferrigura_text::{Face, FontFamily, FontRegistry, FontStyle, FontWeight};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// The largest difference allowed between a width or box measured here and in Chromium.
///
/// Chromium lays text out in units of 1/64 px, so a width can differ from the exact sum of
/// advances by up to 0.0156 px.
pub const CHROMIUM_TOLERANCE: f64 = 0.02;

/// The Chromium reference in `fixtures/chromium.json`.
///
/// Playwright's Chromium drew every request with the spike's font files embedded as data URLs.
/// Widths are the drawn extent of a text element, from the start of its first character to the end
/// of its last one, read with `getStartPositionOfChar` and `getEndPositionOfChar`. Box ascent and
/// descent are read from `getBBox` of a `<text>` at a known baseline, and the canvas font bounding
/// box gives the same whole pixels. Wrapped lines are Mermaid's `splitLineToFitWidth`
/// (`rendering-util/splitText.ts`), ported line for line and run in the browser. The fixture is
/// Chromium only: WebKit reports unkerned widths through `getComputedTextLength` and `getBBox`, and
/// its box heights differ by up to 0.38 px. The extents agree with the spike's
/// `getComputedTextLength` to 0.0 px on the same labels, and the box heights with its `getBBox`
/// exactly.
pub fn chromium() -> Value {
    serde_json::from_str(include_str!("../fixtures/chromium.json"))
        .expect("chromium.json is valid JSON")
}

/// The entries of one section of the Chromium reference.
pub fn entries(reference: &Value, section: &str) -> Vec<Value> {
    reference[section]
        .as_array()
        .unwrap_or_else(|| panic!("chromium.json has no `{section}` array"))
        .clone()
}

const FONT_FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/defaults/fonts");

/// The verified defaults for compatibility tests that pin default subset names and behavior.
pub fn load_default_fixtures() {
    static LOADED: OnceLock<()> = OnceLock::new();
    LOADED.get_or_init(|| {
        ferrigura_text::defaults::load_directory(Path::new(FONT_FIXTURES))
            .expect("verified default font fixtures load");
    });
}

pub fn default_face(family: FontFamily, weight: FontWeight, style: FontStyle) -> &'static Face {
    load_default_fixtures();
    ferrigura_text::face(family, weight, style)
}

/// The explicitly registered fixture face for a style name, such as `sans-bolditalic`.
pub fn face_for(style: &str) -> &'static Face {
    static FACES: OnceLock<Vec<(String, Arc<Face>)>> = OnceLock::new();
    let faces = FACES.get_or_init(|| {
        let mut registry = FontRegistry::new();
        let mut choices = Vec::new();
        for (family, prefix) in [
            ("sans", "../../lexica/LexicaUltralegible"),
            ("mono", "AtkinsonHyperlegibleMono"),
        ] {
            for (suffix, file_style, weight, style) in [
                ("regular", "Regular", FontWeight::Normal, FontStyle::Normal),
                ("italic", "Italic", FontWeight::Normal, FontStyle::Italic),
                ("bold", "Bold", FontWeight::Bold, FontStyle::Normal),
                (
                    "bolditalic",
                    "BoldItalic",
                    FontWeight::Bold,
                    FontStyle::Italic,
                ),
            ] {
                registry
                    .register_file(
                        family,
                        Path::new(FONT_FIXTURES).join(format!("{prefix}-{file_style}.ttf")),
                        weight,
                        style,
                    )
                    .expect("fixture registers");
                choices.push((format!("{family}-{suffix}"), family, weight, style));
            }
        }
        for (family, file) in [
            ("arrows", "NotoSansMath-Regular-Arrows.ttf"),
            ("symbols", "NotoSansSymbols2-Regular-TextSymbols.ttf"),
            ("emoji", "TwemojiMozilla-COLRv0-Emoji.ttf"),
        ] {
            registry
                .register_file(
                    family,
                    Path::new(FONT_FIXTURES).join(file),
                    FontWeight::Normal,
                    FontStyle::Normal,
                )
                .expect("fallback fixture registers");
        }
        registry.set_fallbacks(["arrows", "symbols", "emoji"]);
        choices
            .into_iter()
            .map(|(name, family, weight, style)| {
                (
                    name,
                    registry
                        .resolve(family, weight, style)
                        .expect("fixture resolves"),
                )
            })
            .collect()
    });
    &faces
        .iter()
        .find(|(name, _)| name == style)
        .unwrap_or_else(|| panic!("unknown fixture style {style}"))
        .1
}

/// The text of a fixture entry.
pub fn text_of(entry: &Value) -> &str {
    entry["text"].as_str().expect("entry has text")
}

/// The style name of a fixture entry.
pub fn style_of(entry: &Value) -> &str {
    entry["style"].as_str().expect("entry has style")
}

/// The font size of a fixture entry.
pub fn size_of(entry: &Value) -> f64 {
    entry["size"].as_f64().expect("entry has size")
}

/// A number stored in a fixture entry under `key`.
pub fn number(entry: &Value, key: &str) -> f64 {
    entry[key]
        .as_f64()
        .unwrap_or_else(|| panic!("entry has no number `{key}`"))
}

/// Rebuild the SFNT from the untransformed WOFF2 tables emitted for default Sans.
/// Tests use the same TTF parsers and shaper as they do for a raw subset.
pub fn unpack_font(bytes: Vec<u8>) -> Vec<u8> {
    use read_fonts::types::Tag;
    use write_fonts::FontBuilder;
    if !bytes.starts_with(b"wOF2") {
        return bytes;
    }
    let tags = "cmap head hhea hmtx maxp name OS/2 post cvt_ fpgm glyf loca prep CFF_ VORG EBDT EBLC gasp hdmx kern LTSH PCLT VDMX vhea vmtx BASE GDEF GPOS GSUB EBSC JSTF MATH CBDT CBLC COLR CPAL SVG_ sbix acnt avar bdat bloc bsln cvar fdsc feat fmtx fvar gvar";
    let word = |at| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(word(8), bytes.len());
    let mut dir = &bytes[48..];
    let mut records = Vec::new();
    for _ in 0..u16::from_be_bytes([bytes[12], bytes[13]]) {
        let flags = dir[0];
        dir = &dir[1..];
        let index = flags & 63;
        assert_eq!(flags >> 6, if matches!(index, 10 | 11) { 3 } else { 0 });
        let tag = if index == 63 {
            let tag = Tag::new(dir[..4].try_into().unwrap());
            dir = &dir[4..];
            tag
        } else {
            Tag::new(
                tags.split_ascii_whitespace()
                    .nth(index as usize)
                    .unwrap()
                    .as_bytes()
                    .try_into()
                    .unwrap(),
            )
        };
        let mut length = 0usize;
        loop {
            let byte = dir[0];
            dir = &dir[1..];
            length = length * 128 + usize::from(byte & 127);
            if byte < 128 {
                break;
            }
        }
        records.push((tag, length));
    }
    let mut data = Vec::new();
    brotli::BrotliDecompress(&mut &dir[..word(20)], &mut data).unwrap();
    let mut rest = data.as_slice();
    let mut builder = FontBuilder::new();
    for (tag, n) in records {
        builder.add_raw(tag, &rest[..n]);
        rest = &rest[n..];
    }
    assert!(rest.is_empty());
    let font = builder.build();
    assert_eq!(word(16), font.len());
    font
}
