//! Configuration carried by the text: the front matter `config` block and the `%%{init}%%`,
//! `%%{initialize}%%` and `%%{wrap}%%` directives.
//!
//! Ported from `packages/mermaid/src/preprocess.ts` (`processFrontmatter`, `processDirectives`,
//! `preprocessDiagram`), `utils.ts` (`detectDirective`, `detectInit`) and
//! `diagram-api/frontmatter.ts`. The result is `config` of `preprocessDiagram`: the front matter
//! configuration merged with the directives, with grid placement coordinates checked. The layers of
//! the configuration are in `ferrigura_model::config::effective`.

use std::borrow::Cow;
use std::collections::BTreeMap as Map;

use ferrigura_model::config::{
    assign_with_depth, deep_merge, sanitize_directive, sanitize_grid_placements,
};
use ferrigura_model::value::Value;

use crate::text::{is_js_space, is_line_term, is_word};
use crate::yaml::Yaml;
use crate::{DiagramType, ParseError, detect_prepared, embed, json, preprocess, split_blocks};

/// Reads the configuration that the text carries; see the module documentation. An `init` directive
/// with arguments, in a text that no diagram type is detected in, is an error.
pub fn read(text: &str) -> Result<Value, ParseError> {
    let prepared = preprocess::prepare(text)?;
    read_prepared(&prepared, detect_prepared(&prepared))
}

/// Reads configuration from a prepared source and its detected diagram type. The directives of its
/// embedded diagrams are not a part of it, nor is a text in a JSON or YAML document or in one of
/// its paths that looks like one.
pub fn read_prepared(
    prepared: &preprocess::Prepared,
    diagram: Option<DiagramType>,
) -> Result<Value, ParseError> {
    let prepared = match diagram {
        Some(kind @ (DiagramType::Flowchart | DiagramType::State)) => {
            &*embed::ready(prepared, |source| split_blocks(source, kind))
        }
        _ => prepared,
    };
    let front_matter = front_matter_config(&prepared.front_matter);
    let found = match diagram {
        Some(DiagramType::Json) => directives(&json::without_data(&prepared.text)),
        Some(DiagramType::Yaml) => directives(&json::yaml::without_data(&prepared.text)),
        _ => directives(&prepared.text),
    };
    let diagram = diagram.map(DiagramType::config_key);
    let mut directive =
        detect_init_from(&found, diagram)?.unwrap_or_else(|| Value::Object(Map::new()));
    if let (Some(wrap), Value::Object(map)) = (detect_wrap_from(&found), &mut directive) {
        map.insert("wrap".to_owned(), Value::Bool(wrap));
    }

    let mut merged = Value::Object(Map::new());
    deep_merge(&mut merged, &front_matter);
    deep_merge(&mut merged, &directive);
    check_grid(&mut merged)?;
    Ok(merged)
}

fn check_grid(config: &mut Value) -> Result<(), ParseError> {
    if let Some(placements) = config
        .get_mut("grid")
        .and_then(|grid| grid.get_mut("placements"))
    {
        sanitize_grid_placements(placements).map_err(|message| ParseError {
            line: 1,
            column: 1,
            message,
        })?;
    }
    Ok(())
}

/// The `config` block of the front matter, with the legacy `displayMode` placed in `gantt`, as
/// `processFrontmatter` does. Only a mapping is read as a block.
fn front_matter_config(fields: &[(String, Yaml)]) -> Value {
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    let mut config = match field("config") {
        Some(Yaml::Mapping(pairs)) => pairs
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(value)))
            .collect(),
        _ => Map::new(),
    };
    if let Some(mode) = field("displayMode").and_then(Yaml::truthy_string) {
        let gantt = config
            .entry("gantt".to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(gantt) = gantt {
            gantt.insert("displayMode".to_owned(), Value::String(mode));
        }
    }
    Value::Object(config)
}

