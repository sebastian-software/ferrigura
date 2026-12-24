//! The style sheet of the gantt chart: `styles.js` as a sheet scoped to the diagram's id, with the
//! colors as custom properties (decision 0011), and the concrete colors of the elements that the
//! rules color, as presentation attributes.
//!
//! The rules are the reference's, in its order (`styles.js:1-290`): the order decides which rule
//! wins for an element that two rules color, and the attributes take the winner's color.

use std::fmt::Write as _;

use ferrigura_model::theme::{ThemeTokens, Token};
use ferrigura_text::EmbeddedFamily;

use crate::context::ThemeView;
use crate::style::{self, Tone};
use crate::svg::assemble_stylesheet;

/// Room for the gantt rules besides its font faces and `extra`: about 4 KiB.
const STYLE_RULES_CAPACITY: usize = 5 * 1024;

/// The color tokens of the gantt theme (`styles.js`): every color a rule names, with its name, in
/// the order the sheet declares them.
fn color_tokens(tokens: &ThemeTokens) -> [(&'static str, &Token); 21] {
    [
        ("excludeBkgColor", &tokens.exclude_bkg_color),
        ("sectionBkgColor", &tokens.section_bkg_color),
        ("sectionBkgColor2", &tokens.section_bkg_color2),
        ("altSectionBkgColor", &tokens.alt_section_bkg_color),
        ("titleColor", &tokens.title_color),
        ("gridColor", &tokens.grid_color),
        ("textColor", &tokens.text_color),
        ("todayLineColor", &tokens.today_line_color),
        ("taskTextDarkColor", &tokens.task_text_dark_color),
        ("taskTextOutsideColor", &tokens.task_text_outside_color),
        ("taskTextColor", &tokens.task_text_color),
        ("taskBkgColor", &tokens.task_bkg_color),
        ("taskBorderColor", &tokens.task_border_color),
        ("activeTaskBkgColor", &tokens.active_task_bkg_color),
        ("activeTaskBorderColor", &tokens.active_task_border_color),
        ("doneTaskBkgColor", &tokens.done_task_bkg_color),
        ("doneTaskBorderColor", &tokens.done_task_border_color),
        ("critBkgColor", &tokens.crit_bkg_color),
        ("critBorderColor", &tokens.crit_border_color),
        ("vertLineColor", &tokens.vert_line_color),
        ("taskTextClickableColor", &tokens.task_text_clickable_color),
    ]
}

/// The state of a task bar: the class `task`, `active`, `done`, `crit` and their combinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bar {
    Task,
    Active,
    Done,
    Crit,
    ActiveCrit,
    DoneCrit,
}

/// The color tokens of a bar's fill and stroke. The state rules name the section classes `0` to
/// `3` only, so a section beyond them has no color from them; `vert` sets the stroke of every
/// vertical marker (`.vert`, which comes last in the sheet).
pub(crate) fn bar_tokens(
    tokens: &ThemeTokens,
    bar: Bar,
    section: usize,
    vert: bool,
) -> (Option<&Token>, Option<&Token>) {
    let (fill, stroke) = if section < 4 {
        match bar {
            Bar::Task => (
                Some(&tokens.task_bkg_color),
                Some(&tokens.task_border_color),
            ),
            Bar::Active => (
                Some(&tokens.active_task_bkg_color),
                Some(&tokens.active_task_border_color),
            ),
            Bar::Done => (
                Some(&tokens.done_task_bkg_color),
                Some(&tokens.done_task_border_color),
            ),
            Bar::Crit => (
                Some(&tokens.crit_bkg_color),
                Some(&tokens.crit_border_color),
            ),
            Bar::ActiveCrit => (
                Some(&tokens.active_task_bkg_color),
                Some(&tokens.crit_border_color),
            ),
            Bar::DoneCrit => (
                Some(&tokens.done_task_bkg_color),
                Some(&tokens.crit_border_color),
            ),
        }
    } else {
        (None, None)
    };
    (
        fill,
        if vert {
            Some(&tokens.vert_line_color)
        } else {
            stroke
        },
    )
}

