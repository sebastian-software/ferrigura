//! Font faces and the compatibility selector for default fonts.
//!
//! Each (family, weight, style) choice names one face. The default files come from the verified
//! runtime cache or a local directory. No system font discovery is involved.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::OnceLock;

use harfrust::font::Font;
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};

use crate::embed::{Fnv1a, parse_variation_defaults};
use crate::error::TextError;
use crate::measure::ShapePlans;

/// The default family selector, or the marker for a host-registered family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// Lexica Ultralegible, the default text font, based on Atkinson Hyperlegible.
    Sans,
    /// Atkinson Hyperlegible Mono, for code.
    Mono,
    /// The arrows block (U+2190-21FF) of Noto Sans Math. It is never chosen for text directly: it
    /// is a fallback of every text, which takes the characters the text's own family lacks (see
    /// [`crate::fallback_runs`]).
    Arrows,
    /// Noto Sans Symbols 2, cut to the text-default symbols of U+2600-27BF. A fallback of every text,
    /// after the arrows; it never holds an emoji-presentation code point.
    TextSymbols,
    /// Twemoji Mozilla (COLRv0), cut to the code points with emoji presentation that it covers. A
    /// fallback of every text, after the text symbols.
    Emoji,
    /// A family registered by the host. Its name is [`Face::family_name`].
    Registered,
}

impl FontFamily {
    /// The suffix of the family names that embedded subsets get, such as `fg-…-sans`. The arrows
    /// keep the suffix `symbols` they have had since they were added, so the names of the diagrams
    /// that draw arrows do not change.
    #[must_use]
    pub fn css_suffix(self) -> &'static str {
        match self {
            Self::Sans => "sans",
            Self::Mono => "mono",
            Self::Arrows => "symbols",
            Self::TextSymbols => "text-symbols",
            Self::Emoji => "emoji",
            Self::Registered => "registered",
        }
    }
}

/// The weight of a face, as CSS `font-weight` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeight {
    /// Weight 400, the `normal` of CSS.
    Normal,
    /// Weight 700, the `bold` of CSS.
    Bold,
    /// A numeric CSS weight, from 1 through 1000. Registration validates the range.
    Number(u16),
}

impl FontWeight {
    /// The numeric CSS `font-weight` of this weight.
    #[must_use]
    pub fn css_value(self) -> u16 {
        match self {
            Self::Normal => 400,
            Self::Bold => 700,
            Self::Number(value) => value,
        }
    }
}

/// The slant of a face, as CSS `font-style` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontStyle {
    /// The upright face.
    Normal,
    /// The italic face, which is a design of its own and not a slanted upright.
    Italic,
}

impl FontStyle {
    /// The CSS `font-style` keyword of this style.
    #[must_use]
    pub fn css_keyword(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Italic => "italic",
        }
    }
}

#[derive(Clone)]
pub(crate) enum FontData {
    Default(usize),
    Registered(Arc<Vec<u8>>),
}

/// Cached outline table location inside a face's bytes, avoiding repeated `FontRef::new` parsing.
pub(crate) enum OutlineTable {
    TrueType {
        loca_range: Range<usize>,
        glyf_range: Range<usize>,
        is_long: bool,
    },
    PostScript,
    FallbackFontRef,
    Invalid,
}

/// Cached `read-fonts` and line-metrics metadata derived once from a face's bytes.
pub(crate) struct FaceMeta {
    pub(crate) has_valid_font: bool,
    pub(crate) is_cff: bool,
    pub(crate) h_line: Option<(f64, f64, f64, f64)>,
    pub(crate) variation_defaults: Option<String>,
    pub(crate) outlines: OutlineTable,
    /// Bitmask of covered ASCII code points (`0..128`) from the font's Unicode `cmap`.
    pub(crate) ascii_coverage: [u64; 2],
}

