//! Font subsets for embedding in an SVG, so a viewer draws every label in the face it was measured
//! in.
//!
//! Each face is cut down with `skera` (Google's port of `hb-subset`) to the characters the diagram
//! draws with it. The subsets keep the default layout features, so kerning and ligatures survive,
//! keep the legacy `kern` table, and drop hinting. Default Sans shares one WOFF2 subset per style
//! across weights. Each subset becomes an `@font-face` rule with a base64 font data URL.
//!
//! A run whose characters the sans or mono face lacks and a fallback face has (the arrows, the text
//! symbols, the emoji) is cut the way [`crate::fallback_runs`] cuts it, so each fallback face gets a
//! subset of its own. The text families name those subsets after their own in their `css_family`,
//! which is the font-family list a browser walks for each character.
//!
//! `@font-face` rules are global to the HTML page, so a family name has to be unique to its subset:
//! two diagrams with different subsets under one name would break each other's labels. The name
//! is `fg-` and a 64-bit FNV-1a hash of the subsets, then the family suffix, such as
//! `fg-0123456789abcdef-sans`. Equal subsets get equal names, and the hash is computed over the
//! subset bytes and their weight and style, so a different subset gets a different name.

mod ligatures;

use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use base64::Engine;
use read_fonts::collections::IntSet;
use read_fonts::types::{NameId, Tag};
use read_fonts::{FontRef, TableProvider};
use skera::{DEFAULT_LAYOUT_FEATURES, Plan, SubsetFlags, subset_font};

use crate::error::TextError;
use crate::fast_hash::FastHashMap;
use crate::fonts::{Face, FontFamily, FontStyle};
use crate::measure::{Run, for_each_fallback_run};
use crate::webfont::Ligatures;

/// Subsets retained by one reusable renderer. The budget includes keys and values; font data is
/// shared with the renderer's immutable registry, not copied into the cache.
#[derive(Default)]
#[doc(hidden)]
pub struct SubsetCache(Mutex<CacheState>);

#[derive(Default)]
struct CacheState {
    entries: FastHashMap<CacheKey, CacheEntry>,
    bytes: usize,
    clock: u64,
}

impl CacheState {
    fn insert(&mut self, key: CacheKey, mut entry: CacheEntry) {
        if self.entries.contains_key(&key) {
            return;
        }
        while (self.entries.len() >= CACHE_ENTRIES || self.bytes + entry.charge > CACHE_BUDGET)
            && let Some((oldest, charge)) = self
                .entries
                .iter()
                .min_by_key(|(_, existing)| existing.used)
                .map(|(k, existing)| (k.clone(), existing.charge))
        {
            let _ = self.entries.remove(&oldest);
            self.bytes -= charge;
        }
        self.clock = self.clock.wrapping_add(1);
        entry.used = self.clock;
        self.bytes += entry.charge;
        self.entries.insert(key, entry);
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct SubsetOptions {
    registered_runs: Option<[u8; 32]>,
    tabular: bool,
    freeze_regular: bool,
    ligatures: Ligatures,
}

trait CacheKeyRef {
    fn parts(&self) -> (usize, usize, SubsetOptions, [u64; 2], &[char]);
}

impl PartialEq for dyn CacheKeyRef + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn CacheKeyRef + '_ {}

impl Hash for dyn CacheKeyRef + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

#[derive(Clone)]
struct CacheKey {
    data_address: usize,
    data_len: usize,
    options: SubsetOptions,
    ascii_mask: [u64; 2],
    non_ascii: Arc<[char]>,
}

impl CacheKeyRef for CacheKey {
    fn parts(&self) -> (usize, usize, SubsetOptions, [u64; 2], &[char]) {
        (
            self.data_address,
            self.data_len,
            self.options,
            self.ascii_mask,
            &self.non_ascii,
        )
    }
}

impl PartialEq for CacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for CacheKey {}

impl Hash for CacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

impl<'a> Borrow<dyn CacheKeyRef + 'a> for CacheKey {
    fn borrow(&self) -> &(dyn CacheKeyRef + 'a) {
        self
    }
}

struct LookupKey<'a> {
    data_address: usize,
    data_len: usize,
    options: SubsetOptions,
    ascii_mask: [u64; 2],
    non_ascii: &'a [char],
}

impl CacheKeyRef for LookupKey<'_> {
    fn parts(&self) -> (usize, usize, SubsetOptions, [u64; 2], &[char]) {
        (
            self.data_address,
            self.data_len,
            self.options,
            self.ascii_mask,
            self.non_ascii,
        )
    }
}

/// A subset paired with its precomputed single-face FNV-1a hash state and
/// optional precomputed base64 payload so repeated renders skip both re-hashing and re-encoding.
/// When a subset fits in the cache budget on its own but adding a cached base64 copy would exceed
/// the budget, `base64` is left `None` so the subset bytes remain cached and are encoded on demand.
#[derive(Debug)]
struct EmbeddedSubset {
    bytes: Vec<u8>,
    base64: Option<String>,
    solo_weight: u16,
    solo_style: FontStyle,
    solo_hash: u64,
}

impl EmbeddedSubset {
    fn new(bytes: Vec<u8>, weight: u16, style: FontStyle, include_base64: bool) -> Self {
        let mut hasher = Fnv1a::new();
        hash_face_subset(&mut hasher, weight, style, bytes.as_slice());
        let base64 = include_base64
            .then(|| base64::engine::general_purpose::STANDARD.encode(bytes.as_slice()));
        Self {
            bytes,
            base64,
            solo_weight: weight,
            solo_style: style,
            solo_hash: hasher.finish(),
        }
    }
}

enum SubsetData {
    Uncached(Vec<u8>),
    Cached(Arc<EmbeddedSubset>),
}

impl SubsetData {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Uncached(bytes) => bytes,
            Self::Cached(entry) => entry.bytes.as_slice(),
        }
    }
}

struct CacheEntry {
    // A weak reference keeps the allocation identity unique without retaining the font bytes.
    _data: Option<std::sync::Weak<Vec<u8>>>,
    subset: Arc<EmbeddedSubset>,
    charge: usize,
    used: u64,
}

impl std::fmt::Debug for SubsetCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubsetCache").finish_non_exhaustive()
    }
}

// The shorthand keeps several renderers. Bound each one and also cap the number of hash entries.
// Reserve space for the maximum map allocation even after eviction, since HashMap retains capacity.
const CACHE_BUDGET: usize = 1024 * 1024 - 256 * 256;
const CACHE_ENTRIES: usize = 256;
// Accounts conservatively for the map bucket, Arc header and per-entry bookkeeping.
const ENTRY_OVERHEAD: usize = 256;

/// A browser font provided by the host for one measured design. The renderer never
/// fetches this URL. Supply the same design locally for measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontSource {
    /// Registered alias or default family name, matched without ASCII case differences.
    pub family: String,
    /// Numeric CSS weight, from 1 through 1000.
    pub weight: u16,
    /// Upright or italic design.
    pub style: FontStyle,
    /// Absolute HTTPS URL of the browser font.
    pub url: String,
}

thread_local! {
    static ACTIVE_CACHE: std::cell::RefCell<Option<Arc<SubsetCache>>> = const { std::cell::RefCell::new(None) };
    // None embeds fonts. Some(empty) names the faces without adding @font-face rules.
    static FONT_SOURCES: std::cell::RefCell<Option<Vec<FontSource>>> = const { std::cell::RefCell::new(None) };
}