/// The fill token of a section's background: `.section0`, `.section2`, and `.section1`/`.section3`.
pub(crate) fn section_token(tokens: &ThemeTokens, section: usize) -> Option<&Token> {
    match section {
        0 => Some(&tokens.section_bkg_color),
        1 | 3 => Some(&tokens.alt_section_bkg_color),
        2 => Some(&tokens.section_bkg_color2),
        _ => None,
    }
}

/// The fill token of the text of a task, from its class tokens, by the cascade of `styles.js`. A
/// rule that is `!important` beats one that is not; among rules of the same kind the more specific
/// (two classes) wins, and then the later one in the sheet. Returns `None` when no rule colors the
/// text.
pub(crate) fn text_token<'t>(tokens: &'t ThemeTokens, classes: &[&str]) -> Option<&'t Token> {
    let has = |class: &str| classes.contains(&class);
    let indexed = |prefix: &str| {
        classes.iter().any(|class| {
            class
                .strip_prefix(prefix)
                .is_some_and(|section| SECTIONS.contains(&section))
        })
    };
    let outside = has("taskTextOutsideLeft") || has("taskTextOutsideRight");
    // (important, specificity, sheet order, token). The sheet order is the line order of styles.js.
    let mut best: Option<(bool, u8, u8, &'t Token)> = None;
    let mut consider = |important: bool, specificity: u8, order: u8, token: &'t Token| {
        let candidate = (important, specificity, order, token);
        if best.is_none_or(|(i, s, o, _)| (important, specificity, order) >= (i, s, o)) {
            best = Some(candidate);
        }
    };
    if outside {
        consider(false, 1, 1, &tokens.task_text_dark_color);
    }
    if has("clickable") && (has("taskText") || outside) {
        consider(true, 2, 2, &tokens.task_text_clickable_color);
    }
    if has("taskText") {
        consider(false, 1, 3, &tokens.task_text_color);
    }
    if indexed("taskTextOutside") {
        consider(false, 1, 4, &tokens.task_text_outside_color);
    }
    if indexed("activeText") {
        consider(true, 1, 10, &tokens.task_text_dark_color);
    }
    if indexed("doneText") {
        consider(true, 1, 11, &tokens.task_text_dark_color);
        if outside {
            consider(true, 2, 12, &tokens.task_text_outside_color);
        }
    }
    if indexed("doneCritText") {
        consider(true, 1, 13, &tokens.task_text_dark_color);
        if outside {
            consider(true, 2, 14, &tokens.task_text_outside_color);
        }
    }
    if has("vertText") {
        consider(true, 1, 15, &tokens.vert_line_color);
    }
    if indexed("activeCritText") {
        consider(true, 1, 16, &tokens.task_text_dark_color);
    }
    best.map(|(_, _, _, token)| token)
}

/// The token of the section titles and the diagram title: `titleColor`, or the text color where
/// the theme gives none (`options.titleColor || options.textColor`).
pub(crate) fn title_token(tokens: &ThemeTokens) -> &Token {
    match tokens.title_color.text() {
        Some(colour) if !colour.is_empty() => &tokens.title_color,
        _ => &tokens.text_color,
    }
}

/// The presentation attribute of a color token, with a leading space, or nothing when the theme
/// does not give the token.
pub(crate) fn attribute(name: &str, token: &Token) -> String {
    token
        .text()
        .map(|colour| format!(" {name}=\"{}\"", crate::svg::escape(&colour)))
        .unwrap_or_default()
}

