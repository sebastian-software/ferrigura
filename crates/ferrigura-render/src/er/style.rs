//! The ER diagram's style sheet: `diagrams/er/styles.ts` (`getStyles` and `genColor`), between the
//! shared rules of `packages/mermaid/src/styles.ts` that an ER diagram gets, in the order the
//! reference compiles them: the root font and the edge classes, the markers, the palette rules, the
//! entity rules, the `neo` look rules, and the root's font variable (`createCssStyles`, which gives
//! an ER diagram no class rules, as its renderer has no `getClasses`).
//!
//! Colors follow `docs/decisions/0011-themes-as-css-variables.md`: every color is a custom property declared on the
//! diagram's id, once for each set of variables, and the rules refer to it with `var(…)`. The
//! palette's slots are `borderColor<i>` and `bkgColor<i>`, as the flowchart's are.

use std::borrow::Cow;
use std::fmt::Write as _;

use ferrigura_model::theme::{ThemeTokens, Token};
use ferrigura_text::{EmbeddedFamily, FontFamily};

use crate::context::{Globals, ThemeView};
use crate::design::{self, Tone};
use crate::svg::assemble_stylesheet;

/// The color tokens of the entity, edge and cluster rules, in the order of the custom properties. A
/// token the theme lacks is not declared (`genColor`, `getStyles` of `styles.ts`).
fn color_tokens(tokens: &ThemeTokens) -> [(&'static str, &Token); 13] {
    [
        ("nodeBorder", &tokens.node_border),
        ("mainBkg", &tokens.main_bkg),
        ("lineColor", &tokens.line_color),
        ("textColor", &tokens.text_color),
        ("nodeTextColor", &tokens.node_text_color),
        ("tertiaryColor", &tokens.tertiary_color),
        ("edgeLabelBackground", &tokens.edge_label_background),
        ("erEdgeLabelBackground", &tokens.er_edge_label_background),
        ("clusterBkg", &tokens.cluster_bkg),
        ("clusterBorder", &tokens.cluster_border),
        ("titleColor", &tokens.title_color),
        ("errorBkgColor", &tokens.error_bkg_color),
        ("errorTextColor", &tokens.error_text_color),
    ]
}

/// Room for the rules of an ER style sheet besides its font faces: about 6 KiB.
const RULES_CAPACITY: usize = 8 * 1024;

/// The `<style>` element's content for an ER diagram with the id `svg_id`. The look is read from
/// `config.look`, and the families of the embedded text give the `@font-face` rules that come
/// first (`docs/decisions/0023-the-default-rendering.md`).
#[must_use]
pub fn style_sheet(
    svg_id: &str,
    theme: ThemeView<'_>,
    globals: &Globals,
    families: &[EmbeddedFamily],
    design: Tone,
) -> String {
    let tokens = theme.light;
    let id = format!("#{svg_id}");
    let font: Cow<'_, str> = match families.first() {
        Some(family) => Cow::Borrowed(&family.css_family),
        None => Cow::Owned(
            tokens
                .font_family
                .text()
                .unwrap_or_else(|| "sans-serif".to_owned()),
        ),
    };
    let font_size = tokens.font_size.text().unwrap_or_else(|| "16px".to_owned());
    let stroke_width = format!(
        "{}px",
        tokens.stroke_width.text().unwrap_or_else(|| "1".to_owned())
    );
    // `look === 'neo' ? strokeWidth : '1px'` (`styles.ts` 117, 122).
    let neo = globals.look == "neo";
    let entity_stroke = if neo { stroke_width.as_str() } else { "1px" };
    let shadow: Cow<'_, str> = match tokens.drop_shadow.text() {
        Some(shadow) if !shadow.is_empty() => Cow::Owned(shadow.replacen(
            "url(#drop-shadow)",
            &format!("url(#{svg_id}-drop-shadow)"),
            1,
        )),
        _ => Cow::Borrowed("none"),
    };
    let tertiary_fade = fade_channels(&tokens.tertiary_color, 0.5);
    // `COLOR_THEMES.has(theme) && erEdgeLabelBackground ? erEdgeLabelBackground : …` (`styles.ts`
    // 96-108): the color theme's ER edge label color, else the tertiary color faded for `.labelBkg`
    // and the edge label background for `.edgeLabel`.
    let er_edge_label = tokens.er_edge_label_background.text().is_some();
    let label_background: Cow<'_, str> = if er_edge_label {
        Cow::Borrowed("var(--erEdgeLabelBackground)")
    } else {
        Cow::Owned(format!("rgba({tertiary_fade})"))
    };
    let edge_label_background = if er_edge_label {
        "var(--erEdgeLabelBackground)"
    } else {
        "var(--edgeLabelBackground)"
    };
    let label_text_color = if !tokens.node_text_color.is_absent() {
        "var(--nodeTextColor)"
    } else {
        "var(--textColor)"
    };

    let mut css = String::with_capacity(RULES_CAPACITY);
    write_design_properties(&mut css, &id, theme, design);
    let _ = write!(
        css,
        "{id}{{font-family:{font};font-size:{font_size};fill:var(--textColor);}}\
@keyframes edge-animation-frame{{from{{stroke-dashoffset:0;}}}}\
@keyframes dash{{to{{stroke-dashoffset:0;}}}}\
{id} .edge-animation-slow{{stroke-dasharray:9,5!important;stroke-dashoffset:900;animation:dash 50s linear infinite;stroke-linecap:round;}}\
{id} .edge-animation-fast{{stroke-dasharray:9,5!important;stroke-dashoffset:900;animation:dash 20s linear infinite;stroke-linecap:round;}}\
{id} .error-icon{{fill:var(--errorBkgColor);}}\
{id} .error-text{{fill:var(--errorTextColor);stroke:var(--errorTextColor);}}\
{id} .edge-thickness-normal{{stroke-width:{stroke_width};}}\
{id} .edge-thickness-thick{{stroke-width:3.5px;}}\
{id} .edge-pattern-solid{{stroke-dasharray:0;}}\
{id} .edge-thickness-invisible{{stroke-width:0;fill:none;}}\
{id} .edge-pattern-dashed{{stroke-dasharray:3;}}\
{id} .edge-pattern-dotted{{stroke-dasharray:2;}}\
{id} .marker{{fill:var(--lineColor);stroke:var(--lineColor);}}\
{id} .marker.cross{{stroke:var(--lineColor);}}\
{id} svg{{font-family:{font};font-size:{font_size};}}\
{id} p{{margin:0;}}\
{id} .entityBox{{fill:var(--mainBkg);stroke:var(--nodeBorder);}}\
{id} .relationshipLabelBox{{fill:var(--tertiaryColor);opacity:0.7;background-color:var(--tertiaryColor);}}\
{id} .relationshipLabelBox rect{{opacity:0.5;}}\
{id} .labelBkg{{background-color:{label_background};}}\
{id} .edgeLabel{{background-color:{edge_label_background};}}\
{id} .edgeLabel .label rect{{fill:{edge_label_background};}}\
{id} .edgeLabel .label text{{fill:var(--textColor);}}\
{id} .edgeLabel .label{{fill:var(--nodeBorder);font-size:14px;}}\
{id} .label{{font-family:{font};color:{label_text_color};}}\
{id} .edge-pattern-dashed{{stroke-dasharray:8,8;}}\
{id} .node rect,{id} .node circle,{id} .node ellipse,{id} .node polygon{{fill:var(--mainBkg);stroke:var(--nodeBorder);stroke-width:{entity_stroke};}}\
{id} .relationshipLine{{stroke:var(--lineColor);stroke-width:{entity_stroke};fill:none;}}\
{id} .marker{{fill:none !important;stroke:var(--lineColor) !important;stroke-width:1;}}\
{id} [data-look=neo].labelBkg{{background-color:rgba({tertiary_fade});}}\
{id} .cluster rect{{fill:var(--clusterBkg);stroke:var(--clusterBorder);stroke-width:1px;}}\
{id} .cluster text{{fill:var(--titleColor);}}\
{id} .cluster-label text{{fill:var(--titleColor);}}\
{id} .node .neo-node{{stroke:var(--nodeBorder);}}\
{id} [data-look=\"neo\"].node rect,{id} [data-look=\"neo\"].cluster rect,{id} [data-look=\"neo\"].node polygon{{stroke:var(--nodeBorder);filter:{shadow};}}\
{id} [data-look=\"neo\"].swimlane.cluster rect{{filter:none;}}\
{id} [data-look=\"neo\"].node path{{stroke:var(--nodeBorder);stroke-width:{stroke_width};}}\
{id} [data-look=\"neo\"].node .outer-path{{filter:{shadow};}}\
{id} [data-look=\"neo\"].node .neo-line path{{stroke:var(--nodeBorder);filter:none;}}\
{id} [data-look=\"neo\"].node circle{{stroke:var(--nodeBorder);filter:{shadow};}}\
{id} [data-look=\"neo\"].node circle .state-start{{fill:#000000;}}\
{id} [data-look=\"neo\"].icon-shape .icon{{fill:var(--nodeBorder);filter:{shadow};}}\
{id} [data-look=\"neo\"].icon-shape .icon-neo path{{stroke:var(--nodeBorder);filter:{shadow};}}\
{id}{{--mermaid-font-family: {font};}}"
    );
    write_design_rules(&mut css, &id);
    if let Some(mono) = families.iter().find(|font| font.family == FontFamily::Mono) {
        let _ = write!(
            css,
            "{id} .attribute-type{{font-family:{};}}",
            mono.css_family
        );
    }
    assemble_stylesheet(svg_id, families, css, false)
}