/// Scopes validated font sources to one synchronous render, including nested renders and unwinding.
#[doc(hidden)]
pub fn with_font_output<T>(sources: Option<&[FontSource]>, render: impl FnOnce() -> T) -> T {
    struct Restore(Option<Vec<FontSource>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FONT_SOURCES.replace(self.0.take());
        }
    }
    let _restore = Restore(FONT_SOURCES.replace(sources.map(<[_]>::to_vec)));
    render()
}

/// Runs a render with its subset cache, restoring any outer scope on return or unwind.
#[doc(hidden)]
pub fn with_subset_cache<T>(cache: &Arc<SubsetCache>, render: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<SubsetCache>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE_CACHE.with(|active| *active.borrow_mut() = self.0.take());
        }
    }
    let previous = ACTIVE_CACHE.with(|active| active.borrow_mut().replace(cache.clone()));
    let _restore = Restore(previous);
    render()
}

/// The CSS bindings of one font family in one diagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedFamily {
    /// The family whose faces are embedded.
    pub family: FontFamily,
    /// The host-registered family name, or the default face identifier.
    pub source_name: String,
    /// The exact supplied design's weight. Default family groups use `None`.
    pub weight: Option<u16>,
    /// The exact supplied design's style. Default family groups use `None`.
    pub style: Option<FontStyle>,
    /// Identity of the supplied font file, distinguishing retained registry versions.
    pub data_fingerprint: Option<u64>,
    /// The family name the labels refer to, such as `fg-0123456789abcdef-sans`.
    pub name: String,
    /// The `font-family` value, or the scoped variable that holds it. The list starts with
    /// the quoted primary family, followed by the used fallback families in the order of
    /// [`crate::fallback_faces`], such as `"fg-0123456789abcdef-sans", "fg-fedcba9876543210-symbols"`.
    /// A browser then sets each character the first family lacks in the first fallback that has it,
    /// as [`crate::fallback_runs`] measured it.
    pub css_family: String,
    /// `@font-face` rules for embedded designs or host-provided browser fonts.
    /// Empty when the host already supplies the faces on the page.
    pub css: String,
    /// Stable supplied-face variables and their subset family lists, scoped by the SVG writer.
    pub variables: Vec<(String, String)>,
}

/// Collects the faces that `runs` use, in the order of [`FontFamily`]: sans first, then mono.
/// By default the CSS embeds each face and uses a deterministic name based on its subset.
/// Name-only output keeps the same face selection without creating subsets.
///
/// # Errors
///
/// Returns an error if a face cannot be parsed or subsetting fails.
pub fn embed_runs(runs: &[Run<'_, '_>]) -> Result<Vec<EmbeddedFamily>, TextError> {
    embed_with_figures(runs, false)
}

/// Retain the OpenType tabular figures used in chart columns.
///
/// # Errors
/// Returns the same errors as [embed_runs].
pub fn embed_with_figures(
    runs: &[Run<'_, '_>],
    tabular: bool,
) -> Result<Vec<EmbeddedFamily>, TextError> {
    let names_only = FONT_SOURCES.with_borrow(Option::is_some);
    let mut buckets = collect_face_buckets(runs, !names_only)?;
    let mut embedded = Vec::with_capacity(buckets.len());
    let mut primaries = Vec::with_capacity(buckets.len());
    let mut index = 0;
    while index < buckets.len() {
        let first = index;
        let primary = buckets[index].face;
        let mut jobs = Vec::new();
        while index < buckets.len()
            && same_family(primary, buckets[index].face)
            && (primary.family() != FontFamily::Registered
                || (primary.weight().css_value() == buckets[index].face.weight().css_value()
                    && primary.style() == buckets[index].face.style()))
        {
            let bucket = &mut buckets[index];
            let face = bucket.face;
            index += 1;
            if names_only {
                continue;
            }
            let mut ascii_mask = bucket.ascii_mask;
            let has_collapsed_ws =
                (ascii_mask[0] & ((1u64 << b'\n') | (1u64 << b'\r') | (1u64 << b'\t'))) != 0;
            if !bucket.non_ascii.is_empty() {
                bucket.non_ascii.sort_unstable();
                bucket.non_ascii.dedup();
            }
            if (ascii_mask[0] & (1u64 << b' ')) == 0 {
                let has_any = (ascii_mask[0] | ascii_mask[1]) != 0 || !bucket.non_ascii.is_empty();
                let all_uncovered = has_any
                    && face.meta().map_or(true, |meta| {
                        (ascii_mask[0] & meta.ascii_coverage[0]) == 0
                            && (ascii_mask[1] & meta.ascii_coverage[1]) == 0
                    })
                    && bucket
                        .non_ascii
                        .iter()
                        .all(|&character| !face.covers(character));
                if bucket.is_metric_only || has_collapsed_ws || all_uncovered {
                    ascii_mask[0] |= 1u64 << b' ';
                }
            }
            bucket.texts.sort_unstable();
            bucket.texts.dedup();
            jobs.push(SubsetJob {
                texts: std::mem::take(&mut bucket.texts),
                ligatures: bucket.ligatures,
                face,
                ascii_mask,
                non_ascii: std::mem::take(&mut bucket.non_ascii),
            });
        }
        let mut subsets = Vec::with_capacity(jobs.len());
        for job in &jobs {
            subsets.push((
                job.face,
                cached_subset_parts(
                    job.face,
                    job.ascii_mask,
                    &job.non_ascii,
                    tabular,
                    job.ligatures,
                    &job.texts,
                )?,
            ));
        }

        let (name, css) = if names_only {
            (
                primary.family_name().to_owned(),
                external_rules(&buckets[first..index]),
            )
        } else {
            let name = format!(
                "fg-{:016x}-{}",
                family_hash(&subsets),
                primary.family().css_suffix()
            );
            let rules: Vec<FaceRule<'_>> = subsets
                .iter()
                .map(|(face, data)| FaceRule {
                    family: &name,
                    weight: face.weight().css_value(),
                    style: face.style(),
                    source: face,
                    data,
                })
                .collect();
            let css = font_face_rules(&rules)?;
            (name, css)
        };

        primaries.push(primary);
        embedded.push(EmbeddedFamily {
            family: primary.family(),
            source_name: primary.family_name().to_owned(),
            data_fingerprint: primary.data_fingerprint(),
            weight: (primary.family() == FontFamily::Registered)
                .then(|| primary.weight().css_value()),
            style: (primary.family() == FontFamily::Registered).then(|| primary.style()),
            name,
            css_family: String::new(),
            css,
            variables: Vec::new(),
        });
    }
    let mut variables = std::collections::BTreeMap::new();
    for (index, &primary) in primaries.iter().enumerate() {
        // Bind host names only inside the stylesheet, never inside label attributes.
        // A selected fallback may also be the first family of the diagram's base style.
        if names_only && let Some(variable) = primary.css_variable() {
            variables.insert(variable.to_owned(), quoted_family(&embedded[index].name));
            embedded[index].css_family = format!("var({variable})");
            continue;
        }
        let mut css_family = String::with_capacity(embedded[index].name.len() + 2);
        push_quoted_css(&mut css_family, &embedded[index].name, false);
        if embedded[index].family == FontFamily::Registered {
            for fallback in primary.registered_fallbacks() {
                if let Some(family) = embedded
                    .iter()
                    .find(|family| matches_embedded(fallback, family))
                {
                    css_family.push_str(", ");
                    push_quoted_css(&mut css_family, &family.name, false);
                }
            }
        } else if matches!(embedded[index].family, FontFamily::Sans | FontFamily::Mono) {
            for fallback in [
                FontFamily::Arrows,
                FontFamily::TextSymbols,
                FontFamily::Emoji,
            ] {
                if let Some(family) = embedded.iter().find(|family| family.family == fallback) {
                    css_family.push_str(", ");
                    push_quoted_css(&mut css_family, &family.name, false);
                }
            }
        }
        embedded[index].css_family = css_family;
    }
    // Bind original requested faces, not only the stretches: all glyphs may have fallen back.
    for run in runs {
        let Some(variable) = run.face.css_variable() else {
            continue;
        };
        let mut names = String::new();
        for face in std::iter::once(run.face)
            .chain(run.face.registered_fallbacks().iter().map(AsRef::as_ref))
        {
            if let Some(family) = embedded
                .iter()
                .find(|family| matches_embedded(face, family))
            {
                if !names.is_empty() {
                    names.push_str(", ");
                }
                push_quoted_css(&mut names, &family.name, false);
            }
        }
        variables.insert(variable.to_owned(), names);
    }
    // A code span's run refers to the default mono family by a variable, since the text around it
    // takes the diagram's text family.
    if runs.iter().any(|run| run.face.is_code())
        && let Some(mono) = embedded
            .iter()
            .find(|family| family.family == FontFamily::Mono)
    {
        variables.insert(
            crate::fonts::CODE_VARIABLE.to_owned(),
            mono.css_family.clone(),
        );
    }
    if let Some(first) = embedded.first_mut() {
        first.variables = variables.into_iter().collect();
    }
    Ok(embedded)
}

