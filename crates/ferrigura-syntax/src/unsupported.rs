//! The headers of the Mermaid diagram types that ferrigura does not draw
//! (`docs/decisions/0024-a-fixed-list-of-diagram-types.md`).
//!
//! The detector of each such type is kept as the reference words it, so that a text of the type is
//! told apart from a text without a header: [`crate::detect_unsupported`] names the type, and the
//! facade refuses the text with an error that names it and lists the types ferrigura draws
//! ([`crate::DiagramType::ALL`]). No header here is also the header of a type that ferrigura draws,
//! so the order of the tests decides nothing.

use crate::{has_keyword_alone, text};

/// The name the error gives a type that ferrigura does not draw, with the test of its header on the
/// text from the header on.
type Header = (&'static str, fn(&str) -> bool);

/// The header of each type that ferrigura does not draw.
const HEADERS: &[Header] = &[
    // `requirement/requirementDetector.ts`: `/^\s*requirement(Diagram)?/`.
    ("requirement", |rest| rest.starts_with("requirement")),
    // Mermaid 13's `block`: `/^\s*block(-beta)?/`, a plain prefix (`blockchain` is a block diagram
    // that its parser then rejects).
    ("block", |rest| rest.starts_with("block")),
    // Mermaid 13's `usecase`: `/^\s*usecase(?:-beta)?(?:\s|$)/`.
    ("use case", |rest| {
        ["usecase", "usecase-beta"]
            .into_iter()
            .any(|keyword| keyword_followed_by(rest, keyword, text::is_js_space))
    }),
    // `agentflow/afDetector.ts`: `/^\s*agentflow(?:-beta)?(?=\s|;|$)/`.
    ("agentflow", |rest| {
        ["agentflow", "agentflow-beta"]
            .into_iter()
            .any(|keyword| keyword_followed_by(rest, keyword, |c| c == ';' || text::is_js_space(c)))
    }),
    // Mermaid 13's `swimlane`: `/^\s*swimlane(?:-beta\b|(?![\w-]))/`.
    ("swimlane", |rest| {
        has_keyword_at_word_boundary(rest, "swimlane-beta") || bare(rest, "swimlane", false)
    }),
    // Mermaid 13's `venn`: `/^\s*venn(?:-beta|(?![\w-]))/`.
    ("venn", |rest| bare_or_beta(rest, "venn", false)),
    // Mermaid 13's `treeView`: `/^\s*treeView(?:-beta|(?![\w-]))/`.
    ("tree view", |rest| bare_or_beta(rest, "treeView", false)),
    // `ishikawa/ishikawaDetector.ts`: `/^\s*ishikawa(-beta)?\b/i`.
    ("ishikawa", is_ishikawa_header),
    // `git/gitGraphDetector.ts`: `/^\s*gitGraph/`.
    ("Git graph", |rest| rest.starts_with("gitGraph")),
    // Mermaid 13's `c4`: `/^\s*C4(Context|Container|Component|Dynamic|Deployment)\b/`, and its
    // `c4beta`: `/^\s*c4-beta(?![\w-])/`.
    ("C4", is_c4_header),
    // `architecture/architectureDetector.ts`: `/^\s*architecture/`.
    ("architecture", |rest| rest.starts_with("architecture")),
    // `cynefin/cynefinDetector.ts`: `/^\s*cynefin-beta(?:[\s:]|$)/`.
    ("cynefin", cynefin_header),
    // `eventmodeling/detector.ts`: `/^\s*eventmodeling/`.
    ("event modeling", |rest| rest.starts_with("eventmodeling")),
    // The four railroad detectors: `/^\s*railroad-beta/i` and its EBNF, ABNF and PEG forms.
    ("railroad", is_railroad_header),
    // Mermaid 13's `wardley`: `/^\s*wardley(?:-beta|(?![\w-]))/i`.
    ("wardley", |rest| bare_or_beta(rest, "wardley", true)),
    // `timeline/detector.ts`: `/^\s*timeline/`.
    ("timeline", |rest| rest.starts_with("timeline")),
    // `user-journey/journeyDetector.ts`: `/^\s*journey/`.
    ("user journey", |rest| rest.starts_with("journey")),
    // `kanban/detector.ts`: `/^\s*kanban/`.
    ("kanban", |rest| rest.starts_with("kanban")),
    // Mermaid 13's `sankey`: `/^\s*sankey(-beta)?/`, a plain prefix.
    ("sankey", |rest| rest.starts_with("sankey")),
    // Mermaid 13's `radar`: `/^\s*radar(?:-beta|(?![\w-]))/`.
    ("radar", |rest| bare_or_beta(rest, "radar", false)),
    // Mermaid 13's `packet`: `/^\s*packet(-beta)?/`, a plain prefix.
    ("packet", |rest| rest.starts_with("packet")),
    // `treemap/detector.ts`: `/^\s*treemap/`.
    ("treemap", |rest| rest.starts_with("treemap")),
    // `info/infoDetector.ts`: `/^\s*info/`.
    ("info", |rest| rest.starts_with("info")),
    // Mermaid 13's `json` and `yaml`: `/^\s*json(?:-beta)?(?![\w-])/`, the same for `yaml`.
    ("JSON", |rest| has_keyword_alone(rest, "json")),
    ("YAML", |rest| has_keyword_alone(rest, "yaml")),
    // Mermaid 13's `zenuml`: `/^\s*zenuml(?![\w-])/`.
    ("ZenUML", |rest| bare(rest, "zenuml", false)),
];

/// The name of the type that ferrigura does not draw whose header starts `rest`, the text from the
/// header on.
pub(crate) fn name(rest: &str) -> Option<&'static str> {
    HEADERS
        .iter()
        .find(|(_, header)| header(rest))
        .map(|(name, _)| *name)
}