/// The rules of the default rendering, after the entity rules
/// (`docs/decisions/0023-the-default-rendering.md`): flat entity cards, key badges, and relationship
/// strokes, markers, and labels. Inline styles override entity paint.
fn write_design_rules(out: &mut String, id: &str) {
    let node_width = design::NODE_STROKE_WIDTH;
    let edge_width = design::EDGE_STROKE_WIDTH;
    let thick_width = design::THICK_EDGE_STROKE_WIDTH;
    let header_fill =
        "color-mix(in srgb,var(--entityHeaderAccent) 15%,var(--entityHeaderBase,var(--mainBkg)))";
    let _ = write!(
        out,
        "{id} .edge-thickness-normal,{id} .relationshipLine{{stroke-width:{edge_width};}}\
{id} .edge-thickness-thick{{stroke-width:{thick_width};}}\
{id} .edge-pattern-dashed{{stroke-dasharray:5 4 !important;}}\
{id} .node rect,{id} .node polygon,{id} .node path,{id} [data-look=\"neo\"].node path{{stroke-width:{node_width};}}\
{id} [data-look].node .entity-card,{id} .node .entity-card rect.outline{{filter:none;}}\
{id} .node .entity-card rect.outline{{stroke:color-mix(in srgb,var(--nodeBorder) 52%,{header_fill});}}\
{id} .node .entity-empty rect.outline,{id} .node path.entity-header{{fill:{header_fill};}}\
{id} .node path.entity-header{{stroke:none;filter:none;}}\
{id} .node line.divider{{stroke:var(--entityDivider);stroke-width:1px;}}\
{id} .node .name text,{id} .node .attribute-name text{{fill:var(--nodeTextColor,var(--textColor));}}\
{id} .attribute-type text,{id} .attribute-comment text{{fill:var(--titleColor);}}\
{id} .node .key-badge rect{{fill:var(--keyFill,{header_fill});stroke:none;filter:none;}}\
{id} .node .key-badge text{{fill:var(--keyText,var(--titleColor));}}\
{id} .key-pk{{--keyFill:var(--pkFill);--keyText:var(--pkText);}}\
{id} .key-fk{{--keyFill:var(--fkFill);--keyText:var(--fkText);}}\
{id} .key-uk{{--keyFill:var(--ukFill);--keyText:var(--ukText);}}\
{id} .marker.er .design-line{{fill:none;stroke:var(--lineColor);stroke-width:{edge_width};stroke-linecap:butt;stroke-linejoin:round;stroke-dasharray:none;}}\
{id} .marker.er .design-ring{{fill:var(--background);stroke:var(--lineColor);stroke-width:{edge_width};stroke-dasharray:none;}}\
{id} .edgeLabel .label text{{fill:var(--titleColor);}}\
{id} .edgeLabel rect.background,{id} .edgeLabel[data-look] rect.background{{fill:none;stroke:none;opacity:1;}}\
{id} [data-look=\"neo\"].cluster rect{{stroke:var(--clusterBorder);filter:none;}}\
{id}-drop-shadow feDropShadow,{id}-drop-shadow-small feDropShadow{{flood-color:var(--floodColor);flood-opacity:1;}}"
    );
}