/// The selected designs are in stable order, independent of the host source list.
fn external_rules(buckets: &[FaceBucket<'_, '_>]) -> String {
    FONT_SOURCES.with_borrow(|sources| {
        let mut css = String::new();
        for bucket in buckets {
            let face = bucket.face;
            let Some(source) = sources
                .as_deref()
                .unwrap_or_default()
                .iter()
                .find(|source| {
                    source.url.starts_with("https://")
                        && source.family.eq_ignore_ascii_case(face.family_name())
                        && source.weight == face.weight().css_value()
                        && source.style == face.style()
                })
            else {
                continue;
            };
            css.push_str("@font-face{font-family:");
            push_quoted_css(&mut css, face.family_name(), false);
            let _ = write!(
                css,
                ";font-weight:{};font-style:{};src:url(",
                source.weight,
                source.style.css_keyword(),
            );
            push_quoted_css(&mut css, &source.url, true);
            css.push_str(")}");
        }
        css
    })
}

/// Quote a family as a single CSS string. Hex escapes keep punctuation, controls and XML
/// delimiters inert even when the SVG is inlined in HTML. The space terminates each escape.
fn quoted_family(name: &str) -> String {
    let mut quoted = String::with_capacity(name.len() + 2);
    push_quoted_css(&mut quoted, name, false);
    quoted
}

fn push_quoted_css(quoted: &mut String, name: &str, url: bool) {
    quoted.push('"');
    for c in name.chars() {
        if c.is_alphanumeric()
            || matches!(c, ' ' | '-' | '_')
            || (url && ".~:/?#[]@!$*+,=%".contains(c))
        {
            quoted.push(c);
        } else {
            let _ = write!(quoted, "\\{:x} ", c as u32);
        }
    }
    quoted.push('"');
}

/// Per-face character coverage accumulated in a single pass over fallback runs.
struct FaceBucket<'t, 'f> {
    texts: Vec<&'t str>,
    face: &'f Face,
    ascii_mask: [u64; 2],
    non_ascii: Vec<char>,
    is_metric_only: bool,
    ligatures: Ligatures,
}

fn cmp_ascii_case_insensitive(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(b.bytes().map(|byte| byte.to_ascii_lowercase()))
}

