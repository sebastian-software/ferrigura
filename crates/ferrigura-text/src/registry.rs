//! Host-owned fonts, resolved by CSS family name, weight, and style.
//!
//! A resolved face owns its font bytes and fallback faces through [`Arc`]. Borrowing that face for
//! a [`crate::Run`] or [`crate::Word`] does not require a static font or keep the registry alive.

use crate::fast_hash::FastHashMap;
use std::borrow::{Borrow, Cow};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};

use crate::embed::Fnv1a;
use crate::fonts::{FaceMeta, FontData, SharedFaceMeta, style_fallback_key};
use crate::measure::ShapePlans;
use crate::{Face, FontFamily, FontStyle, FontWeight, TextError};

const MAX_RESOLVED_CACHE_ENTRIES: usize = 256;
const MAX_RESOLVED_CACHE_BYTES: usize = 16 * 1024;
const MAX_RESOLVED_KEY_BYTES: usize = 1024;
/// Maximum size of a single registered font file (16 MiB).
const MAX_FONT_BYTES: u64 = 16 * 1024 * 1024;

trait ResolveKeyRef {
    fn parts(&self) -> (&str, u16, FontStyle);
}

impl PartialEq for dyn ResolveKeyRef + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn ResolveKeyRef + '_ {}

impl Hash for dyn ResolveKeyRef + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (families, weight, style) = self.parts();
        families.hash(state);
        weight.hash(state);
        style.hash(state);
    }
}

struct ResolveKey {
    families: String,
    weight: u16,
    style: FontStyle,
}

impl ResolveKeyRef for ResolveKey {
    fn parts(&self) -> (&str, u16, FontStyle) {
        (&self.families, self.weight, self.style)
    }
}

impl PartialEq for ResolveKey {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for ResolveKey {}

impl Hash for ResolveKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (families, weight, style) = self.parts();
        families.hash(state);
        weight.hash(state);
        style.hash(state);
    }
}

impl<'a> Borrow<dyn ResolveKeyRef + 'a> for ResolveKey {
    fn borrow(&self) -> &(dyn ResolveKeyRef + 'a) {
        self
    }
}

struct ResolveLookup<'a> {
    families: &'a str,
    weight: u16,
    style: FontStyle,
}

impl ResolveKeyRef for ResolveLookup<'_> {
    fn parts(&self) -> (&str, u16, FontStyle) {
        (self.families, self.weight, self.style)
    }
}

struct ResolveEntry {
    face: Arc<Face>,
    seq: u64,
}

#[derive(Default)]
struct ResolveCacheState {
    entries: FastHashMap<ResolveKey, ResolveEntry>,
    key_bytes: usize,
    seq: u64,
}

#[derive(Default)]
struct ResolveCache(RwLock<ResolveCacheState>);

impl ResolveCache {
    fn clear(&self) {
        let mut state = self.0.write().unwrap_or_else(PoisonError::into_inner);
        state.entries.clear();
        state.key_bytes = 0;
    }
}

impl Clone for ResolveCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ResolveCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolveCache").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
struct RegisteredFace {
    face: Arc<Face>,
    bytes: Arc<Vec<u8>>,
}

fn available_weight(face: &Face, requested: FontWeight) -> u16 {
    let Some(axis) = face
        .font()
        .ok()
        .and_then(|font| font.axes().get_by_tag(Tag::new(b"wght")))
    else {
        return face.weight().css_value();
    };
    f32::from(requested.css_value())
        .max(axis.min_value())
        .min(axis.max_value())
        .clamp(1., 1000.)
        .round() as u16
}

fn select_weight(face: &Arc<Face>, requested: FontWeight) -> Arc<Face> {
    let value = available_weight(face, requested);
    if value == face.weight().css_value() {
        return Arc::clone(face);
    }
    let mut instance = (**face).clone();
    instance.weight = if value == requested.css_value() {
        requested
    } else {
        FontWeight::Number(value)
    };
    instance.font = OnceLock::from(
        face.font()
            .ok()
            .map(|font| crate::fonts::at_weight(font, instance.weight)),
    );
    instance.meta = SharedFaceMeta::new();
    instance.plans = ShapePlans::new();
    instance.variable = OnceLock::new();
    Arc::new(instance)
}