/// `detectInit`: the arguments of the `init` and `initialize` directives, merged in order, with
/// the `config` key moved under the diagram's section. `None` when there is none, or when the
/// arguments are not an object.
///
/// The reference calls `detectType` on the text whenever the arguments are truthy (or several
/// directives are given), and `detectType` throws when no diagram type is detected: then the text
/// has no configuration, and this is an error, as `preprocessDiagram` makes it.
fn detect_init_from(
    found: &[Directive],
    diagram: Option<&str>,
) -> Result<Option<Value>, ParseError> {
    let inits: Vec<&Directive> = found
        .iter()
        .filter(|directive| is_init_type(&directive.kind))
        .collect();
    let (mut results, reaches_detect) = match inits.as_slice() {
        [] => return Ok(None),
        [only] => (only.args.clone(), is_truthy(&only.args)),
        many => {
            let mut args = Value::Array(
                many.iter()
                    .map(|directive| directive.args.clone())
                    .collect(),
            );
            if let Value::Array(items) = &mut args {
                for item in items {
                    check_grid(item)?;
                }
            }
            sanitize_directive(&mut args);
            let mut merged = Value::Object(Map::new());
            assign_with_depth(&mut merged, &args, 2);
            (merged, true)
        }
    };
    if reaches_detect && diagram.is_none() {
        return Err(ParseError {
            line: 1,
            column: 1,
            message: "no diagram type detected for an init directive".to_owned(),
        });
    }
    let Value::Object(map) = &mut results else {
        return Ok(None);
    };
    if let Some(config) = map.remove("config")
        && let Some(key) = diagram
    {
        map.insert(key.to_owned(), config);
    }
    Ok(Some(results))
}

/// JavaScript's truthiness of a directive's arguments: `null`, `false`, zero, `NaN` and the empty
/// string are falsy.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => *number != 0.0 && !number.is_nan(),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `wrap` as Mermaid 13 sets it: `Some(true)` when a directive is named exactly `wrap`, `None`
/// otherwise.
fn detect_wrap_from(found: &[Directive]) -> Option<bool> {
    found
        .iter()
        .any(|directive| directive.kind == "wrap")
        .then_some(true)
}

/// Whether a directive sets configuration: Mermaid 13 takes the names `init` and `initialize`
/// exactly, where Mermaid 12 took `init` anywhere in the name (`reinit`).
fn is_init_type(kind: &str) -> bool {
    matches!(kind, "init" | "initialize")
}

/// A directive as `detectDirective` returns it.
struct Directive {
    kind: String,
    args: Value,
}

/// `detectDirective(text)`: every `%%{ … }%%` directive in the text, in order. A directive whose
/// arguments are not JSON is left out, as Mermaid 13 drops it with `INVALID_DIRECTIVE`; Mermaid 12
/// dropped every directive then.
fn directives(text: &str) -> Vec<Directive> {
    if !text.contains("%%{") && !text.contains("%%}%%") {
        return Vec::new();
    }
    let cleaned = remove_comment_lines(text.trim());
    if !cleaned.contains("%%{") {
        return Vec::new();
    }
    let replaced: Cow<'_, str> = if cleaned.contains('\'') {
        Cow::Owned(cleaned.replace('\'', "\""))
    } else {
        cleaned
    };
    let chars: Vec<char> = replaced.chars().collect();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(next) = next_directive(&chars, from) {
        from = next.end;
        let args = match next.args {
            Args::None => Value::Null,
            Args::Word(word) => Value::String(word),
            Args::Json(json) => match serde_json::from_str::<serde_json::Value>(json.trim()) {
                Ok(json) => Value::from(json),
                Err(_) => continue,
            },
        };
        found.push(Directive {
            kind: next.kind,
            args,
        });
    }
    found
}

/// The arguments of one directive, before they are parsed.
enum Args {
    None,
    Word(String),
    Json(String),
}

struct Next {
    kind: String,
    args: Args,
    end: usize,
}

/// The first directive at or after `from`, matched as `directiveRegex` matches it.
fn next_directive(chars: &[char], from: usize) -> Option<Next> {
    (from..chars.len().saturating_sub(2))
        .filter(|&start| chars[start..].starts_with(&['%', '%', '{']))
        .find_map(|start| match_directive(chars, start))
}