fn collect_face_buckets<'t, 'f>(
    runs: &[Run<'t, 'f>],
    collect_chars: bool,
) -> Result<Vec<FaceBucket<'t, 'f>>, TextError> {
    let mut buckets: Vec<FaceBucket<'t, 'f>> = Vec::with_capacity(4);
    for run in runs {
        for_each_fallback_run::<TextError>(*run, |stretch| {
            let bucket = if let Some(existing) = buckets.iter_mut().find(|bucket| {
                if collect_chars && stretch.face.family() == FontFamily::Sans {
                    bucket.face.family() == FontFamily::Sans
                        && bucket.face.style() == stretch.face.style()
                } else {
                    same_face(bucket.face, stretch.face)
                }
            }) {
                // One default Sans subset per slant. Any non-default weight requires
                // the variable file. Pick the same representative in either run order.
                if stretch.face.family() == FontFamily::Sans
                    && stretch.face.weight().css_value() != 400
                    && (existing.face.weight().css_value() == 400
                        || stretch.face.weight().css_value() < existing.face.weight().css_value())
                {
                    existing.face = stretch.face;
                }
                existing
            } else {
                buckets.push(FaceBucket {
                    texts: Vec::new(),
                    face: stretch.face,
                    ligatures: Ligatures::default(),
                    ascii_mask: [0; 2],
                    non_ascii: Vec::new(),
                    is_metric_only: false,
                });
                let last = buckets.len() - 1;
                &mut buckets[last]
            };
            if collect_chars {
                if stretch.face.family() == FontFamily::Sans && stretch.text.contains('f') {
                    bucket.ligatures.include(stretch)?;
                } else if stretch.face.family() == FontFamily::Registered
                    && !stretch.text.is_empty()
                {
                    bucket.texts.push(stretch.text);
                }
                let mut ascii = true;
                for b in stretch.text.bytes() {
                    if b.is_ascii() {
                        bucket.ascii_mask[usize::from(b >> 6)] |= 1u64 << (b & 63);
                    } else {
                        ascii = false;
                    }
                }
                if !ascii {
                    let characters = stretch.text.chars();
                    bucket
                        .non_ascii
                        .extend(characters.filter(|ch| !ch.is_ascii()));
                }
            }
            Ok(())
        })?;
    }
    // SVG line boxes use the first family's metrics even when every character falls back.
    // Keep supplied primary faces in the cascade; a space gives the metrics-only subset a cmap.
    for run in runs {
        if run.face.family() == FontFamily::Registered
            && !buckets.iter().any(|drawn| same_face(run.face, drawn.face))
        {
            buckets.push(FaceBucket {
                texts: Vec::new(),
                face: run.face,
                ligatures: Ligatures::default(),
                ascii_mask: [0; 2],
                non_ascii: Vec::new(),
                is_metric_only: true,
            });
        }
    }
    buckets.sort_by(|a, b| {
        let fa = a.face;
        let fb = b.face;
        family_order(fa.family())
            .cmp(&family_order(fb.family()))
            .then_with(|| {
                if fa.family() == FontFamily::Registered && fb.family() == FontFamily::Registered {
                    cmp_ascii_case_insensitive(fa.family_name(), fb.family_name())
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| fa.weight().css_value().cmp(&fb.weight().css_value()))
            .then_with(|| {
                let sa = u8::from(fa.style() == FontStyle::Italic);
                let sb = u8::from(fb.style() == FontStyle::Italic);
                sa.cmp(&sb)
            })
    });
    for pair in buckets.windows(2) {
        let a = pair[0].face;
        let b = pair[1].face;
        if same_family(a, b)
            && a.weight().css_value() == b.weight().css_value()
            && a.style() == b.style()
        {
            return Err(TextError::Registration(format!(
                "cannot embed different font data for family {:?}, weight {}, style {} in one SVG",
                a.family_name(),
                a.weight().css_value(),
                a.style().css_keyword()
            )));
        }
    }
    Ok(buckets)
}

struct SubsetJob<'t, 'f> {
    texts: Vec<&'t str>,
    ligatures: Ligatures,
    face: &'f Face,
    ascii_mask: [u64; 2],
    non_ascii: Vec<char>,
}

/// The subset of `face` to the characters of `text`, with the default layout features, the legacy
/// `kern` table and no hinting.
///
/// # Errors
///
/// Returns an error if the face cannot be parsed or subsetting fails.
pub fn subset_face(face: &Face, text: &str) -> Result<Vec<u8>, TextError> {
    let characters: BTreeSet<char> = text.chars().collect();
    subset_characters(face, &characters)
}

fn matches_embedded(face: &Face, family: &EmbeddedFamily) -> bool {
    family.family == face.family()
        && (face.family() != FontFamily::Registered
            || (family.source_name.eq_ignore_ascii_case(face.family_name())
                && family.data_fingerprint == face.data_fingerprint()
                && family.weight == Some(face.weight().css_value())
                && family.style == Some(face.style())))
}

fn same_face(a: &Face, b: &Face) -> bool {
    std::ptr::eq(a, b)
        || (same_family(a, b)
            && a.weight().css_value() == b.weight().css_value()
            && a.style() == b.style()
            && (std::ptr::eq(a.data(), b.data()) || a.data() == b.data()))
}

fn same_family(a: &Face, b: &Face) -> bool {
    a.family() == b.family()
        && (a.family() != FontFamily::Registered
            || a.family_name().eq_ignore_ascii_case(b.family_name()))
}

fn family_order(family: FontFamily) -> u8 {
    match family {
        FontFamily::Sans => 0,
        FontFamily::Mono => 1,
        FontFamily::Arrows => 2,
        FontFamily::TextSymbols => 3,
        FontFamily::Emoji => 4,
        FontFamily::Registered => 5,
    }
}

/// The white space that SVG text collapses: the browser draws each run of it as one space, so a
/// text with a line break or a tab needs the space glyph even when it has no space of its own.
const COLLAPSED_WHITE_SPACE: [char; 3] = ['\n', '\r', '\t'];

#[cfg(test)]
fn cached_subset(face: &Face, characters: &[char]) -> Result<SubsetData, TextError> {
    let mut ascii_mask = [0u64; 2];
    let mut non_ascii = Vec::new();
    for &ch in characters {
        if ch.is_ascii() {
            let b = ch as u8;
            ascii_mask[(b >> 6) as usize] |= 1u64 << (b & 63);
        } else {
            non_ascii.push(ch);
        }
    }
    cached_subset_parts(
        face,
        ascii_mask,
        &non_ascii,
        false,
        Ligatures::default(),
        &[],
    )
}

fn cached_subset_parts(
    face: &Face,
    ascii_mask: [u64; 2],
    non_ascii: &[char],
    tabular: bool,
    ligatures: Ligatures,
    texts: &[&str],
) -> Result<SubsetData, TextError> {
    let cache = ACTIVE_CACHE.with(|active| active.borrow().clone());
    let options = SubsetOptions {
        registered_runs: cache
            .as_ref()
            .and_then(|_| ligatures::cache_key(face, texts)),
        ligatures,
        tabular,
        freeze_regular: face.family() == FontFamily::Sans && face.weight().css_value() == 400,
    };
    let Some(cache) = cache else {
        return subset_character_parts(face, ascii_mask, non_ascii, options, texts)
            .map(SubsetData::Uncached);
    };
    let (data_address, data_len) = face.data.identity();
    let lookup = LookupKey {
        data_address,
        data_len,
        options,
        ascii_mask,
        non_ascii,
    };
    // A base64 copy saves an encode on a hit, but evicting another subset to
    // store it costs a fresh subset operation. Use only spare space for copies.
    // Concurrent renders can change this estimate. Insertion checks the live budget.
    let remaining = {
        let mut state = cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.clock = state.clock.wrapping_add(1);
        let now = state.clock;
        if let Some(entry) = state.entries.get_mut(&lookup as &dyn CacheKeyRef) {
            entry.used = now;
            return Ok(SubsetData::Cached(Arc::clone(&entry.subset)));
        }
        CACHE_BUDGET.saturating_sub(state.bytes)
    };
    let mut subset_bytes = subset_character_parts(face, ascii_mask, non_ascii, options, texts)?;
    // Discard the subset writer's spare capacity before charging the cache.
    subset_bytes.shrink_to_fit();
    let base_charge = ENTRY_OVERHEAD
        .saturating_add(std::mem::size_of_val(non_ascii))
        .saturating_add(subset_bytes.capacity());
    if base_charge > CACHE_BUDGET {
        return Ok(SubsetData::Uncached(subset_bytes));
    }
    let estimated_base64 = base64::encoded_len(subset_bytes.len(), true).unwrap_or(usize::MAX);
    let include_base64 = base_charge.saturating_add(estimated_base64) <= remaining;
    let subset = Arc::new(EmbeddedSubset::new(
        subset_bytes,
        face.weight().css_value(),
        face.style(),
        include_base64,
    ));
    let charge = ENTRY_OVERHEAD
        .saturating_add(std::mem::size_of_val(non_ascii))
        .saturating_add(subset.bytes.capacity())
        .saturating_add(subset.base64.as_ref().map_or(0, String::capacity));
    if charge <= CACHE_BUDGET {
        let key = CacheKey {
            data_address,
            data_len,
            options,
            ascii_mask,
            non_ascii: Arc::from(non_ascii),
        };
        let mut state = cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.insert(
            key,
            CacheEntry {
                _data: face.data.owner(),
                subset: Arc::clone(&subset),
                charge,
                used: 0,
            },
        );
    }
    Ok(SubsetData::Cached(subset))
}

/// Static `skera` plan sets reused across every font subset call.
struct StaticPlanSets {
    empty_gids: IntSet<read_fonts::types::GlyphId>,
    scripts: IntSet<Tag>,
    features: IntSet<Tag>,
    languages: IntSet<u16>,
    no_tables: IntSet<Tag>,
    embed_name_ids: IntSet<NameId>,
}

static PLAN_SETS: LazyLock<StaticPlanSets> = LazyLock::new(|| {
    let mut scripts = IntSet::empty();
    scripts.invert();
    let mut features = IntSet::empty();
    features.extend(DEFAULT_LAYOUT_FEATURES.iter().copied());
    let mut languages = IntSet::empty();
    languages.insert(0x0409);
    let mut embed_name_ids = IntSet::empty();
    embed_name_ids.insert_range(NameId::from(0)..=NameId::from(6));
    StaticPlanSets {
        empty_gids: IntSet::empty(),
        scripts,
        features,
        languages,
        no_tables: IntSet::empty(),
        embed_name_ids,
    }
});

fn subset_character_parts(
    face: &Face,
    ascii_mask: [u64; 2],
    non_ascii: &[char],
    options: SubsetOptions,
    texts: &[&str],
) -> Result<Vec<u8>, TextError> {
    let mut unicodes = IntSet::empty();
    for (word_idx, &word) in ascii_mask.iter().enumerate() {
        let mut rem = word;
        let base = (word_idx as u32) << 6;
        while rem != 0 {
            let bit = rem.trailing_zeros();
            rem &= rem - 1;
            unicodes.insert(base + bit);
        }
    }
    for &character in non_ascii {
        unicodes.insert(u32::from(character));
    }
    if (ascii_mask[0] & ((1u64 << b'\n') | (1u64 << b'\r') | (1u64 << b'\t'))) != 0 {
        unicodes.insert(u32::from(' '));
    }
    let source = if options.freeze_regular {
        crate::webfont::regular(face)?
    } else {
        face.data()
    };
    let filtered;
    let source = if !options.ligatures.is_empty() {
        filtered = options.ligatures.filter(source)?;
        &filtered
    } else {
        source
    };
    let (bytes, plan) = subset_data(
        source,
        &unicodes,
        &PLAN_SETS.embed_name_ids,
        options.tabular,
        face.family() != FontFamily::Sans || !options.ligatures.is_empty(),
    )?;
    if face.family() == FontFamily::Sans {
        crate::webfont::encode(&bytes)
    } else if !texts.is_empty() {
        Ok(
            ligatures::optimize(face, texts, &bytes, &plan, &unicodes, options.tabular)
                .unwrap_or(bytes),
        )
    } else {
        Ok(bytes)
    }
}

fn subset_characters(face: &Face, characters: &BTreeSet<char>) -> Result<Vec<u8>, TextError> {
    let mut unicodes = IntSet::empty();
    for character in characters {
        unicodes.insert(u32::from(*character));
    }
    if COLLAPSED_WHITE_SPACE
        .iter()
        .any(|character| characters.contains(character))
    {
        unicodes.insert(u32::from(' '));
    }
    subset_data(
        face.data(),
        &unicodes,
        &PLAN_SETS.embed_name_ids,
        false,
        true,
    )
    .map(|(bytes, _)| bytes)
}

/// Cuts a font file to the characters given, for the default faces (the cut `cut_font` names).
///
/// The cut keeps the name records 0 to 6, 13 and 14 in English, the license records included, and
/// otherwise the plan of [`subset_face`]: every script, the default layout features, the legacy
/// `kern` table, the color tables (COLR, CPAL) and no hinting.
///
/// # Errors
///
/// Returns an error if `data` does not parse as a font or subsetting fails.
pub fn cut_font(
    data: &[u8],
    characters: impl IntoIterator<Item = char>,
) -> Result<Vec<u8>, TextError> {
    cut_font_iter(data, &mut characters.into_iter())
}

fn cut_font_iter(
    data: &[u8],
    characters: &mut dyn Iterator<Item = char>,
) -> Result<Vec<u8>, TextError> {
    let mut unicodes = IntSet::empty();
    for character in characters {
        unicodes.insert(u32::from(character));
    }
    let mut name_ids = IntSet::empty();
    name_ids.insert_range(NameId::from(0)..=NameId::from(6));
    name_ids.insert(NameId::from(13));
    name_ids.insert(NameId::from(14));
    subset_data(data, &unicodes, &name_ids, false, true).map(|(bytes, _)| bytes)
}

fn layout_features(tabular: bool) -> &'static IntSet<Tag> {
    static TABULAR: LazyLock<IntSet<Tag>> = LazyLock::new(|| {
        let mut features = PLAN_SETS.features.clone();
        features.insert(Tag::new(b"tnum"));
        features
    });
    if tabular {
        &TABULAR
    } else {
        &PLAN_SETS.features
    }
}

/// The subset of font `data` to `unicodes`, with the plan the embedded subsets and the default cuts
/// share: every script, the default layout features, the legacy `kern` table and no hinting.
fn subset_data(
    data: &[u8],
    unicodes: &IntSet<u32>,
    name_ids: &IntSet<NameId>,
    tabular: bool,
    keep_liga: bool,
) -> Result<(Vec<u8>, Plan), TextError> {
    let font = FontRef::new(data).map_err(|_| TextError::InvalidFont)?;
    if font.table_data(Tag::new(b"SVG ")).is_some() {
        return Err(TextError::Registration(
            "OpenType-SVG fonts are not supported".into(),
        ));
    }
    let sets = &*PLAN_SETS;
    let mut features = layout_features(tabular);
    let mut without_liga;
    if !keep_liga && unicodes.contains(u32::from('f')) {
        without_liga = features.clone();
        without_liga.remove(Tag::new(b"liga"));
        features = &without_liga;
    }
    let plan = Plan::new(
        &sets.empty_gids,
        unicodes,
        &font,
        SubsetFlags::SUBSET_FLAGS_NO_HINTING,
        &sets.no_tables,
        &sets.scripts,
        features,
        name_ids,
        &sets.languages,
    );
    apply_plan(&font, &plan).map(|bytes| (bytes, plan))
}

fn apply_plan(font: &FontRef<'_>, plan: &Plan) -> Result<Vec<u8>, TextError> {
    subset_font(font, plan)
        .map_err(|error| TextError::Subset(error.to_string()))
        .and_then(|subset| crate::kern::restore(font, subset, plan))
}

/// Hash each face's weight, style, subset length and subset bytes in stable order.
fn family_hash(subsets: &[(&Face, SubsetData)]) -> u64 {
    let mut hasher = Fnv1a::new();
    for (index, (face, data)) in subsets.iter().enumerate() {
        let weight = face.weight().css_value();
        let style = face.style();
        if index == 0
            && let SubsetData::Cached(entry) = data
            && entry.solo_weight == weight
            && entry.solo_style == style
        {
            hasher = Fnv1a::from_state(entry.solo_hash);
            continue;
        }
        hash_face_subset(&mut hasher, weight, style, data.as_bytes());
    }
    hasher.finish()
}

fn hash_face_subset(hasher: &mut Fnv1a, weight: u16, style: FontStyle, data: &[u8]) {
    hasher.update(&weight.to_le_bytes());
    hasher.update_byte(match style {
        FontStyle::Normal => 0,
        FontStyle::Italic => 1,
    });
    hasher.update(&(data.len() as u64).to_le_bytes());
    hasher.update(data);
}

/// Streaming 64-bit FNV-1a. It is deterministic on every platform and needs no dependency. It is not
/// a cryptographic hash: a collision would only mix two subsets under one name, and the name is not
/// a security boundary.
pub(crate) struct Fnv1a(u64);

impl Fnv1a {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    pub(crate) const fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    pub(crate) const fn from_state(state: u64) -> Self {
        Self(state)
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(Self::PRIME);
        }
    }

    pub(crate) fn update_byte(&mut self, byte: u8) {
        self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(Self::PRIME);
    }

    pub(crate) const fn finish(self) -> u64 {
        self.0
    }
}

