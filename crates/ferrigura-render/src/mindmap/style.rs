//! The style sheet of a mindmap. Every selector starts with the diagram's id (decision 0011),
//! and per-section colors come from OKLCH hues with user `cScale<i>`, `cScalePeer<i>`,
//! `cScaleLabel<i>`, `git0`, and `gitBranchLabel0` overrides.

use std::fmt::Write as _;

use ferrigura_model::theme::{ThemeTokens, Token};

/// Generate one color per actual section, using the same hue in both schemes.
pub(super) fn branch_rules(
    id: &str,
    theme: crate::context::ThemeView<'_>,
    tone: crate::style::Tone,
    count: usize,
    bare_root: bool,
    overrides: &dyn Fn(&str) -> bool,
) -> String {
    let rules = |tokens: &ThemeTokens, dark: bool| {
        let ink = if dark { "#e7eefb" } else { "#1b2944" };
        let paper = if dark { "#15243b" } else { "#ffffff" };
        let mut css = format!("#{id} .edge{{stroke-width:2.1;fill:none;stroke-linecap:round;}}");
        for section in 0..count {
            let index = section + 1;
            let colors = super::palette::branch(section, count, dark);
            let custom = |name: &str, token: &Token, default: String| {
                if overrides(&format!("{name}{index}")) {
                    token.text().unwrap_or(default)
                } else {
                    default
                }
            };
            let fill = custom("cScale", tokens.c_scale.get(index), colors.fill);
            let line = custom("cScalePeer", tokens.c_scale_peer.get(index), colors.line);
            let label = custom("cScaleLabel", tokens.c_scale_label.get(index), colors.text);
            let leaf = if overrides(&format!("cScaleLabel{index}")) {
                &label
            } else {
                ink
            };
            let _ = write!(
                css,
                "#{id} .section-{section} rect,#{id} .section-{section} path,#{id} .section-{section} circle,#{id} .section-{section} polygon{{fill:{fill};stroke:{line};stroke-width:1.25;}}\
             #{id} .section-{section} text{{fill:{label};}}\
             #{id} .section-{section}.studio-leaf text{{fill:{leaf};}}\
             #{id} .section-edge-{section}{{stroke:{line};}}\
             #{id} .section-edge-{section}.mindmap-stem{{fill:{line};stroke:none;}}"
            );
        }
        let accent = !bare_root || overrides("git0") || overrides("accentColor");
        let root = if accent {
            tokens.git.get(0).text().unwrap_or_default()
        } else {
            ink.to_owned()
        };
        let root_text = if accent || overrides("gitBranchLabel0") {
            tokens.git_branch_label.get(0).text().unwrap_or_default()
        } else {
            paper.to_owned()
        };
        let _ = write!(
            css,
            "#{id} .section-root rect,#{id} .section-root path,#{id} .section-root circle,#{id} .section-root polygon{{fill:{root};stroke:{root};}}\
         #{id} .section-root text{{fill:{root_text};}}\
         #{id} .mindmap-node.studio-root rect,#{id} .mindmap-node.studio-branch rect{{stroke:none;}}\
         #{id} .mindmap-node.studio-leaf rect{{fill:none;stroke:none;}}"
        );
        css
    };
    let light = rules(theme.light, matches!(tone, crate::style::Tone::Dark));
    if let Some(dark) = theme.dark {
        let merged = crate::scheme::both(&light, &rules(dark, true));
        merged
            .trim_start_matches("svg:root{color-scheme:light dark;}")
            .to_owned()
    } else {
        light
    }
}