impl FaceMeta {
    pub(crate) fn from_font_ref(
        font: &FontRef<'_>,
        data_len: usize,
        shaped_font: Option<&Font>,
    ) -> Self {
        let has_valid_font = shaped_font.is_some();
        let is_cff = font.cff().is_ok() || font.cff2().is_ok();
        let mut ascii_coverage = [0u64; 2];
        if let Some(sf) = shaped_font {
            let charmap = sf.charmap();
            for cp in 0u32..128 {
                if charmap.map_unicode(cp).is_some() {
                    ascii_coverage[(cp >> 6) as usize] |= 1u64 << (cp & 63);
                }
            }
        }
        let h_line = shaped_font.and_then(|sf| {
            let metrics = sf.metrics();
            metrics.h_line().map(|line| {
                (
                    line.ascender.to_f64(),
                    -line.descender.to_f64(),
                    line.line_gap.to_f64(),
                    f64::from(metrics.units_per_em),
                )
            })
        });
        let variation_defaults = parse_variation_defaults(font);
        let outlines = if let (Ok(loca), Ok(_glyf)) = (font.loca(None), font.glyf()) {
            if let (Some(loca_range), Some(glyf_range)) = (
                table_range(font, Tag::new(b"loca"), data_len),
                table_range(font, Tag::new(b"glyf"), data_len),
            ) {
                let is_long = matches!(loca, read_fonts::tables::loca::Loca::Long(_));
                OutlineTable::TrueType {
                    loca_range,
                    glyf_range,
                    is_long,
                }
            } else {
                OutlineTable::FallbackFontRef
            }
        } else if is_cff {
            OutlineTable::PostScript
        } else {
            OutlineTable::Invalid
        };
        Self {
            has_valid_font,
            is_cff,
            h_line,
            variation_defaults,
            outlines,
            ascii_coverage,
        }
    }

    #[inline]
    pub(crate) fn covers_ascii(&self, byte: u8) -> bool {
        (self.ascii_coverage[(byte >> 6) as usize] >> (byte & 63)) & 1 != 0
    }

    fn parse(data: &[u8], shaped_font: Option<&Font>) -> Option<Self> {
        let font = FontRef::new(data).ok()?;
        Some(Self::from_font_ref(&font, data.len(), shaped_font))
    }
}

fn table_range(font: &FontRef<'_>, tag: Tag, data_len: usize) -> Option<Range<usize>> {
    let record = font
        .table_directory
        .table_records()
        .iter()
        .find(|record| record.tag() == tag)?;
    let start = usize::try_from(record.offset()).ok()?;
    let len = usize::try_from(record.length()).ok()?;
    let end = start.checked_add(len)?;
    (end <= data_len).then_some(start..end)
}

/// Shared lazy metadata for a [`Face`], const-constructible for default static faces and shared
/// across clones of registered faces.
pub(crate) struct SharedFaceMeta(OnceLock<Arc<OnceLock<Option<FaceMeta>>>>);

impl SharedFaceMeta {
    pub(crate) const fn new() -> Self {
        Self(OnceLock::new())
    }

    pub(crate) fn with_meta(meta: FaceMeta) -> Self {
        Self(OnceLock::from(Arc::new(OnceLock::from(Some(meta)))))
    }

    fn shared(&self) -> &Arc<OnceLock<Option<FaceMeta>>> {
        self.0.get_or_init(|| Arc::new(OnceLock::new()))
    }
}

impl Clone for SharedFaceMeta {
    fn clone(&self) -> Self {
        Self(OnceLock::from(Arc::clone(self.shared())))
    }
}

/// One font file and the choice it answers to.
#[derive(Clone)]
pub struct Face {
    pub(crate) family: FontFamily,
    pub(crate) weight: FontWeight,
    pub(crate) style: FontStyle,
    pub(crate) file_name: Cow<'static, str>,
    pub(crate) family_name: Cow<'static, str>,
    pub(crate) fallbacks: Vec<Arc<Face>>,
    pub(crate) variable: OnceLock<String>,
    pub(crate) data_fingerprint: Option<u64>,
    /// Parsed on first use, then shared by every measurement of this face.
    pub(crate) font: OnceLock<Option<Font>>,
    /// Built on first use for each script a run of this face is written in.
    pub(crate) plans: ShapePlans,
    /// Parsed table and line-metric metadata, shared across clones of this face.
    pub(crate) meta: SharedFaceMeta,
    pub(crate) data: FontData,
}