/// 64-bit FNV-1a over a contiguous slice.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv1a::new();
    hasher.update(bytes);
    hasher.finish()
}

/// One `@font-face` rule: its family, the weight and style it declares,
/// and the subset of `source` it serves.
struct FaceRule<'a> {
    family: &'a str,
    weight: u16,
    style: FontStyle,
    source: &'a Face,
    data: &'a SubsetData,
}

fn font_face_rules(rules: &[FaceRule<'_>]) -> Result<String, TextError> {
    let variations: Vec<&str> = rules
        .iter()
        .map(|rule| variation_settings(rule.source))
        .collect::<Result<_, _>>()?;
    let mut capacity = 0usize;
    for (rule, &variations) in rules.iter().zip(&variations) {
        let encoded_len = match rule.data {
            SubsetData::Cached(entry) => entry.base64.as_ref().map_or_else(
                || base64::encoded_len(entry.bytes.len(), true).unwrap_or(0),
                String::len,
            ),
            SubsetData::Uncached(bytes) => base64::encoded_len(bytes.len(), true).unwrap_or(0),
        };
        capacity = capacity
            .saturating_add(96)
            .saturating_add(rule.family.len())
            .saturating_add(variations.len())
            .saturating_add(encoded_len);
    }
    let mut css = String::with_capacity(capacity);
    for (rule, &variations) in rules.iter().zip(&variations) {
        let format = if rule.data.as_bytes().starts_with(b"wOF2") {
            "woff2"
        } else if rule.data.as_bytes().starts_with(b"OTTO") {
            "otf"
        } else {
            "ttf"
        };
        let _ = write!(
            css,
            "@font-face{{font-family:\"{}\";font-weight:{};font-style:{};{variations}src:url(data:font/{format};base64,",
            rule.family,
            if rule.source.family() == FontFamily::Sans && rule.weight != 400 {
                "300 700".to_owned()
            } else {
                rule.weight.to_string()
            },
            rule.style.css_keyword(),
        );
        match rule.data {
            SubsetData::Cached(entry) => {
                if let Some(encoded) = &entry.base64 {
                    css.push_str(encoded);
                } else {
                    base64::engine::general_purpose::STANDARD
                        .encode_string(entry.bytes.as_slice(), &mut css);
                }
            }
            SubsetData::Uncached(bytes) => {
                base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut css);
            }
        }
        css.push_str(")}");
    }
    Ok(css)
}