/// The directive that starts at `start`: `%%{`, the type (`name:` or a bare word), a word or the
/// text up to the closing `}%%`, and the closing `}%%` when it is there.
fn match_directive(chars: &[char], start: usize) -> Option<Next> {
    let word_at = |from: usize| -> usize {
        let mut end = from;
        while end < chars.len() && is_word(chars[end]) {
            end += 1;
        }
        end
    };
    let space_at = |from: usize| -> usize {
        let mut end = from;
        while end < chars.len() && is_js_space(chars[end]) {
            end += 1;
        }
        end
    };

    let type_start = space_at(start + 3);
    let type_end = word_at(type_start);
    if type_end == type_start {
        return None;
    }
    let kind: String = chars[type_start..type_end].iter().collect();
    let after_type = space_at(type_end);
    let after_name = if chars.get(after_type) == Some(&':') {
        after_type + 1
    } else {
        type_end
    };

    let args_start = space_at(after_name);
    let word_end = word_at(args_start);
    let (args, content_end) = if word_end > args_start {
        let word: String = chars[args_start..word_end].iter().collect();
        (Args::Word(word), word_end)
    } else {
        let json_end = json_content_end(chars, args_start);
        if json_end > args_start {
            let json: String = chars[args_start..json_end].iter().collect();
            (Args::Json(json), json_end)
        } else {
            (Args::None, args_start)
        }
    };

    let mut end = space_at(content_end);
    if starts_with(chars, end, &['}', '%', '%']) {
        end += 3;
    }
    Some(Next { kind, args, end })
}

/// Where the free text of a directive stops: before the first `}%%`, or at a line break that is
/// not `\r\n` or `\n`, which the reference's `.` cannot cross.
fn json_content_end(chars: &[char], from: usize) -> usize {
    let mut i = from;
    while i < chars.len() {
        if starts_with(chars, i, &['}', '%', '%']) {
            break;
        }
        match chars[i] {
            '\n' => i += 1,
            '\r' if chars.get(i + 1) == Some(&'\n') => i += 2,
            c if is_line_term(c) => break,
            _ => i += 1,
        }
    }
    i
}

/// `commentWithoutDirectives` of `detectDirective`: a `%%}%%` line is removed with its line break.
fn remove_comment_lines(text: &str) -> Cow<'_, str> {
    if !text.contains("%%}%%") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while pos < text.len() {
        let rest = &text[pos..];
        let (line_end, next_pos, ends_with_lf) = match rest.find(is_line_term) {
            Some(rel) => {
                let ch = rest[rel..].chars().next().unwrap_or('\n');
                (pos + rel, pos + rel + ch.len_utf8(), ch == '\n')
            }
            None => (text.len(), text.len(), false),
        };
        let line = &text[pos..line_end];
        if ends_with_lf && let Some(comment_rel) = line.find("%%}%%") {
            out.push_str(&line[..comment_rel]);
        } else {
            out.push_str(&text[pos..next_pos]);
        }
        pos = next_pos;
    }
    Cow::Owned(out)
}