impl fmt::Debug for Face {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Face")
            .field("family", &self.family)
            .field("weight", &self.weight)
            .field("style", &self.style)
            .field("file_name", &self.file_name)
            .finish_non_exhaustive()
    }
}

impl Face {
    /// The registered family name, independent of its embedded subset name.
    #[must_use]
    pub fn family_name(&self) -> &str {
        &self.family_name
    }

    /// The supplied file's deterministic identity. Default faces return `None`.
    /// This is a render identity, not a cryptographic digest.
    #[must_use]
    pub fn data_fingerprint(&self) -> Option<u64> {
        self.data_fingerprint
    }

    /// A stable CSS variable for a supplied face and its fallback chain.
    ///
    /// Embedded family names depend on the text subset. This reference lets a renderer place
    /// text before subsetting and bind its measured face within the final SVG's scoped styles.
    /// Default faces return `None`.
    #[must_use]
    pub fn css_variable(&self) -> Option<&str> {
        if self.family != FontFamily::Registered {
            return None;
        }
        Some(
            self.variable
                .get_or_init(|| {
                    let mut hash = Fnv1a::new();
                    hash.update(&(self.family_name().len() as u64).to_le_bytes());
                    hash.update(self.family_name().as_bytes());
                    hash.update(&self.weight().css_value().to_le_bytes());
                    hash.update(self.style().css_keyword().as_bytes());
                    hash.update(&(self.data().len() as u64).to_le_bytes());
                    hash.update(&self.data_fingerprint.unwrap_or_default().to_le_bytes());
                    for fallback in &self.fallbacks {
                        if let Some(variable) = fallback.css_variable() {
                            hash.update(variable.as_bytes());
                        }
                    }
                    format!("--fg-font-{:016x}", hash.finish())
                })
                .as_str(),
        )
    }

    /// The explicit fallback chain of a registered face.
    pub(crate) fn registered_fallbacks(&self) -> &[Arc<Face>] {
        &self.fallbacks
    }

    /// Cached table and vertical-metrics metadata, parsed once from the font bytes.
    pub(crate) fn meta(&self) -> Result<&FaceMeta, TextError> {
        let font = self.font()?;
        self.meta
            .shared()
            .get_or_init(|| FaceMeta::parse(self.data(), Some(font)))
            .as_ref()
            .ok_or(TextError::InvalidFont)
    }

    /// The parsed font, read from the data on first use.
    pub(crate) fn font(&self) -> Result<&Font, TextError> {
        if let Some(font) = self.font.get() {
            return font.as_ref().ok_or(TextError::InvalidFont);
        }
        // A missing cache may be populated later. Never memoize a failed load.
        let default = match &self.data {
            FontData::Default(index) => Some(crate::defaults::bytes(*index)?),
            FontData::Registered(_) => None,
        };
        self.font
            .get_or_init(|| match &self.data {
                FontData::Default(_) => Font::new(default?, 0),
                FontData::Registered(data) => {
                    Font::new(data.clone() as Arc<dyn AsRef<[u8]> + Send + Sync>, 0)
                }
            })
            .as_ref()
            .ok_or(TextError::InvalidFont)
    }

    /// Whether the face has a glyph for `character`, from its Unicode `cmap`. A character mapped to
    /// glyph 0 counts as unmapped, as the `cmap` lookup reports it.
    #[must_use]
    pub fn covers(&self, character: char) -> bool {
        self.font()
            .is_ok_and(|font| font.charmap().map_unicode(character).is_some())
    }

    /// The family this face belongs to.
    #[must_use]
    pub fn family(&self) -> FontFamily {
        self.family
    }

    /// The weight of this face.
    #[must_use]
    pub fn weight(&self) -> FontWeight {
        self.weight
    }

    /// The style of this face.
    #[must_use]
    pub fn style(&self) -> FontStyle {
        self.style
    }