/// Appends the custom properties of the default rendering: the color tokens of each set and the
/// page's ground, which fills a marker's ring, with the default's own properties for its tone. With
/// a light and a dark set, the values that differ are `light-dark()` pairs.
fn write_design_properties(css: &mut String, id: &str, theme: ThemeView<'_>, tone: Tone) {
    let write_block = |out: &mut String, tokens: &ThemeTokens, tone: Tone| {
        out.push_str(id);
        out.push('{');
        for (name, token) in color_tokens(tokens)
            .into_iter()
            .chain([("background", &tokens.background)])
        {
            if let Some(color) = token.text() {
                let _ = write!(out, "--{name}:{color};");
            }
        }
        out.push_str(design::declarations(tone));
        let blue = tone.blue();
        let _ = write!(
            out,
            "--entityHeaderAccent:{};--fkFill:{};--fkText:{};",
            blue.overlay, blue.tint, blue.ink
        );
        out.push_str(match tone {
            Tone::Light => {
                "--entityDivider:#D2DAE6;\
                --pkFill:#DCEEE4;--pkText:#156346;\
                --ukFill:#F9E9DF;--ukText:#8D400F;"
            }
            Tone::Dark => {
                "--entityDivider:#3B5166;\
                --pkFill:#223D34;--pkText:#9BDAB8;\
                --ukFill:#493428;--ukText:#F4BEA0;"
            }
        });
        out.push('}');
    };
    match theme.dark {
        None => write_block(css, theme.light, tone),
        Some(dark) => {
            let mut light_block = String::new();
            write_block(&mut light_block, theme.light, Tone::Light);
            let mut dark_block = String::new();
            write_block(&mut dark_block, dark, Tone::Dark);
            css.push_str(&crate::scheme::both(&light_block, &dark_block));
        }
    }
}