/// An explicit set of local fonts and fallback family names. An empty registry has no defaults.
#[derive(Debug, Clone, Default)]
pub struct FontRegistry {
    faces: Vec<RegisteredFace>,
    fallbacks: Vec<String>,
    resolved_cache: ResolveCache,
}

impl FontRegistry {
    /// Creates an empty registry. No system fonts are inspected and no fonts are downloaded.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether no font face has been registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Registers one face from owned TrueType or OpenType bytes.
    ///
    /// A repeated family, numeric weight, and style replaces that face. Family names are matched
    /// without ASCII case distinctions. Registration never infers a family from the file's name.
    ///
    /// # Errors
    ///
    /// Rejects empty names, names containing NUL, weights outside 1..=1000, invalid font data,
    /// and OpenType-SVG fonts.
    pub fn register(
        &mut self,
        family: impl Into<String>,
        data: impl Into<Vec<u8>>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<(), TextError> {
        self.register_shared(family, Arc::new(data.into()), weight, style)
    }

    /// Registers one face from shared TrueType or OpenType bytes, avoiding duplicate copies when
    /// several aliases reference the same underlying font data.
    ///
    /// # Errors
    ///
    /// Rejects empty names, names containing NUL, weights outside 1..=1000, invalid font data,
    /// and OpenType-SVG fonts.
    pub fn register_shared(
        &mut self,
        family: impl Into<String>,
        data: Arc<Vec<u8>>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<(), TextError> {
        self.register_shared_inner(family.into(), data, weight, style)
    }

    fn register_shared_inner(
        &mut self,
        family: String,
        data: Arc<Vec<u8>>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<(), TextError> {
        let family = self
            .faces
            .iter()
            .find(|entry| entry.face.family_name().eq_ignore_ascii_case(&family))
            .map_or(family, |entry| entry.face.family_name().to_owned());
        if family.trim().is_empty() {
            return Err(TextError::Registration(
                "the font family must not be empty".into(),
            ));
        }
        if family.contains('\0') {
            return Err(TextError::Registration(
                "the font family must not contain NUL".into(),
            ));
        }
        if !(1..=1000).contains(&weight.css_value()) {
            return Err(TextError::Registration(
                "font weight must be between 1 and 1000".into(),
            ));
        }
        let font = FontRef::new(data.as_slice()).map_err(|_| TextError::InvalidFont)?;
        if font.table_data(Tag::new(b"SVG ")).is_some() {
            return Err(TextError::Registration(
                "OpenType-SVG fonts are not supported".into(),
            ));
        }
        // The subsetter requires a readable maximum profile table.
        font.maxp().map_err(|_| TextError::InvalidFont)?;
        crate::kern::validate(&font)?;
        let data_fingerprint = crate::embed::fnv1a(data.as_slice());
        let bytes = self
            .faces
            .iter()
            .find_map(|existing| {
                (existing.face.data_fingerprint == Some(data_fingerprint)
                    && existing.bytes.as_slice() == data.as_slice())
                .then(|| Arc::clone(&existing.bytes))
            })
            .unwrap_or_else(|| Arc::clone(&data));
        let data_len = bytes.len();
        let mut face = Face {
            family: FontFamily::Registered,
            family_name: Cow::Owned(family),
            weight,
            style,
            file_name: Cow::Borrowed(""),
            font: OnceLock::new(),
            plans: ShapePlans::new(),
            meta: SharedFaceMeta::new(),
            data: FontData::Registered(Arc::clone(&bytes)),
            fallbacks: Vec::new(),
            variable: OnceLock::new(),
            data_fingerprint: Some(data_fingerprint),
            code: false,
        };
        // Validate the shaper too, before replacing a usable face, and cache parsed table metadata.
        let meta = {
            let shaped_font = face.font()?;
            FaceMeta::from_font_ref(&font, data_len, shaped_font, weight.css_value())
        };
        face.meta = SharedFaceMeta::with_meta(meta);
        self.faces.retain(|previous| {
            !(previous
                .face
                .family_name()
                .eq_ignore_ascii_case(face.family_name())
                && previous.face.weight().css_value() == weight.css_value()
                && previous.face.style() == style)
        });
        self.faces.push(RegisteredFace {
            face: Arc::new(face),
            bytes,
        });
        self.resolved_cache.clear();
        Ok(())
    }

    /// Registers a face from a local file. The bytes are read immediately and owned by the registry.
    ///
    /// # Errors
    ///
    /// Reports a file read error or an error from [`Self::register`].
    pub fn register_file(
        &mut self,
        family: impl Into<String>,
        path: impl AsRef<Path>,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<(), TextError> {
        let data = read_font_file(path.as_ref())?;
        self.register(family, data, weight, style)
    }

    /// Sets the fallback families after the requested family list, in the given order.
    ///
    /// Names are resolved when [`Self::resolve`] is called, so registration order does not matter.
    /// Unregistered fallback names are skipped. Missing characters are reported by
    /// [`Self::missing_glyphs`] and measured with the primary face's missing glyph. SVG viewers
    /// may choose a system fallback for these characters.
    pub fn set_fallbacks(&mut self, families: impl IntoIterator<Item = impl Into<String>>) {
        self.fallbacks = families.into_iter().map(Into::into).collect();
        self.resolved_cache.clear();
    }

    /// Resolves the first registered family in a CSS family list, then the nearest weight in the
    /// requested style. A variable design covers its entire weight axis. If italic is absent,
    /// the upright face is used. Equal weight distances favor the lighter weight.
    /// The per-character fallback chain starts with the family's other
    /// designs, nearest weight first, then the same style, then the lighter weight; the remaining
    /// registered families follow, then the registry's explicit fallback families.
    ///
    /// The returned handle owns every face it uses, independently of this registry.
    ///
    /// # Errors
    ///
    /// Reports an unresolved family list, including how to register a font.
    pub fn resolve(
        &self,
        families: &str,
        weight: FontWeight,
        style: FontStyle,
    ) -> Result<Arc<Face>, TextError> {
        let weight_value = weight.css_value();
        let lookup = ResolveLookup {
            families,
            weight: weight_value,
            style,
        };
        if families.len() <= MAX_RESOLVED_KEY_BYTES
            && let Some(hit) = self
                .resolved_cache
                .0
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .entries
                .get(&lookup as &dyn ResolveKeyRef)
                .map(|entry| Arc::clone(&entry.face))
        {
            return Ok(hit);
        }
        let requested = family_names(families);
        let mut requested_faces = requested
            .iter()
            .filter_map(|name| self.resolve_family(name, weight, style));
        // Explicit fallbacks do not silently satisfy an unregistered primary family list.
        let primary = requested_faces.next().ok_or_else(|| {
            TextError::Registration(format!(
                "no registered font matches {families:?}. Register a matching font or choose a registered family."
            ))
        })?;
        let mut resolved = (*primary).clone();
        resolved.variable = OnceLock::new();
        resolved.fallbacks = self.style_fallbacks(&primary, weight, style);
        for candidate in requested_faces.chain(
            self.fallbacks
                .iter()
                .filter_map(|name| self.resolve_family(name, weight, style)),
        ) {
            if !candidate
                .family_name()
                .eq_ignore_ascii_case(primary.family_name())
                && !resolved.fallbacks.iter().any(|previous| {
                    previous
                        .family_name()
                        .eq_ignore_ascii_case(candidate.family_name())
                })
            {
                resolved.fallbacks.push(candidate);
            }
        }
        let _ = resolved.css_variable();
        let resolved = Arc::new(resolved);
        if families.len() <= MAX_RESOLVED_KEY_BYTES {
            let mut cache = self
                .resolved_cache
                .0
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let key_len = families.len();
            while (cache.entries.len() >= MAX_RESOLVED_CACHE_ENTRIES
                || cache.key_bytes.saturating_add(key_len) > MAX_RESOLVED_CACHE_BYTES)
                && let Some(oldest) =
                    cache
                        .entries
                        .iter()
                        .min_by_key(|(_, entry)| entry.seq)
                        .map(|(key, _)| ResolveKey {
                            families: key.families.clone(),
                            weight: key.weight,
                            style: key.style,
                        })
            {
                let _ = cache.entries.remove(&oldest);
                cache.key_bytes = cache.key_bytes.saturating_sub(oldest.families.len());
            }
            cache.seq = cache.seq.wrapping_add(1);
            let seq = cache.seq;
            let prev_len = cache.entries.len();
            cache.entries.insert(
                ResolveKey {
                    families: families.to_owned(),
                    weight: weight_value,
                    style,
                },
                ResolveEntry {
                    face: Arc::clone(&resolved),
                    seq,
                },
            );
            cache.key_bytes = cache
                .key_bytes
                .saturating_add((cache.entries.len() - prev_len) * key_len);
        }
        Ok(resolved)
    }

    /// The other registered designs of `primary`'s family, in the order of
    /// [`style_fallback_key`] from the requested weight and style.
    fn style_fallbacks(
        &self,
        primary: &Face,
        weight: FontWeight,
        style: FontStyle,
    ) -> Vec<Arc<Face>> {
        let requested = (weight.css_value(), style);
        let mut siblings: Vec<Arc<Face>> = self
            .faces
            .iter()
            .filter(|entry| {
                entry
                    .face
                    .family_name()
                    .eq_ignore_ascii_case(primary.family_name())
                    && entry.face.data.identity() != primary.data.identity()
            })
            .map(|entry| {
                // A fixed design can override a variable one at the requested weight.
                // Keep its sibling at a distinct coordinate for missing characters.
                if entry.face.style() == primary.style()
                    && available_weight(&entry.face, weight) == primary.weight().css_value()
                {
                    Arc::clone(&entry.face)
                } else {
                    select_weight(&entry.face, weight)
                }
            })
            .collect();
        siblings.sort_by_key(|sibling| {
            style_fallback_key(requested, (sibling.weight().css_value(), sibling.style()))
        });
        siblings
    }

    fn resolve_family(
        &self,
        name: &str,
        weight: FontWeight,
        style: FontStyle,
    ) -> Option<Arc<Face>> {
        let mut has_any = false;
        let mut has_requested = false;
        let mut has_normal = false;
        for entry in &self.faces {
            if entry.face.family_name().eq_ignore_ascii_case(name) {
                has_any = true;
                if entry.face.style() == style {
                    has_requested = true;
                    break;
                }
                if entry.face.style() == FontStyle::Normal {
                    has_normal = true;
                }
            }
        }
        if !has_any {
            return None;
        }
        let selected_style = if has_requested {
            style
        } else if has_normal {
            FontStyle::Normal
        } else {
            FontStyle::Italic
        };
        self.faces
            .iter()
            .filter(|entry| {
                entry.face.family_name().eq_ignore_ascii_case(name)
                    && entry.face.style() == selected_style
            })
            .min_by_key(|entry| {
                let available = available_weight(&entry.face, weight);
                (
                    available.abs_diff(weight.css_value()),
                    available,
                    entry.face.weight().css_value().abs_diff(weight.css_value()),
                )
            })
            .map(|entry| select_weight(&entry.face, weight))
    }

    /// A deterministic fingerprint of registered names, designs, bytes, and fallback order.
    ///
    /// This is an identity for render caches and SVG ids, not a cryptographic digest.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut hash = Fnv1a::new();
        let mut faces: Vec<_> = self.faces.iter().map(|entry| &entry.face).collect();
        faces.sort_by_key(|face| {
            (
                face.family_name(),
                face.weight().css_value(),
                face.style().css_keyword(),
            )
        });
        for face in faces {
            hash.update(&(face.family_name().len() as u64).to_le_bytes());
            hash.update(face.family_name().as_bytes());
            hash.update(&face.weight().css_value().to_le_bytes());
            hash.update(face.style().css_keyword().as_bytes());
            hash.update(&(face.data().len() as u64).to_le_bytes());
            hash.update(face.data());
        }
        for family in &self.fallbacks {
            hash.update(&(family.len() as u64).to_le_bytes());
            hash.update(family.as_bytes());
        }
        hash.finish()
    }

    /// Reads a regular font file up to the 16 MiB limit without blocking on Unix FIFOs.
    ///
    /// # Errors
    ///
    /// Reports a file read, non-regular-file, or size-limit error.
    #[doc(hidden)]
    pub fn read_font_file(path: &Path) -> Result<Vec<u8>, TextError> {
        read_font_file(path)
    }

    /// Estimates unique retained font bytes for renderer cache budgeting.
    #[must_use]
    #[doc(hidden)]
    pub fn cached_font_bytes(&self) -> usize {
        let mut seen_bytes = Vec::new();
        let mut total = 0usize;
        for entry in &self.faces {
            let ptr = Arc::as_ptr(&entry.bytes) as usize;
            if !seen_bytes.contains(&ptr) {
                seen_bytes.push(ptr);
                total = total.saturating_add(entry.bytes.capacity());
            }
        }
        total
    }

    /// Whether two registries contain the same faces (names, designs, and exact bytes) and
    /// fallback chain.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        if self.faces.len() != other.faces.len() || self.fallbacks != other.fallbacks {
            return false;
        }
        let mut left: Vec<_> = self.faces.iter().map(|entry| &entry.face).collect();
        let mut right: Vec<_> = other.faces.iter().map(|entry| &entry.face).collect();
        left.sort_by_key(|face| {
            (
                face.family_name(),
                face.weight().css_value(),
                face.style().css_keyword(),
            )
        });
        right.sort_by_key(|face| {
            (
                face.family_name(),
                face.weight().css_value(),
                face.style().css_keyword(),
            )
        });
        left.into_iter().zip(right).all(|(a, b)| {
            a.family_name() == b.family_name()
                && a.weight() == b.weight()
                && a.style() == b.style()
                && a.data_fingerprint == b.data_fingerprint
                && a.data() == b.data()
        })
    }

    /// Reports each uncovered character once, in text order, with the primary family name.
    /// Control characters, joiners and variation selectors are omitted.
    ///
    /// Measurement retains uncovered characters in the primary face and uses its `.notdef`
    /// glyph. Name-only SVG allows viewer fallback. This explicit diagnostic lets a host
    /// surface warnings without process-global logging or callbacks during layout.
    #[must_use]
    pub fn missing_glyphs(face: &Face, text: &str) -> Vec<MissingGlyph> {
        let mut missing = Vec::new();
        for character in text.chars() {
            if crate::missing::missing_glyph_candidate(character)
                && !face.covers(character)
                && !face
                    .registered_fallbacks()
                    .iter()
                    .any(|fallback| fallback.covers(character))
                && !missing
                    .iter()
                    .any(|entry: &MissingGlyph| entry.character == character)
            {
                missing.push(MissingGlyph {
                    character,
                    family: face.family_name().to_owned(),
                });
            }
        }
        missing
    }
}

/// An uncovered character, measured with the primary face's missing glyph.
/// SVG viewers may draw a system fallback instead; register coverage for matching layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingGlyph {
    /// The uncovered Unicode character.
    pub character: char,
    /// The primary registered family.
    pub family: String,
}