    /// The file name of the font, such as `LexicaUltralegible-Bold.ttf`.
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// The complete TrueType or OpenType file, or an empty slice for unavailable defaults.
    /// Call [`crate::defaults::ensure_local`] first to report loading errors.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        match &self.data {
            FontData::Default(index) => crate::defaults::bytes(*index).unwrap_or_default(),
            FontData::Registered(data) => data,
        }
    }
}

// A registered family has no global face. The legacy selector returns an invalid face for
// this marker, so accidental use reports InvalidFont rather than selecting a hidden default.
static UNRESOLVED_REGISTERED: Face = Face {
    family: FontFamily::Registered,
    weight: FontWeight::Normal,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed(""),
    family_name: Cow::Borrowed(""),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(usize::MAX),
};

static LEXICA_REGULAR: Face = Face {
    family: FontFamily::Sans,
    weight: FontWeight::Normal,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("LexicaUltralegible-Regular.ttf"),
    family_name: Cow::Borrowed("Lexica Ultralegible"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(0),
};

static LEXICA_ITALIC: Face = Face {
    family: FontFamily::Sans,
    weight: FontWeight::Normal,
    style: FontStyle::Italic,
    file_name: Cow::Borrowed("LexicaUltralegible-Italic.ttf"),
    family_name: Cow::Borrowed("Lexica Ultralegible"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(1),
};

static LEXICA_BOLD: Face = Face {
    family: FontFamily::Sans,
    weight: FontWeight::Bold,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("LexicaUltralegible-Bold.ttf"),
    family_name: Cow::Borrowed("Lexica Ultralegible"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(2),
};

static LEXICA_BOLD_ITALIC: Face = Face {
    family: FontFamily::Sans,
    weight: FontWeight::Bold,
    style: FontStyle::Italic,
    file_name: Cow::Borrowed("LexicaUltralegible-BoldItalic.ttf"),
    family_name: Cow::Borrowed("Lexica Ultralegible"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(3),
};

static ATKINSON_MONO_REGULAR: Face = Face {
    family: FontFamily::Mono,
    weight: FontWeight::Normal,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("AtkinsonHyperlegibleMono-Regular.ttf"),
    family_name: Cow::Borrowed("Atkinson Hyperlegible Mono"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(4),
};

static ATKINSON_MONO_ITALIC: Face = Face {
    family: FontFamily::Mono,
    weight: FontWeight::Normal,
    style: FontStyle::Italic,
    file_name: Cow::Borrowed("AtkinsonHyperlegibleMono-Italic.ttf"),
    family_name: Cow::Borrowed("Atkinson Hyperlegible Mono"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(5),
};

static ATKINSON_MONO_BOLD: Face = Face {
    family: FontFamily::Mono,
    weight: FontWeight::Bold,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("AtkinsonHyperlegibleMono-Bold.ttf"),
    family_name: Cow::Borrowed("Atkinson Hyperlegible Mono"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(6),
};

static ATKINSON_MONO_BOLD_ITALIC: Face = Face {
    family: FontFamily::Mono,
    weight: FontWeight::Bold,
    style: FontStyle::Italic,
    file_name: Cow::Borrowed("AtkinsonHyperlegibleMono-BoldItalic.ttf"),
    family_name: Cow::Borrowed("Atkinson Hyperlegible Mono"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(7),
};

/// The arrows block of Noto Sans Math 3.000 (U+2190-21FF). It has one style, so every weight and
/// style of the arrows family is this face; a browser synthesizes the bold or the slant of it where
/// the text asks for one, and the advances are the same (`tests/fallback.rs`).
static NOTO_MATH_ARROWS: Face = Face {
    family: FontFamily::Arrows,
    weight: FontWeight::Normal,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("NotoSansMath-Regular-Arrows.ttf"),
    family_name: Cow::Borrowed("Noto Sans Math"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(8),
};

/// Noto Sans Symbols 2 cut to the text-default code points of U+2600-27BF. Like the arrows, one
/// style for every choice of its family (`tests/fallback.rs`).
static NOTO_SANS_SYMBOLS2_TEXT: Face = Face {
    family: FontFamily::TextSymbols,
    weight: FontWeight::Normal,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("NotoSansSymbols2-Regular-TextSymbols.ttf"),
    family_name: Cow::Borrowed("Noto Sans Symbols 2"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(9),
};

/// Twemoji Mozilla 0.7.0 (COLRv0) cut to the emoji-presentation code points it covers. Its color
/// layers are drawn by the browser from the COLR and CPAL tables, which a subset keeps.
static TWEMOJI_EMOJI: Face = Face {
    family: FontFamily::Emoji,
    weight: FontWeight::Normal,
    style: FontStyle::Normal,
    file_name: Cow::Borrowed("TwemojiMozilla-COLRv0-Emoji.ttf"),
    family_name: Cow::Borrowed("Twemoji Mozilla"),
    fallbacks: Vec::new(),
    variable: OnceLock::new(),
    data_fingerprint: None,
    font: OnceLock::new(),
    plans: ShapePlans::new(),
    meta: SharedFaceMeta::new(),
    data: FontData::Default(10),
};

/// Every default face: the four Lexica Ultralegible styles, the four Atkinson Hyperlegible Mono
/// styles, then the arrows, the text symbols and the emoji.
pub static FACES: [&Face; 11] = [
    &LEXICA_REGULAR,
    &LEXICA_ITALIC,
    &LEXICA_BOLD,
    &LEXICA_BOLD_ITALIC,
    &ATKINSON_MONO_REGULAR,
    &ATKINSON_MONO_ITALIC,
    &ATKINSON_MONO_BOLD,
    &ATKINSON_MONO_BOLD_ITALIC,
    &NOTO_MATH_ARROWS,
    &NOTO_SANS_SYMBOLS2_TEXT,
    &TWEMOJI_EMOJI,
];

/// The default face for one (family, weight, style) choice.
///
/// Every default combination has a face. `Registered` is not a default family: use
/// [`crate::FontRegistry::resolve`] to obtain it; this selector returns an invalid face for that
/// marker, whose measurement reports [`TextError::InvalidFont`].
/// The fallback families have one face for all their choices, as
/// described on each face; the text families have a face for each of their styles.
#[must_use]
pub fn face(family: FontFamily, weight: FontWeight, style: FontStyle) -> &'static Face {
    let weight = if weight.css_value() > 500 {
        FontWeight::Bold
    } else {
        FontWeight::Normal
    };
    match (family, weight, style) {
        (FontFamily::Sans, FontWeight::Normal, FontStyle::Normal) => &LEXICA_REGULAR,
        (FontFamily::Sans, FontWeight::Normal, FontStyle::Italic) => &LEXICA_ITALIC,
        (FontFamily::Sans, FontWeight::Bold, FontStyle::Normal) => &LEXICA_BOLD,
        (FontFamily::Sans, FontWeight::Bold, FontStyle::Italic) => &LEXICA_BOLD_ITALIC,
        (FontFamily::Mono, FontWeight::Normal, FontStyle::Normal) => &ATKINSON_MONO_REGULAR,
        (FontFamily::Mono, FontWeight::Normal, FontStyle::Italic) => &ATKINSON_MONO_ITALIC,
        (FontFamily::Mono, FontWeight::Bold, FontStyle::Normal) => &ATKINSON_MONO_BOLD,
        (FontFamily::Mono, FontWeight::Bold, FontStyle::Italic) => &ATKINSON_MONO_BOLD_ITALIC,
        (FontFamily::Arrows, _, _) => &NOTO_MATH_ARROWS,
        (FontFamily::TextSymbols, _, _) => &NOTO_SANS_SYMBOLS2_TEXT,
        (FontFamily::Emoji, _, _) => &TWEMOJI_EMOJI,
        // Registered faces are resolved by FontRegistry; this compatibility helper only
        // selects default faces.
        (FontFamily::Registered, _, _) => &UNRESOLVED_REGISTERED,
        (FontFamily::Sans, FontWeight::Number(_), _) => &LEXICA_REGULAR,
        (FontFamily::Mono, FontWeight::Number(_), _) => &ATKINSON_MONO_REGULAR,
    }
}