/// Match shaping in the browser, including axes like optical size that CSS may adjust.
fn variation_settings(face: &Face) -> Result<&str, TextError> {
    // Default Sans has just one axis. Let each label's CSS weight select it.
    if face.family() == FontFamily::Sans {
        return Ok("");
    }
    face.meta()?
        .variation_settings
        .as_deref()
        .ok_or(TextError::InvalidFont)
}

/// Parses the `fvar` axis settings once per face; `None` signals an invalid `fvar` table.
pub(crate) fn parse_variation_settings(font: &FontRef<'_>, weight: u16) -> Option<String> {
    if font.table_data(Tag::new(b"fvar")).is_none() {
        return Some(String::new());
    }
    let fvar = font.fvar().ok()?;
    let axes = fvar.axes().ok()?;
    let mut settings = Vec::new();
    for axis in axes {
        let mut tag = String::new();
        for byte in axis.axis_tag().to_be_bytes() {
            if !(0x20..=0x7e).contains(&byte) {
                return None;
            }
            if byte == b'"' || byte == b'\\' {
                let _ = write!(tag, "\\{byte:02x} ");
            } else {
                tag.push(char::from(byte));
            }
        }
        let value = if tag == "wght" {
            f64::from(weight)
                .max(axis.min_value().to_f64())
                .min(axis.max_value().to_f64())
        } else {
            axis.default_value().to_f64()
        };
        settings.push(format!("\"{tag}\" {value}"));
    }
    if settings.is_empty() {
        Some(String::new())
    } else {
        Some(format!("font-variation-settings:{};", settings.join(",")))
    }
}

#[cfg(test)]
mod selection_tests {
    #[test]
    fn axis_settings_preserve_optical_size_and_escape_custom_tags() {
        let mut bytes = include_bytes!("../tests/fixtures/Inter-DefaultAxes.ttf").to_vec();
        let settings =
            |data: &[u8]| super::parse_variation_settings(&super::FontRef::new(data).unwrap(), 575);
        let tag = bytes.windows(4).rposition(|w| w == b"opsz").unwrap();
        let original = settings(&bytes).unwrap();
        assert!(original.contains("\"opsz\" 14"));
        assert!(original.contains("\"wght\" 575"));
        bytes[tag] = b'"';
        assert!(settings(&bytes).unwrap().contains("\\22 psz"));
        bytes[tag] = 0;
        assert_eq!(settings(&bytes), None);
    }

    use super::collect_face_buckets;
    use crate::{FontRegistry, FontStyle, FontWeight, Run};