impl std::fmt::Display for MissingGlyph {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "font {:?} has no glyph for U+{:04X} ({})",
            self.family, self.character as u32, self.character
        )
    }
}

/// Splits a CSS family list, preserving quoted and escaped whitespace.
fn family_names(list: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut name_end = 0;
    let mut quote = None;
    let mut escaped = false;
    for character in list.chars() {
        if escaped {
            name.push(character);
            name_end = name.len();
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if let Some(delimiter) = quote {
            if character == delimiter {
                quote = None;
            } else {
                name.push(character);
                name_end = name.len();
            }
        } else if character == '\'' || character == '"' {
            quote = Some(character);
        } else if character == ',' {
            if name_end > 0 {
                name.truncate(name_end);
                names.push(std::mem::take(&mut name));
                name_end = 0;
            }
        } else if !character.is_whitespace() {
            name.push(character);
            name_end = name.len();
        } else if !name.is_empty() {
            name.push(character);
        }
    }
    if name_end > 0 {
        name.truncate(name_end);
        names.push(name);
    }
    names
}

/// Reads a regular font file up to [`MAX_FONT_BYTES`] without blocking on Unix FIFOs.
fn read_font_file(path: &Path) -> Result<Vec<u8>, TextError> {
    let read_err =
        |error| TextError::Registration(format!("cannot read font {}: {error}", path.display()));
    let too_large = || {
        TextError::Registration(format!(
            "cannot read font {}: exceeds size limit",
            path.display()
        ))
    };
    let file = {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK);
        }
        options.open(path).map_err(read_err)?
    };
    let metadata = file.metadata().map_err(read_err)?;
    if !metadata.is_file() {
        return Err(TextError::Registration(format!(
            "cannot read font {}: not a regular file",
            path.display()
        )));
    }
    if metadata.len() > MAX_FONT_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_FONT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read_err)?;
    if bytes.len() as u64 > MAX_FONT_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::fixture_face;
    use crate::fonts::FontFamily;

    #[test]
    fn one_variable_registration_covers_the_axis_and_allows_static_overrides() {
        let mut registry = FontRegistry::new();
        let style = FontStyle::Normal;
        let sans = fixture_face(FontFamily::Sans, FontWeight::Normal, style);
        registry
            .register("App", sans.data().to_vec(), FontWeight::Normal, style)
            .unwrap();
        for (requested, actual) in [(1, 300), (575, 575), (1000, 700)] {
            let face = registry
                .resolve("App", FontWeight::Number(requested), style)
                .unwrap();
            assert_eq!(face.weight().css_value(), actual);
            assert!(face.registered_fallbacks().is_empty());
            assert!(crate::measure_box(&face, "jAVATAR", 20.).unwrap().width() > 0.);
        }
        let mono = fixture_face(FontFamily::Mono, FontWeight::Bold, style);
        registry
            .register("App", mono.data().to_vec(), FontWeight::Bold, style)
            .unwrap();
        let bold = registry.resolve("App", FontWeight::Bold, style).unwrap();
        assert_eq!(bold.data(), mono.data());
        assert_eq!(bold.registered_fallbacks()[0].weight().css_value(), 400);
        let medium = registry
            .resolve("App", FontWeight::Number(575), style)
            .unwrap();
        assert_eq!(medium.data(), sans.data());
    }

    #[test]
    fn resolve_caches_hits_and_invalidates_on_registry_mutations() {
        let mut registry = FontRegistry::new();
        let sans = fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal)
            .data()
            .to_vec();
        let replacement = fixture_face(FontFamily::Mono, FontWeight::Normal, FontStyle::Normal)
            .data()
            .to_vec();
        let arrows = fixture_face(FontFamily::Arrows, FontWeight::Normal, FontStyle::Normal)
            .data()
            .to_vec();
        registry
            .register(
                "AppSans",
                sans.clone(),
                FontWeight::Normal,
                FontStyle::Normal,
            )
            .unwrap();
        registry
            .register("AppArrows", arrows, FontWeight::Normal, FontStyle::Normal)
            .unwrap();

        let first = registry
            .resolve("AppSans", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let second = registry
            .resolve("AppSans", FontWeight::Number(400), FontStyle::Normal)
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(first.css_variable().is_some());

        registry.set_fallbacks(["AppArrows"]);
        let with_fallback = registry
            .resolve("AppSans", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        assert!(!Arc::ptr_eq(&first, &with_fallback));
        assert_eq!(with_fallback.registered_fallbacks().len(), 1);

        registry
            .register(
                "AppSans",
                replacement,
                FontWeight::Normal,
                FontStyle::Normal,
            )
            .unwrap();
        let replaced = registry
            .resolve("AppSans", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        assert!(!Arc::ptr_eq(&with_fallback, &replaced));
        assert_ne!(first.data_fingerprint(), replaced.data_fingerprint());
    }

    #[test]
    fn resolve_cache_evicts_and_bounds_key_memory() {
        let mut registry = FontRegistry::new();
        let sans = fixture_face(FontFamily::Sans, FontWeight::Normal, FontStyle::Normal)
            .data()
            .to_vec();
        registry
            .register("AppSans", sans, FontWeight::Normal, FontStyle::Normal)
            .unwrap();

        // Oversized family strings are resolved without pinning memory in the cache.
        let oversized = format!("{}, AppSans", "UnknownFamily, ".repeat(100));
        assert!(oversized.len() > MAX_RESOLVED_KEY_BYTES);
        let resolved_big = registry
            .resolve(&oversized, FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        assert_eq!(resolved_big.family_name(), "AppSans");
        assert_eq!(registry.resolved_cache.0.read().unwrap().entries.len(), 0);

        // Filling past the entry/byte budget evicts old entries so new hot keys still cache.
        for i in 0..(MAX_RESOLVED_CACHE_ENTRIES + 32) {
            let list = format!("Unknown{i:04}, AppSans");
            let _ = registry
                .resolve(&list, FontWeight::Normal, FontStyle::Normal)
                .unwrap();
        }
        {
            let state = registry.resolved_cache.0.read().unwrap();
            assert!(state.entries.len() <= MAX_RESOLVED_CACHE_ENTRIES);
            assert!(state.key_bytes <= MAX_RESOLVED_CACHE_BYTES);
        }
        let fresh_first = registry
            .resolve("HotFamily, AppSans", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        let fresh_second = registry
            .resolve("HotFamily, AppSans", FontWeight::Normal, FontStyle::Normal)
            .unwrap();
        assert!(Arc::ptr_eq(&fresh_first, &fresh_second));
    }
}
