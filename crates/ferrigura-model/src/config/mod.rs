//! Configuration of ferrigura.
//!
//! The types and their defaults are generated from the schema that the reference uses, by
//! `build.rs`; the schema stays the single source. [`effective`] computes the configuration of one
//! diagram from the `initialize` settings and the text's directives, in the order the reference
//! applies them, and [`deep_merge`] merges front matter and directives. The differential run
//! (`pnpm -C tools/port port:diff config`) compares the results with the reference; see
//! `docs/decisions/0015-differential-testing.md`.
//!
//! [`typed`] reads a whole configuration into [`MermaidConfig`]. A renderer reads the top level
//! with [`typed_top`] and each section it needs with [`typed_section`] instead: the result is the
//! same but for the theme variables, which it reads as theme tokens, and a program that draws few
//! diagram types then links the reading code of their sections only (decision 0020).

mod generated {
    include!(concat!(env!("OUT_DIR"), "/config_schema.rs"));
}

mod layers;
mod lenient;

pub use generated::*;
pub use layers::{
    ResolvedThemeVariables, SiteConfig, assign_with_depth, deep_merge, effective,
    sanitize_directive, sanitize_grid_placements, user_theme_variables,
};
pub use lenient::{ConfigWarning, Outcome};

use std::sync::LazyLock;

use crate::value::Value;

/// Bound a site or diagram configuration before theme tokens, CSS and layout read it. ELK measures
/// separations in signed 32-bit integers, including sums of many nodes and their labels.
pub fn bound_layout_sizes(config: &mut Value) {
    const MAX_FONT: f64 = 4096.0;
    const MAX_DISTANCE: f64 = 65536.0;

    fn bound(value: Option<&mut Value>, limit: f64) {
        match value {
            Some(Value::Number(size)) => *size = size.clamp(0.0, limit),
            Some(Value::String(text)) => {
                if let Some(size) = lenient::js_number(text)
                    && (size < 0.0 || size > limit)
                {
                    *text = size.clamp(0.0, limit).to_string();
                }
            }
            _ => {}
        }
    }

    bound(config.get_mut("fontSize"), MAX_FONT);
    if let Some(font) = config
        .get_mut("themeVariables")
        .and_then(|theme| theme.get_mut("fontSize"))
    {
        // Theme tokens also accept CSS lengths such as `14px`.
        if let Value::String(text) = font {
            let px = text.trim().strip_suffix("px").unwrap_or(text.trim());
            if let Some(size) = px
                .parse::<f64>()
                .ok()
                .or_else(|| crate::theme::tokens::leading_integer(text))
                && !(0.0..=MAX_FONT).contains(&size)
            {
                *text = format!("{}px", size.clamp(0.0, MAX_FONT));
            }
        } else {
            bound(Some(font), MAX_FONT);
        }
    }
    for key in ["flowchart", "state", "class", "er", "mindmap"] {
        let Some(section) = config.get_mut(key) else {
            continue;
        };
        bound(section.get_mut("fontSize"), MAX_FONT);
        for key in [
            "minNodeWidth",
            "minEntityWidth",
            "wrappingWidth",
            "padding",
            "entityPadding",
            "nodeSpacing",
            "rankSpacing",
        ] {
            bound(section.get_mut(key), MAX_DISTANCE);
        }
    }
}

/// The reference's defaults that its schema does not hold, as a JSON object. See `ts_defaults.json`.
const TS_DEFAULTS: &str = include_str!("ts_defaults.json");

/// The defaults of every key, computed once per process. See [`defaults`].
static DEFAULTS: LazyLock<Value> = LazyLock::new(|| {
    // `DEFAULTS_JSON` is what serializing `MermaidConfig::default()` gives, computed by `build.rs`;
    // serializing here would link the serialization of every section.
    let mut value =
        Value::from(serde_json::from_str::<serde_json::Value>(DEFAULTS_JSON).unwrap_or_default());
    let overrides =
        Value::from(serde_json::from_str::<serde_json::Value>(TS_DEFAULTS).unwrap_or_default());
    layers::assign_with_depth(&mut value, &overrides, 2);
    value
});

/// The defaults of every key: the schema's defaults, with the reference's TypeScript-only defaults
/// on top. This is a copy of the defaults that `cached_defaults` shares.
#[must_use]
pub fn defaults() -> Value {
    cached_defaults().clone()
}