    #[test]
    fn selection_preserves_fallback_stretches_and_primary_line_metrics() {
        let mut registry = FontRegistry::new();
        let fonts = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/defaults/fonts/"
        );
        for (name, file) in [
            ("primary", "FerriguraSans-Variable.ttf"),
            ("arrows", "NotoSansMath-Regular-Arrows.ttf"),
        ] {
            registry
                .register_file(
                    name,
                    format!("{fonts}{file}"),
                    FontWeight::Normal,
                    FontStyle::Normal,
                )
                .unwrap();
        }
        registry.set_fallbacks(["arrows"]);
        let primary = registry
            .resolve("primary", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let runs = [Run {
            text: "↨",
            face: &primary,
        }];
        let buckets = collect_face_buckets(&runs, true).unwrap();
        assert_eq!(buckets.len(), 2);
        let arrows = buckets
            .iter()
            .find(|bucket| bucket.face.family_name() == "arrows")
            .unwrap();
        assert!(!arrows.is_metric_only);
        assert_eq!(arrows.non_ascii, vec!['↨']);
        let primary_bucket = buckets
            .iter()
            .find(|bucket| bucket.face.family_name() == "primary")
            .unwrap();
        assert!(primary_bucket.is_metric_only);
        assert_eq!(primary_bucket.ascii_mask, [0; 2]);
        assert!(primary_bucket.non_ascii.is_empty());
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use crate::defaults::fixture_face;
    use crate::{FontFamily, FontStyle, FontWeight, Run};

    fn regular() -> &'static Face {
        fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal)
    }
    fn bold() -> &'static Face {
        fixture_face(FontFamily::Sans, FontWeight::Bold, FontStyle::Normal)
    }
    fn italic() -> &'static Face {
        fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Italic)
    }

    #[test]
    fn subset_cache_keys_include_ligatures_and_tabular_figures() {
        let cache = Arc::new(SubsetCache::default());
        let render = |text, tabular| {
            let runs = [Run {
                text,
                face: regular(),
            }];
            with_subset_cache(&cache, || embed_with_figures(&runs, tabular).unwrap())
        };
        let plain = render("if18", false);
        let joined = render("fi18", false);
        let column = render("fi18", true);
        assert_ne!(plain, joined);
        assert_ne!(joined, column);
        assert_eq!(render("18fifi", true), column);
        assert_eq!(render("18if", false), plain);
        assert_eq!(cache.0.lock().unwrap().entries.len(), 3);
    }

    #[test]
    fn unavailable_ligature_data_fails_before_caching() {
        let mut invalid = regular().clone();
        invalid.font = std::sync::OnceLock::new();
        invalid.data = crate::fonts::FontData::Default(usize::MAX);
        assert_eq!(
            embed_runs(&[Run {
                text: "fi",
                face: &invalid
            }]),
            Err(TextError::InvalidFont)
        );
        // A variable instance can still be shaped after its source data goes missing.
        let mut variable = bold().clone();
        variable.font().unwrap();
        variable.data = crate::fonts::FontData::Default(usize::MAX);
        let cache = Arc::new(SubsetCache::default());
        with_subset_cache(&cache, || {
            assert_eq!(
                embed_runs(&[Run {
                    text: "fi",
                    face: &variable
                }]),
                Err(TextError::InvalidFont)
            );
            assert!(cache.0.lock().unwrap().entries.is_empty());
        });
    }

    #[test]
    fn unavailable_regular_data_does_not_poison_the_static_subset() {
        let mut invalid = regular().clone();
        // A parsed shaper alone cannot supply the source tables for a subset.
        invalid.font().unwrap();
        invalid.meta = crate::fonts::SharedFaceMeta::new();
        invalid.data = crate::fonts::FontData::Default(usize::MAX);
        assert_eq!(
            crate::missing::notdef_font_css(&invalid),
            Err(TextError::InvalidFont)
        );
        assert!(matches!(
            invalid.font_and_meta(),
            Err(TextError::InvalidFont)
        ));
        assert!(matches!(
            cached_subset(&invalid, &['a']),
            Err(TextError::InvalidFont)
        ));
        assert!(cached_subset(regular(), &['a']).is_ok());
    }

    #[test]
    fn only_variable_weights_share_cached_sans_bytes() {
        let cache = Arc::new(SubsetCache::default());
        let medium = fixture_face(FontFamily::Sans, FontWeight::Number(575), FontStyle::Normal);
        with_subset_cache(&cache, || {
            let subset = |face| cached_entry(cached_subset(face, &['A', 'V']).unwrap()).unwrap();
            let fixed = subset(regular());
            let variable = subset(medium);
            assert_ne!(fixed.bytes, variable.bytes);
            assert!(Arc::ptr_eq(&variable, &subset(bold())));
            assert!(Arc::ptr_eq(&fixed, &subset(regular())));
        });
    }

    fn cached_entry(data: SubsetData) -> Option<Arc<EmbeddedSubset>> {
        match data {
            SubsetData::Cached(entry) => Some(entry),
            SubsetData::Uncached(_) => None,
        }
    }

    #[test]
    fn name_only_skips_subset_cache_and_restores_nested_output_modes() {
        let cache = Arc::new(SubsetCache::default());
        assert!(format!("{cache:?}").contains("SubsetCache"));
        assert!(cached_entry(SubsetData::Uncached(Vec::new())).is_none());
        let runs = [Run {
            text: "Hello",
            face: regular(),
        }];
        with_subset_cache(&cache, || {
            with_font_output(Some(&[]), || {
                let named = embed_runs(&runs).unwrap();
                assert!(named[0].css.is_empty());
                assert_eq!(named[0].name, "Ferrigura Sans");
                assert!(cache.0.lock().unwrap().entries.is_empty());
                with_font_output(None, || {
                    assert!(!embed_runs(&runs).unwrap()[0].css.is_empty());
                });
                let _ =
                    std::panic::catch_unwind(|| with_font_output(None, || panic!("test unwind")));
                assert_eq!(embed_runs(&runs).unwrap(), named);
            });
            assert!(!embed_runs(&runs).unwrap()[0].css.is_empty());
        });
    }

    #[test]
    fn a_subset_cannot_supply_a_css_rule_for_an_unresolved_face() {
        let unresolved = crate::face(
            FontFamily::Registered,
            FontWeight::Normal,
            FontStyle::Normal,
        );
        let data = cached_subset(regular(), &['0', '1']).unwrap();
        let rule = FaceRule {
            family: "numbers",
            weight: 600,
            style: FontStyle::Normal,
            source: unresolved,
            data: &data,
        };
        assert_eq!(font_face_rules(&[rule]), Err(TextError::InvalidFont));
    }

    #[test]
    fn tabular_figures_have_their_own_subset_and_equal_advances() {
        let cache = Arc::new(SubsetCache::default());
        let runs = [Run {
            text: "018",
            face: regular(),
        }];
        let width = |s| crate::measure::tabular_width(regular(), s, 14.0).unwrap();
        assert_eq!(width("111"), width("808"));
        let uncached = embed_with_figures(&runs, true).unwrap();
        with_subset_cache(&cache, || {
            let plain = embed_runs(&runs).unwrap();
            let columns = embed_with_figures(&runs, true).unwrap();
            assert_eq!(uncached, columns);
            assert_ne!(plain, columns);
            assert_eq!(plain, embed_runs(&runs).unwrap());
            assert_eq!(columns, embed_with_figures(&runs, true).unwrap());
        });
    }

    #[test]
    fn cache_preserves_output_and_normalizes_effective_characters() {
        let cache = Arc::new(SubsetCache::default());
        for text in ["", "a\nb", "a\n b", "↨", "Hello"] {
            let runs = [Run {
                text,
                face: regular(),
            }];
            let expected = embed_runs(&runs).unwrap();
            let actual = with_subset_cache(&cache, || embed_runs(&runs).unwrap());
            assert_eq!(expected, actual);
        }
        let state = cache.0.lock().unwrap();
        // The two newline inputs have the same effective Unicode set.
        assert_eq!(state.entries.len(), 4);
        assert!(state.bytes <= CACHE_BUDGET);
    }

    #[test]
    fn cache_distinguishes_font_data_and_stays_bounded() {
        let cache = Arc::new(SubsetCache::default());
        with_subset_cache(&cache, || {
            for n in 0..300 {
                let text = format!("A{n}{}", char::from_u32(0x1000 + n).unwrap());
                for face in [regular(), bold()] {
                    let runs = [Run { text: &text, face }];
                    assert_eq!(embed_runs(&runs).unwrap(), embed_without_cache(&runs));
                }
            }
        });
        let state = cache.0.lock().unwrap();
        assert!(state.entries.len() <= CACHE_ENTRIES);
        assert!(state.bytes <= CACHE_BUDGET);
    }

    fn embed_without_cache(runs: &[Run<'_, '_>]) -> Vec<EmbeddedFamily> {
        let saved = ACTIVE_CACHE.with(|active| active.borrow_mut().take());
        let result = embed_runs(runs).unwrap();
        ACTIVE_CACHE.with(|active| *active.borrow_mut() = saved);
        result
    }

    #[test]
    fn streaming_fnv1a_matches_materialized_canonical_bytes() {
        let regular_bytes = subset_face(regular(), "Hello").unwrap();
        let bold_bytes = subset_face(bold(), "World").unwrap();
        let italic_bytes = subset_face(italic(), "Slant").unwrap();
        let materialize = |items: &[(&Face, &[u8])]| {
            let mut raw = Vec::new();
            for (face, bytes) in items {
                raw.extend_from_slice(&face.weight().css_value().to_le_bytes());
                raw.push(match face.style() {
                    FontStyle::Normal => 0,
                    FontStyle::Italic => 1,
                });
                raw.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
                raw.extend_from_slice(bytes);
            }
            fnv1a(&raw)
        };
        let expected_single = materialize(&[(regular(), &regular_bytes)]);
        let expected_multi = materialize(&[
            (regular(), &regular_bytes),
            (bold(), &bold_bytes),
            (italic(), &italic_bytes),
        ]);

        let uncached_single = [(regular(), SubsetData::Uncached(regular_bytes.clone()))];
        assert_eq!(family_hash(&uncached_single), expected_single);

        let cached_regular = Arc::new(EmbeddedSubset::new(
            regular_bytes.clone(),
            regular().weight().css_value(),
            regular().style(),
            true,
        ));
        let cached_bold = Arc::new(EmbeddedSubset::new(
            bold_bytes.clone(),
            bold().weight().css_value(),
            bold().style(),
            true,
        ));
        let cached_italic = Arc::new(EmbeddedSubset::new(
            italic_bytes.clone(),
            italic().weight().css_value(),
            italic().style(),
            true,
        ));
        let cached_single = [(regular(), SubsetData::Cached(Arc::clone(&cached_regular)))];
        assert_eq!(family_hash(&cached_single), expected_single);

        let uncached_multi = [
            (regular(), SubsetData::Uncached(regular_bytes)),
            (bold(), SubsetData::Uncached(bold_bytes)),
            (italic(), SubsetData::Uncached(italic_bytes)),
        ];
        assert_eq!(family_hash(&uncached_multi), expected_multi);

        let cached_multi = [
            (regular(), SubsetData::Cached(cached_regular)),
            (bold(), SubsetData::Cached(cached_bold)),
            (italic(), SubsetData::Cached(cached_italic)),
        ];
        assert_eq!(family_hash(&cached_multi), expected_multi);
    }

    #[test]
    fn cache_keeps_subsets_when_only_the_encoded_copy_would_evict_them() {
        let cache = Arc::new(SubsetCache::default());
        let chars = ['a', 'b', 'é'];
        let raw = cached_subset(regular(), &chars).unwrap();
        let raw = raw.as_bytes();
        let charge = ENTRY_OVERHEAD + std::mem::size_of_val(&['é'][..]) + raw.len();
        // Simulate a cache with exactly enough space for the raw payload.
        cache.0.lock().unwrap().bytes = CACHE_BUDGET - charge;
        with_subset_cache(&cache, || {
            let entry = cached_entry(cached_subset(regular(), &chars).unwrap())
                .expect("expected cached subset");
            assert!(entry.base64.is_none());
            assert_eq!(entry.bytes.as_slice(), raw);
            assert_eq!(cache.0.lock().unwrap().bytes, CACHE_BUDGET);
        });

        // Duplicate CacheState::insert is a no-op so concurrent writers never double-count bytes.
        let mut state = CacheState::default();
        let key = CacheKey {
            data_address: 1,
            data_len: 1,
            options: SubsetOptions {
                registered_runs: None,
                tabular: false,
                freeze_regular: false,
                ligatures: Ligatures::default(),
            },
            ascii_mask: [1, 0],
            non_ascii: Arc::from([]),
        };
        let subset = Arc::new(EmbeddedSubset::new(
            vec![0, 1],
            400,
            FontStyle::Normal,
            false,
        ));
        state.insert(
            key.clone(),
            CacheEntry {
                _data: None,
                subset: Arc::clone(&subset),
                charge: ENTRY_OVERHEAD,
                used: 0,
            },
        );
        state.insert(
            key,
            CacheEntry {
                _data: None,
                subset,
                charge: ENTRY_OVERHEAD,
                used: 0,
            },
        );
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.bytes, ENTRY_OVERHEAD);
    }

    #[test]
    fn subset_cache_hit_reuses_precomputed_payload() {
        let cache = Arc::new(SubsetCache::default());
        let mut chars: Vec<char> = "reuse".chars().collect();
        chars.sort_unstable();
        chars.dedup();
        with_subset_cache(&cache, || {
            let first = cached_entry(cached_subset(regular(), &chars).unwrap())
                .expect("expected cached payload");
            let second = cached_entry(cached_subset(regular(), &chars).unwrap())
                .expect("expected cached payload");
            assert!(Arc::ptr_eq(&first, &second));
            assert!(first.base64.as_deref().is_some_and(|b64| !b64.is_empty()));
        });
    }

    #[test]
    fn large_subset_without_cached_base64_still_renders_identical_rules() {
        let bytes = b"0001large-subset-payload".to_vec();
        let with_b64 = Arc::new(EmbeddedSubset::new(
            bytes.clone(),
            400,
            FontStyle::Normal,
            true,
        ));
        let without_b64 = Arc::new(EmbeddedSubset::new(bytes, 400, FontStyle::Normal, false));
        assert!(with_b64.base64.is_some());
        assert!(without_b64.base64.is_none());
        assert_eq!(with_b64.solo_hash, without_b64.solo_hash);
        let rule = |data: &SubsetData| -> String {
            font_face_rules(&[FaceRule {
                family: "fg-test-sans",
                weight: 400,
                style: FontStyle::Normal,
                source: regular(),
                data,
            }])
            .unwrap()
        };
        let css_with = rule(&SubsetData::Cached(with_b64));
        let css_without = rule(&SubsetData::Cached(without_b64));
        assert_eq!(css_with, css_without);
    }

    #[test]
    fn registered_faces_keep_aliases_and_do_not_pin_font_data() {
        use crate::FontRegistry;
        let cache = Arc::new(SubsetCache::default());
        let weak = {
            let mut registry = FontRegistry::new();
            let regular_arc = Arc::new(regular().data().to_vec());
            let weak = Arc::downgrade(&regular_arc);
            registry
                .register_shared(
                    "primary",
                    regular_arc,
                    FontWeight::Normal,
                    FontStyle::Normal,
                )
                .unwrap();
            registry
                .register(
                    "arrows",
                    fixture_face(FontFamily::Arrows, FontWeight::Normal, FontStyle::Normal)
                        .data()
                        .to_vec(),
                    FontWeight::Normal,
                    FontStyle::Normal,
                )
                .unwrap();
            registry.set_fallbacks(["arrows"]);
            let primary = registry
                .resolve("primary", FontWeight::Normal, FontStyle::Normal)
                .unwrap();
            for text in ["", "↨", "Hello ↨", "office ↨", "ff ffi fi"] {
                let runs = [Run {
                    text,
                    face: &primary,
                }];
                let expected = embed_runs(&runs).unwrap();
                assert_eq!(
                    with_subset_cache(&cache, || embed_runs(&runs).unwrap()),
                    expected
                );
            }
            weak
        };
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn scopes_restore_on_unwind_and_concurrent_renders_share_safely() {
        let cache = Arc::new(SubsetCache::default());
        let inner = Arc::new(SubsetCache::default());
        with_subset_cache(&cache, || {
            let _ =
                std::panic::catch_unwind(|| with_subset_cache(&inner, || panic!("test unwind")));
            ACTIVE_CACHE
                .with(|active| assert!(Arc::ptr_eq(active.borrow().as_ref().unwrap(), &cache)));
        });
        ACTIVE_CACHE.with(|active| assert!(active.borrow().is_none()));
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let cache = &cache;
                scope.spawn(move || {
                    with_subset_cache(cache, || {
                        let runs = [Run {
                            text: "concurrent",
                            face: regular(),
                        }];
                        for _ in 0..10 {
                            assert_eq!(embed_runs(&runs).unwrap(), embed_without_cache(&runs));
                        }
                    })
                });
            }
        });
        assert!(cache.0.lock().unwrap().bytes <= CACHE_BUDGET);
    }
}