/// The `<style>` element of the chart: the color tokens (one set, or `light-dark()` pairs for a light and a
/// dark set), the embedded font faces, and the rules of `styles.js` with every
/// selector starting with the diagram's id, followed by any `extra` CSS rules. `series` is
/// [`series_by_section`] of the theme and the tone.
pub(crate) fn style_element(
    id: &str,
    theme: ThemeView<'_>,
    family: &str,
    families: &[EmbeddedFamily],
    extra: &str,
    (tone, series): (Tone, bool),
) -> String {
    // `family` is the quoted `font-family` list of the embedded faces, or empty.
    let font = if family.is_empty() {
        "sans-serif"
    } else {
        crate::svg::css_declaration_value(family, "sans-serif")
    };
    // `font-size` of the root is the theme's `fontSize`, as `getStyles` writes it (`styles.ts`).
    let size = theme
        .light
        .font_size
        .text()
        .unwrap_or_else(|| "16px".to_owned());
    let size = crate::svg::css_declaration_value(&size, "16px");

    let mut out = String::with_capacity(extra.len() + STYLE_RULES_CAPACITY);
    match theme.dark {
        None => {
            let _ = write!(out, "#{id}{{");
            write_declarations(&mut out, theme.light);
            write_series_declarations(&mut out, tone);
            out.push('}');
        }
        Some(dark) => {
            let mut light_block = format!("#{id}{{");
            write_declarations(&mut light_block, theme.light);
            write_series_declarations(&mut light_block, Tone::Light);
            light_block.push('}');
            let mut dark_block = format!("#{id}{{");
            write_declarations(&mut dark_block, dark);
            write_series_declarations(&mut dark_block, Tone::Dark);
            dark_block.push('}');
            out.push_str(&crate::scheme::both(&light_block, &dark_block));
        }
    }
    let _ = write!(
        out,
        "#{id}{{font-family: {font};font-size: {size};fill: var(--textColor);}}"
    );
    write_rules(&mut out, id, font);
    write_chart_rules(&mut out, id, series);
    out.push_str(extra);
    assemble_stylesheet(id, families, out, true)
}

/// The number of section classes the rules name, `section0` to `section3`: the series colors of the
/// sections are the first this many of the palette.
const SECTION_CLASSES: usize = SECTIONS.len();

/// The numbers of the section classes, as the class names end.
const SECTIONS: [&str; 4] = ["0", "1", "2", "3"];

/// Whether the bars of each section take its series color: they do while the task colors are
/// ferrigura's defaults. A user's `taskBkgColor` or `taskBorderColor` colors every bar alike.
pub(crate) fn series_by_section(tokens: &ThemeTokens, tone: Tone) -> bool {
    let is = |token: &Token, colour: &str| {
        token
            .text()
            .is_some_and(|text| text.eq_ignore_ascii_case(colour))
    };
    is(&tokens.task_bkg_color, style::series_tint(tone)[0])
        && is(&tokens.task_border_color, style::series(tone)[0])
        && is(&tokens.active_task_bkg_color, style::series_tint(tone)[0])
        && is(&tokens.active_task_border_color, style::series(tone)[0])
}

/// The series color and tint of a section's bars in the default rendering, for a tone.
pub(crate) fn section_series(tone: Tone, section: usize) -> (&'static str, &'static str) {
    let slot = section % style::SERIES_LENGTH;
    (style::series_tint(tone)[slot], style::series(tone)[slot])
}

/// Appends the custom properties of the sections' series colors in the default rendering.
fn write_series_declarations(out: &mut String, tone: Tone) {
    for section in 0..SECTION_CLASSES {
        let (tint, colour) = section_series(tone, section);
        let _ = write!(
            out,
            "--seriesTint{section}: {tint};--series{section}: {colour};"
        );
    }
}