/// The defaults of every key, borrowed. They are computed once per process, so that reading the
/// configuration does not rebuild them on every render.
pub(crate) fn cached_defaults() -> &'static Value {
    &DEFAULTS
}

/// The options of the schema, as the lenient reader walks them. Built once per process.
static SCHEMA: LazyLock<lenient::Schema> = LazyLock::new(|| lenient::Schema::new(FIELD_TYPES));

/// The typed view of a configuration, and the values of the wrong type that it read or replaced.
/// See [`typed_with_warnings`].
#[derive(Debug, Clone, PartialEq)]
pub struct TypedConfig {
    /// The configuration, with a value of its type for every option that the types name.
    pub config: MermaidConfig,
    /// The values that were read or replaced, in the order of the options. Empty when every value
    /// has its type.
    pub warnings: Vec<ConfigWarning>,
}

/// Whether `key` is a top-level configuration option (not a diagram section).
pub(crate) fn is_top_key(key: &str) -> bool {
    TOP_KEYS.binary_search(&key).is_ok()
}

/// The typed view of a configuration value. It never fails for a value of the wrong type, and it
/// ignores the warnings; [`typed_with_warnings`] returns them.
///
/// # Errors
///
/// Returns an error only when the configuration is not an object, which [`effective`] never returns.
pub fn typed(value: &Value) -> Result<MermaidConfig, serde_json::Error> {
    let mut read = value.clone();
    lenient::read_types_quiet(&mut read, cached_defaults(), &SCHEMA);
    serde::Deserialize::deserialize(read)
}

/// The typed view of a configuration value, with the values of the wrong type that were read or
/// replaced. Keys that the types do not name are ignored, and a non-finite number reads into an
/// `f64` field as it is. A value of the wrong type never fails: a string that JavaScript reads as
/// a finite number is read as that number, where the schema asks for a number or an integer (the
/// integer only when whole), and any other value is replaced by the option's default. Each such
/// value is reported; the rule is documented in the `lenient` module.
///
/// # Errors
///
/// Returns an error only when the configuration is not an object, which [`effective`] never returns.
pub fn typed_with_warnings(value: &Value) -> Result<TypedConfig, serde_json::Error> {
    let mut read = value.clone();
    let warnings = lenient::read_types(&mut read, cached_defaults(), &SCHEMA);
    let config: MermaidConfig = serde::Deserialize::deserialize(read)?;
    Ok(TypedConfig { config, warnings })
}

/// Reports values that the typed reader coerces, replaces, or drops, without deserializing
/// the resulting configuration.
#[must_use]
pub fn type_warnings(value: &Value) -> Vec<ConfigWarning> {
    lenient::read_types(&mut value.clone(), cached_defaults(), &SCHEMA)
}

/// The top level of a configuration value, typed: every option that is not a section, except
/// `themeVariables`, which is left `None`. It reads as [`typed`] reads the same options, and never
/// fails for a value of the wrong type. The theme variables are read as
/// [`ThemeTokens`](crate::theme::ThemeTokens) instead; copying and typing them here would cost as
/// much as the rest of the top level.
///
/// # Errors
///
/// Returns an error only when the configuration is not an object, which [`effective`] never returns.
pub fn typed_top(value: &Value) -> Result<MermaidConfigTop, serde_json::Error> {
    let mut read = match value {
        Value::Object(map) => Value::Object(
            TOP_KEYS
                .iter()
                .filter(|key| **key != "themeVariables")
                .filter_map(|key| {
                    map.get(*key)
                        .map(|option| ((*key).to_owned(), option.clone()))
                })
                .collect(),
        ),
        other => other.clone(),
    };
    lenient::read_types_quiet(&mut read, cached_defaults(), &SCHEMA);
    serde::Deserialize::deserialize(read)
}