fn starts_with(chars: &[char], at: usize, pattern: &[char]) -> bool {
    chars.get(at..at + pattern.len()) == Some(pattern)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `serde_json::json!`, as a configuration value.
    macro_rules! json {
        ($($tokens:tt)*) => {
            Value::from(serde_json::json!($($tokens)*))
        };
    }

    #[test]
    fn grid_coordinates_must_be_safe_integers() {
        let front =
            "---\nconfig:\n  grid:\n    placements:\n      A: { row: 0.5 }\n---\nflowchart TB\nA";
        let init = r#"%%{init: {"grid": {"placements": {"A": [{"column": 0}, {"column": 9007199254740992}]}}}}%%
flowchart TB
A"#;
        assert!(read(front).unwrap_err().message.contains("invalid row"));
        let err = read(init).unwrap_err();
        assert!(err.message.contains("invalid column"));
        assert!(err.message.contains("A[1]"));
        assert!(read(&init.replace("9007199254740992", "-9007199254740991")).is_ok());
    }

    #[test]
    fn reads_an_init_directive() {
        let config = read("%%{init: {\"theme\": \"forest\"}}%%\npie\n\"a\": 1").expect("reads");
        assert_eq!(config, json!({ "theme": "forest" }));
    }

    #[test]
    fn reads_initialize_with_single_quotes() {
        let config = read("%%{initialize: {'theme': 'neutral'}}%%\npie").expect("reads");
        assert_eq!(config, json!({ "theme": "neutral" }));
    }

    #[test]
    fn a_directive_overrides_the_front_matter() {
        let text = "---\nconfig:\n  theme: dark\n  look: neo\n---\n%%{init: {\"theme\": \"forest\"}}%%\npie";
        let config = read(text).expect("reads");
        assert_eq!(config, json!({ "theme": "forest", "look": "neo" }));
    }

    #[test]
    fn the_config_key_moves_under_the_diagram_section() {
        let config = read("%%{init: {\"config\": {\"donutHole\": 0.3}}}%%\npie").expect("reads");
        assert_eq!(config, json!({ "pie": { "donutHole": 0.3 } }));
    }

    #[test]
    fn several_init_directives_merge_in_order() {
        let text = "%%{init: {\"theme\": \"dark\"}}%%\n%%{init: {\"theme\": \"forest\", \"look\": \"neo\"}}%%\npie";
        let config = read(text).expect("reads");
        assert_eq!(config, json!({ "theme": "forest", "look": "neo" }));
    }

    /// Mermaid 13 drops only the directive that is not JSON; Mermaid 12 dropped all of them.
    #[test]
    fn invalid_json_drops_only_that_directive() {
        let text = "%%{init: {\"theme\": \"forest\"}}%%\n%%{init: {theme: dark}}%%\npie";
        assert_eq!(read(text).expect("reads"), json!({ "theme": "forest" }));
        let text = "%%{init: {bad json}}%%\n%%{init: {\"theme\": \"dark\"}}%%\npie";
        assert_eq!(read(text).expect("reads"), json!({ "theme": "dark" }));
    }

    /// Mermaid 13 matches directive names exactly.
    #[test]
    fn directive_names_must_match_exactly() {
        let text = "%%{reinit: {\"theme\": \"dark\"}}%%\npie";
        assert_eq!(read(text).expect("reads"), json!({}));
        let text = "%%{init_x: {\"theme\": \"dark\"}}%%\npie";
        assert_eq!(read(text).expect("reads"), json!({}));
        assert_eq!(read("%%{nowrap}%%\npie").expect("reads"), json!({}));
        assert_eq!(
            read("%%{wrapper}%%\n%%{wrap}%%\npie").expect("reads"),
            json!({ "wrap": true })
        );
    }

    #[test]
    fn wrap_directives() {
        assert_eq!(
            read("%%{wrap}%%\npie").expect("reads"),
            json!({ "wrap": true })
        );
        assert_eq!(
            read("%%{wrap}%%\n%%{wrap}%%\npie").expect("reads"),
            json!({ "wrap": true })
        );
        assert_eq!(read("%%{wrapper}%%\npie").expect("reads"), json!({}));
    }

    #[test]
    fn a_directive_without_arguments_adds_nothing() {
        assert_eq!(read("%%{init}%%\npie").expect("reads"), json!({}));
    }

    #[test]
    fn directives_inside_the_diagram_count() {
        let text = "pie\n%%{init: {\"theme\": \"dark\"}}%%\n\"a\": 1";
        assert_eq!(read(text).expect("reads"), json!({ "theme": "dark" }));
    }

    #[test]
    fn display_mode_goes_to_gantt() {
        let config = read("---\ndisplayMode: compact\n---\npie").expect("reads");
        assert_eq!(config, json!({ "gantt": { "displayMode": "compact" } }));
    }

    #[test]
    fn invalid_front_matter_yaml_is_an_error() {
        assert!(read("---\nconfig: [\n---\npie").is_err());
    }

    #[test]
    fn comment_lines_with_directive_closers_are_removed() {
        assert_eq!(remove_comment_lines("%%}%%x\npie"), "pie");
    }
}