/// The rules of the default rendering after the reference's
/// (`docs/decisions/0023-the-default-rendering.md`): the section bands without the reference's
/// opacity, so that they alternate between a quiet gray and the background; hairline outlines, and
/// a heavier one for an active task; muted tick labels; and, with `series`, the bars of a section
/// in its series color, and an active critical task in the critical fill.
fn write_chart_rules(out: &mut String, id: &str, series: bool) {
    let stroke = style::TASK_STROKE_WIDTH;
    let active = style::ACTIVE_TASK_STROKE_WIDTH;
    let _ = write!(
        out,
        "#{id} .section, #{id} .section1, #{id} .section3{{opacity: 1}}#{id} .task{{stroke-width: {stroke}}}#{id} .grid .tick text{{fill: var(--titleColor)}}#{id} .today{{stroke-width: 1.5px}}#{id} .lane-label{{text-anchor:start;fill:var(--textColor)}}"
    );
    for section in 0..SECTION_CLASSES {
        for state in ["done", "crit", "doneCrit"] {
            let _ = write!(out, "#{id} .{state}{section}{{stroke-width: {stroke}}}");
        }
        let _ = write!(
            out,
            "#{id} .active{section}, #{id} .activeCrit{section}{{stroke-width: {active}}}"
        );
    }
    if series {
        for section in 0..SECTION_CLASSES {
            let _ = write!(
                out,
                "#{id} .task{section}, #{id} .active{section}{{fill: var(--seriesTint{section}); stroke: var(--series{section})}}\
#{id} .activeCrit{section}{{fill: var(--critBkgColor)}}"
            );
        }
    }
}

/// Appends the custom property declarations of the color tokens a set gives.
fn write_declarations(out: &mut String, tokens: &ThemeTokens) {
    for (name, token) in color_tokens(tokens) {
        if let Some(color) = token.text() {
            let _ = write!(out, "--{name}: {color};");
        }
    }
}