/// One section of a configuration value, typed: the options below `key`, such as `"pie"` for a
/// [`PieDiagramConfig`]. It reads as [`typed`] reads the same section, so `T` must be the type of
/// that section in [`MermaidConfig`]. An absent section gives the type's defaults.
///
/// # Errors
///
/// Returns an error only when the section cannot be read into `T`, which does not happen for the
/// type of the section: a value of the wrong type is replaced by its default before.
pub fn typed_section<T>(value: &Value, key: &str) -> Result<T, serde_json::Error>
where
    T: serde::de::DeserializeOwned + Default,
{
    let Some(section) = value.get(key) else {
        return Ok(T::default());
    };
    let mut section = section.clone();
    if !lenient::read_section_quiet(&mut section, key, cached_defaults(), &SCHEMA) {
        return Ok(T::default());
    }
    serde::Deserialize::deserialize(section)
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
    fn the_defaults_are_valid_json_for_the_typed_view() {
        assert!(serde_json::from_str::<serde_json::Value>(TS_DEFAULTS).is_ok());
        let config = typed(&defaults()).expect("the defaults read back into the types");
        assert_eq!(config.pie.text_position, 0.75);
    }

    #[test]
    fn the_field_types_list_each_option_once_and_its_parents_first() {
        // The reader's schema is a tree with one node per path, and it visits an option after the
        // options above it, as the list does: a path is listed once, and a parent that is listed comes
        // before the options below it.
        for (index, (path, _)) in FIELD_TYPES.iter().enumerate() {
            assert!(
                FIELD_TYPES[..index]
                    .iter()
                    .all(|(earlier, _)| earlier != path),
                "{path:?} is listed twice"
            );
            for depth in 1..path.len() {
                let parent = &path[..depth];
                if let Some(at) = FIELD_TYPES.iter().position(|(listed, _)| listed == &parent) {
                    assert!(at < index, "{parent:?} comes after {path:?}");
                }
            }
        }
    }

    #[test]
    fn config_keys_are_sorted_and_unique() {
        assert!(CONFIG_KEYS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn top_keys_are_sorted_and_unique() {
        assert!(TOP_KEYS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn config_keys_name_the_schema_and_the_reference_only_keys() {
        for key in [
            "theme",
            "pie",
            "textPosition",
            "fontFamily",
            "primaryColor",
            "treemap",
        ] {
            assert!(CONFIG_KEYS.contains(&key), "missing {key}");
        }
        for key in ["secure", "dompurifyConfig"] {
            assert!(!CONFIG_KEYS.contains(&key), "unexpected {key}");
        }
    }

    #[test]
    fn defaults_hold_the_schema_and_typescript_values() {
        let value = defaults();
        assert_eq!(value["theme"], json!("default"));
        assert_eq!(value["pie"]["useWidth"], json!(984));
        assert_eq!(value["securityLevel"], json!("strict"));
    }

    #[test]
    fn the_defaults_have_the_types_the_schema_gives_them() {
        let read = typed_with_warnings(&defaults()).expect("the defaults are an object");
        assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    }

    #[test]
    fn a_numeric_string_for_flowchart_rank_spacing_is_read_as_its_number() {
        // The e2e fixture `visual-check/23`: `flowchart.rankSpacing: '100'` in its front matter.
        let value = json!({ "flowchart": { "rankSpacing": "100" } });
        let read = typed_with_warnings(&value).expect("a configuration object");
        assert_eq!(read.config.flowchart.rank_spacing, 100);
        assert_eq!(read.warnings.len(), 1);
        assert_eq!(read.warnings[0].path, "flowchart.rankSpacing");
        assert_eq!(read.warnings[0].outcome, Outcome::Read(100.0));
        assert_eq!(
            typed(&value)
                .expect("a configuration object")
                .flowchart
                .rank_spacing,
            100
        );
    }

    #[test]
    fn values_of_the_wrong_type_never_fail_the_typed_view() {
        let value = json!({
            "theme": 5,
            "logLevel": true,
            "fontSize": "big",
            "secure": "theme",
            "flowchart": "not a section",
            "pie": { "textPosition": true, "useMaxWidth": "maybe", "donutHole": "0.25" },
        });
        let read = typed_with_warnings(&value).expect("a configuration object");
        let defaults = typed_with_warnings(&defaults())
            .expect("the defaults")
            .config;
        assert_eq!(read.config.flowchart, defaults.flowchart);
        assert_eq!(read.config.font_size, defaults.font_size);
        assert_eq!(read.config.pie.text_position, defaults.pie.text_position);
        assert_eq!(read.config.pie.donut_hole, 0.25);
        // The options are visited in the order of the schema's keys, parents first.
        let paths: Vec<&str> = read.warnings.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "flowchart",
                "fontSize",
                "logLevel",
                "pie.donutHole",
                "pie.textPosition",
                "pie.useMaxWidth",
                "secure",
                "theme",
            ]
        );
        let donut = read
            .warnings
            .iter()
            .find(|w| w.path == "pie.donutHole")
            .map(|w| &w.outcome);
        assert_eq!(donut, Some(&Outcome::Read(0.25)));
    }

    #[test]
    fn a_union_option_keeps_a_string_and_a_number() {
        let read = typed_with_warnings(&json!({ "logLevel": "debug" })).expect("an object");
        assert!(read.warnings.is_empty());
    }

    #[test]
    fn a_configuration_that_is_not_an_object_is_an_error() {
        assert!(typed(&Value::Null).is_err());
    }

    #[test]
    fn the_generated_defaults_json_is_the_serialized_defaults() {
        let generated: serde_json::Value = serde_json::from_str(DEFAULTS_JSON).expect("valid JSON");
        let serialized = serde_json::to_value(MermaidConfig::default()).expect("serializable");
        assert_eq!(Value::from(generated), Value::from(serialized));
    }

    #[test]
    fn the_top_keys_are_the_options_that_are_not_sections() {
        let serialized = serde_json::to_value(MermaidConfigTop::default()).expect("serializable");
        let mut keys: Vec<&str> = TOP_KEYS.to_vec();
        keys.sort_unstable();
        for key in serialized.as_object().expect("an object").keys() {
            assert!(
                keys.binary_search(&key.as_str()).is_ok(),
                "{key} is not listed"
            );
        }
        assert!(!keys.contains(&"pie") && !keys.contains(&"flowchart") && !keys.contains(&"elk"));
    }

    /// Configurations to read section by section and whole: the defaults, values of the wrong type,
    /// numeric strings and options the schema does not name.
    fn samples() -> Vec<Value> {
        let odd = json!({
            "theme": 5,
            "look": "neo",
            "fontSize": "18",
            "htmlLabels": "yes",
            "layout": "elk",
            "flowchart": { "rankSpacing": "100", "curve": 3, "unknown": true },
            "pie": { "textPosition": true, "useMaxWidth": "maybe", "donutHole": "0.25" },
            "sequence": "not a section",
            "elk": { "mergeEdges": "no", "nodePlacementStrategy": "SIMPLE" },
            "gantt": { "barHeight": "30", "axisFormat": 7 },
            "themeVariables": { "primaryColor": "#336699" },
        });
        let mut merged = defaults();
        deep_merge(&mut merged, &odd);
        vec![defaults(), odd, merged, json!({})]
    }

    #[test]
    fn reading_section_by_section_gives_what_reading_the_whole_gives() {
        for value in samples() {
            let whole = typed(&value).expect("an object");
            let top = typed_top(&value).expect("an object");
            assert_eq!(top.look, whole.look);
            assert_eq!(top.theme, whole.theme);
            assert_eq!(top.font_family, whole.font_family);
            assert_eq!(top.font_size, whole.font_size);
            assert_eq!(top.security_level, whole.security_level);
            assert_eq!(top.layout, whole.layout);
            assert_eq!(top.html_labels, whole.html_labels);
            assert_eq!(top.theme_variables, None);
            assert_eq!(
                typed_section::<FlowchartDiagramConfig>(&value, "flowchart").unwrap(),
                whole.flowchart
            );
            assert_eq!(
                typed_section::<PieDiagramConfig>(&value, "pie").unwrap(),
                whole.pie
            );
            assert_eq!(
                typed_section::<SequenceDiagramConfig>(&value, "sequence").unwrap(),
                whole.sequence
            );
            assert_eq!(
                typed_section::<MermaidConfigElk>(&value, "elk").unwrap(),
                whole.elk
            );
            assert_eq!(
                typed_section::<GanttDiagramConfig>(&value, "gantt").unwrap(),
                whole.gantt
            );
            assert_eq!(
                typed_section::<WardleyDiagramConfig>(&value, "wardley-beta").unwrap(),
                whole.wardley_beta
            );
        }
    }
}
