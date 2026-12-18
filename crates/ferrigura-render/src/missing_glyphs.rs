//! Missing glyphs in visible SVG text. Layout-only probes never enter this scope.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use ferrigura_text::{
    Face, MissingGlyph, NOTDEF_MARKER, Run, TextError, missing_glyph_positions, notdef_font_css,
};

use crate::{RenderError, fast_hash::FastHashMap, svg::escape_into};

struct Output {
    embed: bool,
    warn: bool,
    error: Option<TextError>,
    seen: HashSet<(String, char)>,
    warnings: Vec<MissingGlyph>,
    // Keep source bytes alive with the pointer key. CSS order is independent of pointer values.
    faces: FastHashMap<(usize, usize), (Face, String)>,
    rules: BTreeMap<String, String>,
}

thread_local! {
    static OUTPUT: RefCell<Option<Output>> = const { RefCell::new(None) };
}

/// Renders one diagram with its missing-glyph output mode and returns optional warnings.
#[doc(hidden)]
pub fn with_glyph_output(
    embed: bool,
    warn: bool,
    render: impl FnOnce() -> Result<String, RenderError>,
) -> Result<(String, Vec<MissingGlyph>), RenderError> {
    struct Restore(Option<Output>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OUTPUT.replace(self.0.take());
        }
    }
    let state = (embed || warn).then(|| Output {
        embed,
        warn,
        error: None,
        seen: HashSet::new(),
        warnings: Vec::new(),
        faces: FastHashMap::default(),
        rules: BTreeMap::new(),
    });
    let _restore = Restore(OUTPUT.replace(state));
    let mut svg = render()?;
    let Some(state) = OUTPUT.take() else {
        return Ok((svg, Vec::new()));
    };
    if let Some(error) = state.error {
        return Err(error.into());
    }
    if !state.rules.is_empty() {
        let Some(end) = svg.strip_suffix("</svg>") else {
            return Err(RenderError::Layout(
                "missing the closing SVG element".to_owned(),
            ));
        };
        svg.truncate(end.len());
        svg.push_str("<style>");
        for rule in state.rules.into_values() {
            svg.push_str(&rule);
        }
        svg.push_str("</style></svg>");
    }
    Ok((svg, state.warnings))
}

pub(crate) fn label_markup(text: &str, face: &Face, original: impl FnOnce() -> String) -> String {
    let markup = OUTPUT.with_borrow_mut(|state| {
        let state = state.as_mut()?;
        match substitute(state, text, face) {
            Ok(markup) => markup,
            Err(error) => {
                state.error.get_or_insert(error);
                None
            }
        }
    });
    markup.unwrap_or_else(original)
}

pub(crate) fn label_markup_into(
    out: &mut String,
    text: &str,
    face: &Face,
    original: impl FnOnce(&mut String),
) {
    let markup = OUTPUT.with_borrow_mut(|state| {
        let state = state.as_mut()?;
        match substitute(state, text, face) {
            Ok(markup) => markup,
            Err(error) => {
                state.error.get_or_insert(error);
                None
            }
        }
    });
    match markup {
        Some(markup) => out.push_str(&markup),
        None => original(out),
    }
}

fn substitute(state: &mut Output, text: &str, face: &Face) -> Result<Option<String>, TextError> {
    let missing = missing_glyph_positions(Run { text, face })?;
    if missing.is_empty() {
        return Ok(None);
    }
    if state.warn {
        for &(_, character) in &missing {
            let family = face.family_name();
            if state.seen.insert((family.to_owned(), character)) {
                state.warnings.push(MissingGlyph {
                    character,
                    family: family.to_owned(),
                });
            }
        }
    }
    if !state.embed {
        return Ok(None);
    }
    let data = face.data();
    let family = match state.faces.entry((data.as_ptr() as usize, data.len())) {
        std::collections::hash_map::Entry::Occupied(entry) => &entry.into_mut().1,
        std::collections::hash_map::Entry::Vacant(entry) => {
            let (name, rule) = notdef_font_css(face)?;
            state.rules.entry(name.clone()).or_insert(rule);
            &entry.insert((face.clone(), name)).1
        }
    };
    let mut svg = String::new();
    svg.push_str("<tspan role=\"img\" aria-label=\"");
    escape_into(&mut svg, text);
    svg.push_str("\">");
    let mut start = 0;
    for (offset, character) in missing {
        escape_into(&mut svg, &text[start..offset]);
        let _ = write!(
            svg,
            "<tspan aria-hidden=\"true\" class=\"{family}\">{NOTDEF_MARKER}</tspan>"
        );
        start = offset + character.len_utf8();
    }
    escape_into(&mut svg, &text[start..]);
    svg.push_str("</tspan>");
    Ok(Some(svg))
}