/// The selectors of a rule.
enum Selectors {
    /// The selectors as written.
    List(&'static [&'static str]),
    /// A class of the sections `0` to `3`, by its name without the number.
    Each(&'static str),
    /// The labels beside their bars, left and right, of a class of the sections `0` to `3`.
    Outside(&'static str),
}

/// The `styles.js` rules in their order: the selectors, and the declarations. The colors are
/// `var(--token)` references, and `{font}` is the family the text is set in.
const RULES: &[(Selectors, &str)] = {
    use Selectors::{Each, List, Outside};
    &[
        (List(&[".exclude-range"]), "fill: var(--excludeBkgColor)"),
        (List(&[".section"]), "stroke: none; opacity: 0.2"),
        (List(&[".section0"]), "fill: var(--sectionBkgColor)"),
        (List(&[".section2"]), "fill: var(--sectionBkgColor2)"),
        (
            List(&[".section1", ".section3"]),
            "fill: var(--altSectionBkgColor); opacity: 0.2",
        ),
        (Each("sectionTitle"), "fill: var(--titleColor)"),
        (
            List(&[".sectionTitle"]),
            "text-anchor: start; font-family: {font}",
        ),
        (
            List(&[".grid .tick"]),
            "stroke: var(--gridColor); opacity: 0.8; shape-rendering: crispEdges",
        ),
        (
            List(&[".grid .tick text"]),
            "font-family: {font}; fill: var(--textColor)",
        ),
        (List(&[".grid path"]), "stroke-width: 0"),
        (
            List(&[".today"]),
            "fill: none; stroke: var(--todayLineColor); stroke-width: 2px",
        ),
        (List(&[".task"]), "stroke-width: 2"),
        (
            List(&[".taskText"]),
            "text-anchor: middle; font-family: {font}",
        ),
        (
            List(&[".taskTextOutsideRight"]),
            "fill: var(--taskTextDarkColor); text-anchor: start; font-family: {font}",
        ),
        (
            List(&[".taskTextOutsideLeft"]),
            "fill: var(--taskTextDarkColor); text-anchor: end",
        ),
        (List(&[".task.clickable"]), "cursor: pointer"),
        (
            List(&[".taskText.clickable"]),
            "cursor: pointer; fill: var(--taskTextClickableColor) !important; font-weight: bold",
        ),
        (
            List(&[".taskTextOutsideLeft.clickable"]),
            "cursor: pointer; fill: var(--taskTextClickableColor) !important; font-weight: bold",
        ),
        (
            List(&[".taskTextOutsideRight.clickable"]),
            "cursor: pointer; fill: var(--taskTextClickableColor) !important; font-weight: bold",
        ),
        (Each("taskText"), "fill: var(--taskTextColor)"),
        (
            Each("task"),
            "fill: var(--taskBkgColor); stroke: var(--taskBorderColor)",
        ),
        (
            List(&[".taskTextOutside0", ".taskTextOutside2"]),
            "fill: var(--taskTextOutsideColor)",
        ),
        (
            List(&[".taskTextOutside1", ".taskTextOutside3"]),
            "fill: var(--taskTextOutsideColor)",
        ),
        (
            Each("active"),
            "fill: var(--activeTaskBkgColor); stroke: var(--activeTaskBorderColor)",
        ),
        (
            Each("activeText"),
            "fill: var(--taskTextDarkColor) !important",
        ),
        (
            Each("done"),
            "stroke: var(--doneTaskBorderColor); fill: var(--doneTaskBkgColor); stroke-width: 2",
        ),
        (
            Each("doneText"),
            "fill: var(--taskTextDarkColor) !important",
        ),
        (
            Outside("doneText"),
            "fill: var(--taskTextOutsideColor) !important",
        ),
        (
            Each("crit"),
            "stroke: var(--critBorderColor); fill: var(--critBkgColor); stroke-width: 2",
        ),
        (
            Each("activeCrit"),
            "stroke: var(--critBorderColor); fill: var(--activeTaskBkgColor); stroke-width: 2",
        ),
        (
            Each("doneCrit"),
            "stroke: var(--critBorderColor); fill: var(--doneTaskBkgColor); stroke-width: 2; cursor: pointer; shape-rendering: crispEdges",
        ),
        (
            List(&[".milestone"]),
            "transform: rotate(45deg) scale(0.8,0.8)",
        ),
        (List(&[".milestoneText"]), "font-style: italic"),
        (
            Each("doneCritText"),
            "fill: var(--taskTextDarkColor) !important",
        ),
        (
            Outside("doneCritText"),
            "fill: var(--taskTextOutsideColor) !important",
        ),
        (List(&[".vert"]), "stroke: var(--vertLineColor)"),
        (
            List(&[".vertText"]),
            "font-size: 15px; text-anchor: middle; fill: var(--vertLineColor) !important",
        ),
        (
            Each("activeCritText"),
            "fill: var(--taskTextDarkColor) !important",
        ),
        (
            List(&[".titleText"]),
            "text-anchor: middle; font-size: 18px; fill: var(--titleColor); font-family: {font}",
        ),
    ]
};

/// Appends the [`RULES`], with every selector starting with the diagram's id.
fn write_rules(out: &mut String, id: &str, font: &str) {
    for (selectors, body) in RULES {
        let mut separator = "";
        let mut push = |parts: &[&str]| {
            out.push_str(separator);
            separator = ", ";
            out.push('#');
            out.push_str(id);
            out.push(' ');
            for part in parts {
                out.push_str(part);
            }
        };
        match selectors {
            Selectors::List(list) => {
                for selector in *list {
                    push(&[selector]);
                }
            }
            Selectors::Each(class) => {
                for section in SECTIONS {
                    push(&[".", class, section]);
                }
            }
            Selectors::Outside(class) => {
                for section in SECTIONS {
                    for side in ["Left", "Right"] {
                        push(&[".", class, section, ".taskTextOutside", side]);
                    }
                }
            }
        }
        out.push('{');
        for (index, part) in body.split("{font}").enumerate() {
            if index > 0 {
                out.push_str(font);
            }
            out.push_str(part);
        }
        out.push('}');
    }
}