/// The color of a token as `khroma.rgba(channel…, alpha)` writes it: the red, green and blue
/// channels of a hex color, comma-separated, with the alpha left to the caller. A color that is not
/// a hex color gives the channels of white (the reference's `fade` on a named color is not reached by
/// the shipped themes, whose tertiary color is a hex color).
fn fade_channels(token: &Token, alpha: f64) -> String {
    let colour = token.text().unwrap_or_default();
    let (red, green, blue) = hex_channels(&colour).unwrap_or((255, 255, 255));
    format!("{red}, {green}, {blue}, {}", crate::svg::number(alpha))
}

/// The channels of a `#rgb` or `#rrggbb` color.
fn hex_channels(colour: &str) -> Option<(u8, u8, u8)> {
    let digits = colour.strip_prefix('#')?;
    let expanded: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_owned(),
        _ => return None,
    };
    let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&expanded[range], 16).ok();
    Some((channel(0..2)?, channel(2..4)?, channel(4..6)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_color_gives_its_channels() {
        assert_eq!(hex_channels("#ffffff"), Some((255, 255, 255)));
        assert_eq!(hex_channels("#28253D"), Some((0x28, 0x25, 0x3d)));
        assert_eq!(hex_channels("#fff"), Some((255, 255, 255)));
        assert_eq!(hex_channels("red"), None);
    }
}