/// `^\s*C4(?:Context|Container|Component|Dynamic|Deployment)\b` and `^\s*c4-beta(?![\w-])`, the
/// detectors of `c4` and `c4beta`.
fn is_c4_header(text: &str) -> bool {
    [
        "C4Context",
        "C4Container",
        "C4Component",
        "C4Dynamic",
        "C4Deployment",
    ]
    .iter()
    .any(|header| has_keyword_at_word_boundary(text, header))
        || bare(text, "c4-beta", false)
}

/// `^\s*ishikawa(-beta)?\b` with the `i` flag, the detector of `ishikawa`. The optional `-beta` does
/// not change the outcome: the match ends at a word boundary after `ishikawa`, and a hyphen or the end
/// of the text always gives one. The `i` flag folds ASCII letters only, as it does without `u`.
fn is_ishikawa_header(text: &str) -> bool {
    text.get(..8)
        .is_some_and(|keyword| keyword.eq_ignore_ascii_case("ishikawa"))
        && !matches!(text.as_bytes().get(8), Some(&byte) if byte.is_ascii_alphanumeric() || byte == b'_')
}

/// `^\s*<keyword>\b`, the header test of the swimlane detector: the keyword ends at a
/// word boundary, so an ASCII letter, a digit or `_` after it is not taken, while a hyphen, a space
/// or a non-ASCII character is.
fn has_keyword_at_word_boundary(text: &str, keyword: &str) -> bool {
    text.strip_prefix(keyword).is_some_and(|after| {
        !matches!(after.as_bytes().first(), Some(&byte) if byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

/// `^\s*<keyword>` with the `i` flag, for the detectors that fold case (`railroad`, `wardley`). The
/// fold covers ASCII letters only, as it does without the `u` flag.
fn starts_with_ignore_ascii_case(text: &str, keyword: &str) -> bool {
    text.get(..keyword.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(keyword))
}

/// The four railroad headers of Mermaid 13, with the `i` flag:
/// `^\s*railroad(?:-beta|(?![\w-]|%%\{))` and `^\s*railroad-<form>(?:-beta|(?![\w-]))` for the
/// forms `ebnf`, `abnf` and `peg`.
fn is_railroad_header(text: &str) -> bool {
    ["railroad-ebnf", "railroad-abnf", "railroad-peg"]
        .iter()
        .any(|keyword| bare_or_beta(text, keyword, true))
        || starts_with_ignore_ascii_case(text, "railroad-beta")
        || (bare(text, "railroad", true)
            && !text
                .get("railroad".len()..)
                .is_some_and(|after| after.starts_with("%%{")))
}

/// `^\s*<keyword>(?![\w-])`: the keyword with no ASCII word character or hyphen after it, with the
/// ASCII case folded when `fold` is set (the `i` flag without `u`).
fn bare(text: &str, keyword: &str, fold: bool) -> bool {
    let head = text.get(..keyword.len());
    let matches = if fold {
        head.is_some_and(|head| head.eq_ignore_ascii_case(keyword))
    } else {
        head == Some(keyword)
    };
    matches
        && !matches!(text.as_bytes().get(keyword.len()), Some(&byte) if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// `^\s*<keyword>(?:-beta|(?![\w-]))`, the form Mermaid 13 gives the headers that were `-beta`
/// only: the `-beta` alias with nothing required after it, or the bare keyword alone.
fn bare_or_beta(text: &str, keyword: &str, fold: bool) -> bool {
    let beta = format!("{keyword}-beta");
    let has_beta = if fold {
        starts_with_ignore_ascii_case(text, &beta)
    } else {
        text.starts_with(&beta)
    };
    has_beta || bare(text, keyword, fold)
}

/// Mermaid 13's `^\s*cynefin(?:-beta)?(?:[\s:]|$)` on the text after `stripAnyComments`, as
/// `detectType` matches it (`diagram-api/detectType.ts`, `diagram-api/regexes.ts`). That function
/// replaces a `%%` comment that ends in a line break with a line break, so `cynefin-beta%%note`
/// followed by a line is the header too, and the same comment without a line break after it is
/// not.
fn cynefin_header(text: &str) -> bool {
    ["cynefin-beta", "cynefin"].into_iter().any(|keyword| {
        keyword_followed_by(text, keyword, |c| text::is_js_space(c) || c == ':')
            || text
                .strip_prefix(keyword)
                .and_then(|after| after.strip_prefix("%%"))
                .is_some_and(|comment| comment.contains('\n'))
    })
}

/// Whether `text` starts with `keyword`, and the character after it is absent or accepted by
/// `follows`: `^\s*<keyword>(?:[\s:]|$)` for cynefin and `^\s*<keyword>(?:\s|$)` for use case.
fn keyword_followed_by(text: &str, keyword: &str, follows: impl Fn(char) -> bool) -> bool {
    text.strip_prefix(keyword)
        .is_some_and(|after| match after.chars().next() {
            None => true,
            Some(next) => follows(next),
        })
}
