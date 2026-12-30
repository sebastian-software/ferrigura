//! The layers of configuration: the merges of `assignWithDepth` and `cleanAndMerge`, the sanitizing
//! of directives, and the resolution of the appearance settings. Ported from
//! `packages/mermaid/src/config.ts`, `utils/sanitizeDirective.ts`, `assignWithDepth.ts` and
//! `utils.ts`; the order of the layers is the one `mermaidAPI` applies.

use std::collections::BTreeMap as Map;
use std::sync::{Arc, LazyLock, OnceLock};

use ferroni::Regex;

use super::{CONFIG_KEYS, cached_defaults, is_top_key};
use crate::theme::{Theme, has_overrides};
use crate::value::{Value, drop_iterative};

/// The settings a diagram section may set for its own diagram type.
const APPEARANCE_KEYS: [&str; 3] = ["theme", "look", "layout"];

/// The deepest configuration value nesting that merge and sanitization walks descend into.
const MAX_DEPTH: usize = 128;

/// The themes of the reference, `themes/index.js`.
const THEMES: [&str; 11] = [
    "base",
    "dark",
    "default",
    "forest",
    "neutral",
    "neo",
    "neo-dark",
    "redux",
    "redux-dark",
    "redux-color",
    "redux-dark-color",
];

/// The looks of the reference, `config.ts` `LOOKS`.
const LOOKS: [&str; 3] = ["classic", "handDrawn", "neo"];

/// The configuration after one directive, as `updateCurrentConfig` computes it.
///
/// `site` is what the user passed to `initialize`, or `None`. `diagram_key` is the configuration
/// section of the diagram type (`pie` for pie), or `None` when the type is unknown. `directive` is
/// the merged front matter and directive configuration of the text, as `preprocessDiagram` returns
/// it; it is sanitized here, as `addDirective` does.
///
/// The result is the reference's `getConfig()`, `themeVariables` included: the theme's variables with
/// the overrides applied, as `updateCurrentConfig` computes them.
#[must_use]
pub fn effective(site: Option<&Value>, diagram_key: Option<&str>, directive: &Value) -> Value {
    SiteConfig::new(site).effective(diagram_key, directive)
}

/// The resolved `themeVariables` of a diagram configuration: either the site's cached variables for
/// a shipped theme (unchanged by the directive), or freshly computed variables.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedThemeVariables {
    /// Identical to [`SiteConfig::site_theme_variables`] for this theme.
    Site(Theme),
    /// Modified by the directive (either directive `themeVariables` or a theme change with
    /// overrides).
    Custom(Value),
}

/// What a site configuration without settings reads from the defaults. Its first layer is the
/// defaults themselves: they hold no null and no list with an item twice, so merging them onto an
/// empty object copies them.
struct DefaultSiteBase {
    secure: Arc<[String]>,
    site_theme: String,
}

static DEFAULT_SITE_BASE: LazyLock<DefaultSiteBase> = LazyLock::new(|| {
    let defaults = cached_defaults();
    DefaultSiteBase {
        secure: Arc::from(secure_keys(defaults)),
        site_theme: theme_name(defaults, "default"),
    }
});

#[derive(Debug, Clone)]
enum FirstLayer {
    /// The defaults with per-top-level-key deltas for an object `settings` configuration.
    Shared { overrides: Map<String, Value> },
    /// Full computed `first_layer` for non-object `settings` values (such as arrays).
    Full(Arc<Value>),
}

/// The site configuration: what `initialize` gives, merged onto the defaults, with the values that
/// the layers below read. A renderer resolves it once, so that a render merges only the diagram's own
/// front matter and directives on top of it, with [`SiteConfig::effective`] or
/// [`SiteConfig::effective_for`]. [`effective`] is the same merge in one call.
#[derive(Debug, Clone)]
pub struct SiteConfig {
    /// What the user passed to `initialize`, or an empty object: the reference's `site_delta`.
    settings: Value,
    /// `merged` merged onto an empty object, the first layer of every diagram's configuration. It
    /// does not depend on the diagram, so it is shared across renders and copied only as needed.
    first_layer: FirstLayer,
    /// The keys that a diagram may not set, from the merged `secure` list.
    secure: Arc<[String]>,
    /// The theme name of the merged site configuration (`theme_name(&merged, "default")`).
    site_theme: String,
    /// Cached `themeVariables` for `Theme::ReduxColor` with the site's `themeVariables` overrides.
    light_theme_variables: OnceLock<Arc<Value>>,
    /// Cached `themeVariables` for `Theme::ReduxDarkColor` with the site's `themeVariables` overrides.
    dark_theme_variables: OnceLock<Arc<Value>>,
}

impl PartialEq for SiteConfig {
    fn eq(&self, other: &Self) -> bool {
        self.settings == other.settings
    }
}

impl Drop for SiteConfig {
    fn drop(&mut self) {
        drop_iterative(std::mem::take(&mut self.settings));
        match &mut self.first_layer {
            FirstLayer::Shared { overrides } => {
                for (_, value) in std::mem::take(overrides) {
                    drop_iterative(value);
                }
            }
            FirstLayer::Full(full) => {
                let placeholder = Arc::new(Value::Null);
                let prev = std::mem::replace(full, placeholder);
                if let Ok(value) = Arc::try_unwrap(prev) {
                    drop_iterative(value);
                }
            }
        }
        if let Some(vars) = self.light_theme_variables.take()
            && let Ok(vars) = Arc::try_unwrap(vars)
        {
            drop_iterative(vars);
        }
        if let Some(vars) = self.dark_theme_variables.take()
            && let Ok(vars) = Arc::try_unwrap(vars)
        {
            drop_iterative(vars);
        }
    }
}

impl SiteConfig {
    /// The site configuration of the settings given to `initialize`, or of the defaults when there are
    /// none.
    #[must_use]
    pub fn new(site: Option<&Value>) -> Self {
        let settings = site
            .map(|value| value.clone_bounded(MAX_DEPTH))
            .unwrap_or_else(Value::empty_object);
        let base = &*DEFAULT_SITE_BASE;
        if let Value::Object(settings_map) = &settings {
            if settings_map.is_empty() {
                return Self {
                    settings,
                    first_layer: FirstLayer::Shared {
                        overrides: Map::new(),
                    },
                    secure: Arc::clone(&base.secure),
                    site_theme: base.site_theme.clone(),
                    light_theme_variables: OnceLock::new(),
                    dark_theme_variables: OnceLock::new(),
                };
            }
            let mut overrides = Map::new();
            let mut secure: Option<Arc<[String]>> = None;
            let mut site_theme: Option<String> = None;
            for (key, src_value) in settings_map {
                if src_value.is_null() {
                    continue;
                }
                let mut single_merged = Map::new();
                if let Some(base_val) = cached_defaults().get(key) {
                    single_merged.insert(key.clone(), base_val.clone());
                }
                let mut single_merged_val = Value::Object(single_merged);
                let mut single_src = Map::new();
                single_src.insert(key.clone(), src_value.clone());
                assign_with_depth(&mut single_merged_val, &Value::Object(single_src), 2);
                if key == "secure" {
                    secure = Some(Arc::from(secure_keys(&single_merged_val)));
                } else if key == "theme" {
                    site_theme = Some(theme_name(&single_merged_val, "default"));
                }
                let mut single_first = Value::empty_object();
                assign_with_depth(&mut single_first, &single_merged_val, 2);
                if let Value::Object(mut map) = single_first
                    && let Some(val) = map.remove(key)
                {
                    overrides.insert(key.clone(), val);
                }
            }
            return Self {
                settings,
                first_layer: FirstLayer::Shared { overrides },
                secure: secure.unwrap_or_else(|| Arc::clone(&base.secure)),
                site_theme: site_theme.unwrap_or_else(|| base.site_theme.clone()),
                light_theme_variables: OnceLock::new(),
                dark_theme_variables: OnceLock::new(),
            };
        }
        let mut merged = cached_defaults().clone();
        assign_with_depth(&mut merged, &settings, 2);
        let secure: Arc<[String]> = Arc::from(secure_keys(&merged));
        let site_theme = theme_name(&merged, "default");
        let mut first_layer = Value::empty_object();
        assign_with_depth(&mut first_layer, &merged, 2);
        Self {
            settings,
            first_layer: FirstLayer::Full(Arc::new(first_layer)),
            secure,
            site_theme,
            light_theme_variables: OnceLock::new(),
            dark_theme_variables: OnceLock::new(),
        }
    }

    /// Whether the site configuration carries no settings overrides (an empty object).
    #[must_use]
    pub fn is_default(&self) -> bool {
        is_empty_object(&self.settings)
    }

    fn clone_first_layer(&self) -> Value {
        match &self.first_layer {
            FirstLayer::Shared { overrides } => {
                let mut value = cached_defaults().clone();
                if !overrides.is_empty()
                    && let Value::Object(map) = &mut value
                {
                    for (key, val) in overrides {
                        map.insert(key.clone(), val.clone());
                    }
                }
                value
            }
            FirstLayer::Full(full) => (**full).clone(),
        }
    }

    /// The settings given to `initialize`, as they were given, or an empty object.
    #[must_use]
    pub fn settings(&self) -> &Value {
        &self.settings
    }

    /// The theme name resolved from the site configuration (`initialize` over defaults).
    #[must_use]
    pub fn site_theme(&self) -> &str {
        &self.site_theme
    }

    /// Whether the site configuration supplies any `themeVariables` overrides.
    #[must_use]
    pub fn has_theme_overrides(&self) -> bool {
        has_overrides(self.settings.get("themeVariables"))
    }

    /// The `themeVariables` of `theme` with the site's `themeVariables` overrides applied.
    ///
    /// Reuses the process-wide default variables when the site sets no overrides, and caches the
    /// computed variables on this `SiteConfig` otherwise.
    #[must_use]
    pub fn site_theme_variables(&self, theme: Theme) -> &Value {
        let site_overrides = self.settings.get("themeVariables");
        if !has_overrides(site_overrides) {
            return theme.default_variables();
        }
        let slot = match theme {
            Theme::ReduxColor => &self.light_theme_variables,
            Theme::ReduxDarkColor => &self.dark_theme_variables,
        };
        slot.get_or_init(|| Arc::new(theme.variables(site_overrides)))
    }

    /// The configuration of one diagram, as [`effective`] gives it: the site configuration with the
    /// diagram's directive merged on top.
    #[must_use]
    pub fn effective(&self, diagram_key: Option<&str>, directive: &Value) -> Value {
        let defaults = cached_defaults();
        let (mut config, resolved) = if is_empty_object(directive) {
            let mut config = self.clone_first_layer();
            resolve_appearance(&mut config, &[&self.settings, defaults], diagram_key);
            let theme = Theme::from_name(
                config
                    .get("theme")
                    .and_then(Value::as_str)
                    .unwrap_or(&self.site_theme),
            );
            (config, ResolvedThemeVariables::Site(theme))
        } else {
            let (directive, sum) = self.prepare_directive(directive);
            let mut config = self.clone_first_layer();
            assign_with_depth(&mut config, &sum, 2);
            resolve_appearance(
                &mut config,
                &[&sum, &directive, &self.settings, defaults],
                diagram_key,
            );
            let resolved = self.resolve_theme_variables(&sum, &config);
            (config, resolved)
        };
        let variables = match resolved {
            ResolvedThemeVariables::Site(theme) => self.site_theme_variables(theme).clone(),
            ResolvedThemeVariables::Custom(variables) => variables,
        };
        if let Value::Object(map) = &mut config {
            map.insert("themeVariables".to_owned(), variables);
        }
        config
    }

    /// Like [`Self::effective`], but populates only the top-level configuration keys (excluding
    /// `themeVariables`) and the requested diagram `sections` (plus `diagram_key`), without cloning
    /// unused diagram sections or the site-level `themeVariables` map. The second value is the
    /// sanitized layer of the directive: [`Self::resolve_theme_variables`] resolves the
    /// `themeVariables` from the two for a caller that reads them.
    #[must_use]
    pub fn effective_for(
        &self,
        diagram_key: Option<&str>,
        sections: &[&str],
        directive: &Value,
    ) -> (Value, Value) {
        let defaults = cached_defaults();
        let include_key = |key: &str| -> bool {
            key != "themeVariables"
                && (Some(key) == diagram_key || sections.contains(&key) || is_top_key(key))
        };
        let mut config = match &self.first_layer {
            FirstLayer::Shared { overrides } => match defaults {
                Value::Object(map) => {
                    let mut selected = Map::new();
                    for (key, value) in map {
                        if include_key(key) {
                            let effective_value = overrides.get(key).unwrap_or(value);
                            selected.insert(key.clone(), effective_value.clone());
                        }
                    }
                    for (key, value) in overrides {
                        if include_key(key) && !map.contains_key(key) {
                            selected.insert(key.clone(), value.clone());
                        }
                    }
                    Value::Object(selected)
                }
                other => other.clone(),
            },
            FirstLayer::Full(full) => match full.as_ref() {
                Value::Object(map) => Value::Object(
                    map.iter()
                        .filter(|(key, _)| include_key(key))
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect(),
                ),
                other => other.clone(),
            },
        };
        if is_empty_object(directive) {
            resolve_appearance(&mut config, &[&self.settings, defaults], diagram_key);
            return (config, Value::empty_object());
        }
        let (directive, sum) = self.prepare_directive(directive);
        assign_selected_with_depth(&mut config, &sum, 2, include_key);
        resolve_appearance(
            &mut config,
            &[&sum, &directive, &self.settings, defaults],
            diagram_key,
        );
        (config, sum)
    }

    /// The user's theme overrides of a diagram with the directive given, as
    /// [`user_theme_variables`] gives them.
    #[must_use]
    pub fn user_theme_variables(&self, directive: &Value) -> Value {
        let mut overrides = self
            .settings
            .get("themeVariables")
            .cloned()
            .unwrap_or_else(Value::empty_object);
        if directive.get("themeVariables").is_none() && directive.get("fontFamily").is_none() {
            return overrides;
        }
        let directive = self.sanitized_directive(directive);
        if let Some(directive_overrides) = directive.get("themeVariables") {
            assign_with_depth(&mut overrides, directive_overrides, 2);
        }
        overrides
    }

    /// Takes the keys that this site lists in `secure` out of the settings of a diagram text, at
    /// every depth. The merge of the layers does it too; this is for what reads the text's own
    /// settings beside it.
    pub fn drop_secure_keys(&self, directive: &mut Value) {
        drop_keys(directive, &self.secure, 0);
    }

    /// The settings of a diagram text that have no effect because only the host can make them, as
    /// paths such as `look` and `flowchart.htmlLabels`: the keys that no text can set, and the ones
    /// that this site lists in `secure`.
    #[must_use]
    pub fn host_only_settings(&self, directive: &Value) -> Vec<String> {
        let mut found = Vec::new();
        add_host_only(directive, &self.secure, "", 0, &mut found);
        found
    }

    fn sanitized_directive(&self, directive: &Value) -> Value {
        let mut directive = directive.clone_bounded(MAX_DEPTH);
        sanitize_directive(&mut directive);
        add_font_family_variable(&mut directive);
        sanitize(&mut directive, &self.secure);
        directive
    }

    fn prepare_directive(&self, directive: &Value) -> (Value, Value) {
        let directive = self.sanitized_directive(directive);
        let mut sum = Value::empty_object();
        assign_with_depth(&mut sum, &directive, 2);
        (directive, sum)
    }

    /// Resolves the `themeVariables` of a diagram's `config`, as `updateCurrentConfig` computes them;
    /// `sum` is the sanitized layer of its directive, as [`Self::effective_for`] gives the two.
    /// When the directive leaves `themeVariables` empty or absent, returns
    /// [`ResolvedThemeVariables::Site`] so callers can borrow the cached site-level variables.
    #[must_use]
    pub fn resolve_theme_variables(&self, sum: &Value, config: &Value) -> ResolvedThemeVariables {
        let directive_overrides = sum.get("themeVariables");
        let resolved_theme_name = config
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or(&self.site_theme);
        let resolved_theme = Theme::from_name(resolved_theme_name);
        let Some(directive_overrides) = directive_overrides.filter(|value| match value {
            Value::Object(map) => !map.is_empty(),
            Value::Array(items) => !items.is_empty(),
            _ => true,
        }) else {
            return ResolvedThemeVariables::Site(resolved_theme);
        };
        let theme_set_by_directive = sum
            .get("theme")
            .and_then(Value::as_str)
            .is_some_and(|name| !name.is_empty());
        if theme_set_by_directive || resolved_theme_name != self.site_theme {
            let mut overrides = self
                .settings
                .get("themeVariables")
                .cloned()
                .unwrap_or_else(Value::empty_object);
            assign_with_depth(&mut overrides, directive_overrides, 2);
            ResolvedThemeVariables::Custom(resolved_theme.variables(Some(&overrides)))
        } else {
            let mut variables = self
                .site_theme_variables(Theme::from_name(&self.site_theme))
                .clone();
            assign_with_depth(&mut variables, directive_overrides, 2);
            ResolvedThemeVariables::Custom(variables)
        }
    }
}

fn is_empty_object(value: &Value) -> bool {
    matches!(value, Value::Object(map) if map.is_empty())
}

fn theme_name(config: &Value, fallback: &str) -> String {
    config
        .get("theme")
        .and_then(Value::as_str)
        .unwrap_or(fallback)
        .to_owned()
}

/// The user's theme overrides, as `updateCurrentConfig` merges them before a theme computes its
/// variables: the `initialize` overrides, with the directive's overrides on top and the directive's
/// `fontFamily` included. A theme that is not the configured one takes these, so that a color
/// scheme can be rendered with another shipped theme and the same overrides.
#[must_use]
pub fn user_theme_variables(site: Option<&Value>, directive: &Value) -> Value {
    SiteConfig::new(site).user_theme_variables(directive)
}

/// JavaScript's truthiness of a configuration value.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => *number != 0.0 && !number.is_nan(),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `addDirective` gives a directive's `fontFamily` to the theme variables, unless they set their own.
fn add_font_family_variable(directive: &mut Value) {
    let Some(font_family) = directive.get("fontFamily").cloned() else {
        return;
    };
    if !is_truthy(&font_family) {
        return;
    }
    let has_own = directive
        .get("themeVariables")
        .and_then(|variables| variables.get("fontFamily"))
        .is_some_and(is_truthy);
    if has_own {
        return;
    }
    let mut variables = directive
        .get("themeVariables")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    if let Value::Object(map) = &mut variables {
        map.insert("fontFamily".to_owned(), font_family);
    }
    if let Value::Object(map) = directive {
        map.insert("themeVariables".to_owned(), variables);
    }
}

/// Merges `source` into `dst` as `assignWithDepth` does, down to `depth` levels. Objects merge,
/// arrays take the new items that they lack, and a value of another type never replaces an object
/// below the depth limit. See the reference's `assignWithDepth` for the cases.
pub fn assign_with_depth(dst: &mut Value, src: &Value, depth: i32) {
    assign_with_depth_inner(dst, src, depth, 0);
}

fn assign_with_depth_inner(dst: &mut Value, src: &Value, depth: i32, recursion: usize) {
    if recursion >= MAX_DEPTH {
        return;
    }
    let remaining = MAX_DEPTH.saturating_sub(recursion);
    if let Value::Array(items) = src {
        if let Value::Array(target) = dst {
            for item in items {
                if !target.contains(item) {
                    target.push(item.clone_bounded(remaining));
                }
            }
        } else {
            for item in items {
                assign_with_depth_inner(dst, item, depth, recursion + 1);
            }
        }
        return;
    }

    if dst.is_null() || depth <= 0 {
        match (dst.as_object_mut(), src) {
            (Some(target), Value::Object(source)) => {
                for (key, value) in source {
                    if let Some(old) = target.insert(key.clone(), value.clone_bounded(remaining)) {
                        drop_iterative(old);
                    }
                }
            }
            (Some(_), Value::Null) => {}
            _ => drop_iterative(std::mem::replace(dst, src.clone_bounded(remaining))),
        }
        return;
    }

    let (Value::Object(target), Value::Object(source)) = (dst, src) else {
        return;
    };
    for (key, src_value) in source {
        if src_value.is_null() {
            continue;
        }
        if src_value.is_object() || src_value.is_array() {
            let child = target.entry(key.clone()).or_insert_with(|| {
                if src_value.is_array() {
                    Value::Array(Vec::new())
                } else {
                    Value::Object(Map::new())
                }
            });
            if child.is_object() || child.is_array() || child.is_null() {
                assign_with_depth_inner(child, src_value, depth - 1, recursion + 1);
            }
        } else {
            match target.get(key) {
                Some(existing)
                    if existing.is_object() || existing.is_array() || existing.is_null() => {}
                _ => {
                    target.insert(key.clone(), src_value.clone());
                }
            }
        }
    }
}

/// Merges selected top-level keys of object `src` into object `dst` with [`assign_with_depth`].
fn assign_selected_with_depth(
    dst: &mut Value,
    src: &Value,
    depth: i32,
    mut include: impl FnMut(&str) -> bool,
) {
    let (Value::Object(target), Value::Object(source)) = (dst, src) else {
        return;
    };
    for (key, src_value) in source {
        if !include(key) || src_value.is_null() {
            continue;
        }
        if src_value.is_object() || src_value.is_array() {
            let child = target.entry(key.clone()).or_insert_with(|| {
                if src_value.is_array() {
                    Value::Array(Vec::new())
                } else {
                    Value::Object(Map::new())
                }
            });
            if child.is_object() || child.is_array() || child.is_null() {
                assign_with_depth_inner(child, src_value, depth - 1, 1);
            }
        } else {
            match target.get(key) {
                Some(existing)
                    if existing.is_object() || existing.is_array() || existing.is_null() => {}
                _ => {
                    target.insert(key.clone(), src_value.clone());
                }
            }
        }
    }
}

/// Deep merge of two configuration values, as the `merge` of es-toolkit that `cleanAndMerge`
/// uses. Objects merge key by key, arrays by index, and any other value replaces the target's.
pub fn deep_merge(target: &mut Value, source: &Value) {
    deep_merge_inner(target, source, 0);
}

fn deep_merge_inner(target: &mut Value, source: &Value, depth: usize) {
    if depth >= MAX_DEPTH {
        return;
    }
    let remaining = MAX_DEPTH.saturating_sub(depth);
    match (target, source) {
        (Value::Object(target), Value::Object(source)) => {
            for (key, value) in source {
                match target.get_mut(key) {
                    Some(existing)
                        if (existing.is_object() && value.is_object())
                            || (existing.is_array() && value.is_array()) =>
                    {
                        deep_merge_inner(existing, value, depth + 1);
                    }
                    _ => {
                        if let Some(old) =
                            target.insert(key.clone(), value.clone_bounded(remaining))
                        {
                            drop_iterative(old);
                        }
                    }
                }
            }
        }
        (Value::Array(target), Value::Array(source)) => {
            for (index, value) in source.iter().enumerate() {
                if index < target.len() {
                    deep_merge_inner(&mut target[index], value, depth + 1);
                } else {
                    target.push(value.clone_bounded(remaining));
                }
            }
        }
        (target, source) => {
            drop_iterative(std::mem::replace(target, source.clone_bounded(remaining)));
        }
    }
}

/// Sanitize the node-ID dictionary in `grid.placements` as Mermaid's `gridPlacement.ts` does.
/// IDs are user-defined. Only coordinates and alignment names survive inside a placement.
///
/// # Errors
///
/// Returns an error when a row or column is not a JavaScript safe integer.
pub fn sanitize_grid_placements(dict: &mut Value) -> Result<(), String> {
    if let Value::Array(items) = dict {
        drop_iterative(Value::Array(std::mem::take(items)));
        return Ok(());
    }
    let Value::Object(entries) = dict else {
        return Ok(());
    };
    let mut invalid = None;
    entries.retain(|id, value| {
        let repeated = value.is_array();
        let placements = match value {
            Value::Array(items) => items.as_mut_slice(),
            item => std::slice::from_mut(item),
        };
        if matches!(id.as_str(), "__proto__" | "constructor" | "prototype")
            || placements.is_empty()
            || !placements.iter().all(Value::is_object)
        {
            for item in placements {
                drop_iterative(std::mem::take(item));
            }
            return false;
        }
        for (index, item) in placements.iter_mut().enumerate() {
            let Value::Object(fields) = item else {
                continue;
            };
            fields.retain(|key, field| {
                let keep = match key.as_str() {
                    "row" | "column" => {
                        let safe = field.as_f64().is_some_and(|n| {
                            n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0
                        });
                        if !safe && invalid.is_none() {
                            let name = if repeated {
                                format!("{id}[{index}]")
                            } else {
                                id.clone()
                            };
                            invalid = Some(format!(
                                "invalid {key} for grid placement {name:?}: expected a safe integer"
                            ));
                        }
                        safe
                    }
                    "horizontalAlign" => {
                        matches!(field.as_str(), Some("left" | "center" | "right"))
                    }
                    "verticalAlign" => matches!(field.as_str(), Some("top" | "center" | "bottom")),
                    _ => false,
                };
                if !keep {
                    drop_iterative(std::mem::take(field));
                }
                keep
            });
        }
        true
    });
    invalid.map_or(Ok(()), Err)
}

/// Removes what a directive may not set, as `sanitizeDirective` does: keys that are not configuration
/// keys, prototype keys, `null` values, unbalanced CSS in `themeCSS` and `fontFamily`, and
/// `themeVariables` values with characters that no color or font name uses.
pub fn sanitize_directive(args: &mut Value) {
    drop_text_only_keys(args);
    sanitize_directive_inner(args, 0, None);
}

/// The keys only the host sets: diagram text can never set them, whatever `secure` says. These are
/// Mermaid 13's `INTEGRATOR_ONLY_KEYS`, of which the others are not configuration keys here, the keys
/// it removed (`htmlLabels` and `themeCSS`), and `look`.
const HOST_ONLY_KEYS: &[&str] = &[
    "secure",
    "securityLevel",
    "startOnLoad",
    "maxTextSize",
    "maxEdges",
    "suppressErrorRendering",
    "imageLabels",
    "htmlLabels",
    "themeCSS",
    "look",
];

/// The keys only the host sets in a section: `look`, the `htmlLabels` of the flowchart and class
/// sections, and the `sectionFills` of journey and timeline diagrams.
fn host_only_keys_of(section: &str) -> &'static [&'static str] {
    match section {
        "flowchart" | "class" => &["htmlLabels", "look"],
        "journey" | "timeline" => &["sectionFills", "look"],
        "themeVariables" => &[],
        _ => &["look"],
    }
}

/// Adds the paths of the settings in `value`, itself the value at `path`, that only the host can
/// make: the fixed keys of the top level and of the sections, and the `secure` keys at every depth.
fn add_host_only(
    value: &Value,
    secure: &[String],
    path: &str,
    depth: usize,
    found: &mut Vec<String>,
) {
    let fixed = match depth {
        0 => HOST_ONLY_KEYS,
        1 => host_only_keys_of(path),
        MAX_DEPTH.. => return,
        _ => &[],
    };
    let map = match value {
        Value::Array(items) => {
            for item in items {
                add_host_only(item, secure, path, depth + 1, found);
            }
            return;
        }
        Value::Object(map) => map,
        _ => return,
    };
    for (key, value) in map {
        let path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        if fixed.contains(&key.as_str()) || secure.contains(key) {
            found.push(path);
        } else {
            add_host_only(value, secure, &path, depth + 1, found);
        }
    }
}

/// Drops from diagram text what Mermaid 13 drops from it: the keys only the host sets, at the top
/// level and in every section.
fn drop_text_only_keys(args: &mut Value) {
    let Value::Object(map) = args else {
        return;
    };
    for key in HOST_ONLY_KEYS {
        if let Some(removed) = map.remove(*key) {
            drop_iterative(removed);
        }
    }
    for (section, value) in map.iter_mut() {
        let Value::Object(fields) = value else {
            continue;
        };
        for key in host_only_keys_of(section) {
            if let Some(value) = fields.remove(*key) {
                drop_iterative(value);
            }
        }
    }
}

fn sanitize_directive_inner(args: &mut Value, depth: usize, parent: Option<&str>) {
    if depth >= MAX_DEPTH {
        match args {
            Value::Array(items) => drop_iterative(Value::Array(std::mem::take(items))),
            Value::Object(map) => drop_iterative(Value::Object(std::mem::take(map))),
            _ => {}
        }
        return;
    }
    match args {
        Value::Array(items) => {
            for item in items {
                sanitize_directive_inner(item, depth + 1, parent);
            }
        }
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for key in keys {
                let Some(value) = map.get(&key) else {
                    continue;
                };
                let known = CONFIG_KEYS.binary_search(&key.as_str()).is_ok()
                    || (parent == Some("themeVariables") && key == "accentColor");
                if key.starts_with("__")
                    || key.contains("proto")
                    || key.contains("constr")
                    || !known
                    || value.is_null()
                {
                    if let Some(removed) = map.remove(&key) {
                        drop_iterative(removed);
                    }
                    continue;
                }
                let Some(value) = map.get_mut(&key) else {
                    continue;
                };
                if parent == Some("tala") && key == "pins" {
                    sanitize_pins(value);
                    continue;
                }
                if parent == Some("grid") && key == "placements" {
                    // The text reader reports invalid coordinates. Infallible model callers
                    // still get the filtered dictionary with any invalid fields removed.
                    let _ = sanitize_grid_placements(value);
                    continue;
                }
                if let Value::Object(child_map) = value {
                    match dictionary_pattern(&key) {
                        Some(pattern) => sanitize_dictionary(child_map, pattern),
                        None => sanitize_directive_inner(value, depth + 1, Some(&key)),
                    }
                    continue;
                }
                if let Value::String(text) = value
                    && (key.contains("themeCSS") || key.contains("fontFamily"))
                {
                    let cleaned = sanitize_css(text);
                    if key.contains("fontFamily")
                        && cleaned == *text
                        && text
                            .bytes()
                            .any(|b| matches!(b, b';' | b'{' | b'}' | b'\\' | b'\n' | b'\r'))
                    {
                        text.clear();
                    } else {
                        *text = cleaned;
                    }
                }
            }
            if let Some(variables) = map.get_mut("themeVariables") {
                sanitize_theme_variables(variables, depth + 1);
            }
        }
        _ => {}
    }
}

/// Recursively sanitizes `themeVariables` values, including arrays of override objects that
/// `assign_with_depth` would otherwise unpack into the theme map.
fn sanitize_theme_variables(value: &mut Value, depth: usize) {
    if depth >= MAX_DEPTH {
        match value {
            Value::Array(items) => drop_iterative(Value::Array(std::mem::take(items))),
            Value::Object(map) => drop_iterative(Value::Object(std::mem::take(map))),
            Value::String(text) => text.clear(),
            _ => {}
        }
        return;
    }
    match value {
        Value::Object(variables) => {
            let disallowed: Vec<String> = variables
                .keys()
                .filter(|key| key.contains("proto") || key.contains("constr"))
                .cloned()
                .collect();
            for key in disallowed {
                if let Some(removed) = variables.remove(&key) {
                    drop_iterative(removed);
                }
            }
            for entry in variables.values_mut() {
                sanitize_theme_variables(entry, depth + 1);
            }
        }
        Value::Array(items) => {
            for item in items {
                sanitize_theme_variables(item, depth + 1);
            }
        }
        Value::String(text) if !theme_value_pattern().is_match(text) => {
            text.clear();
        }
        _ => {}
    }
}

/// Removes what a diagram may not take from the text, as `sanitize` in `config.ts` does: the
/// secure keys, prototype keys, and strings with markup or `url(data:`, at every depth.
fn sanitize(options: &mut Value, secure: &[String]) {
    drop_keys(options, secure, 0);
    sanitize_inner(options, 0);
}

/// Removes the keys from a value and everything in it, as deep as a configuration can go.
fn drop_keys(value: &mut Value, keys: &[String], depth: usize) {
    if depth >= MAX_DEPTH {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                drop_keys(item, keys, depth + 1);
            }
        }
        Value::Object(map) => {
            for key in keys {
                if let Some(removed) = map.remove(key) {
                    drop_iterative(removed);
                }
            }
            for value in map.values_mut() {
                drop_keys(value, keys, depth + 1);
            }
        }
        _ => {}
    }
}

fn sanitize_inner(options: &mut Value, depth: usize) {
    if depth >= MAX_DEPTH {
        drop_iterative(std::mem::take(options));
        return;
    }
    let map = match options {
        Value::Array(items) => {
            for item in items {
                sanitize_inner(item, depth + 1);
            }
            return;
        }
        Value::Object(map) => map,
        _ => return,
    };
    if let Some(removed) = map.remove("secure") {
        drop_iterative(removed);
    }
    let dunder: Vec<String> = map
        .keys()
        .filter(|key| key.starts_with("__"))
        .cloned()
        .collect();
    for key in dunder {
        if let Some(removed) = map.remove(&key) {
            drop_iterative(removed);
        }
    }

    let keys: Vec<String> = map.keys().cloned().collect();
    for key in keys {
        let markup = matches!(
            map.get(&key),
            Some(Value::String(text)) if text.contains('<') || text.contains('>') || text.contains("url(data:")
        );
        if markup {
            map.remove(&key);
        } else if let Some(child @ (Value::Object(_) | Value::Array(_))) = map.get_mut(&key) {
            sanitize_inner(child, depth + 1);
        }
    }
}

fn secure_keys(config: &Value) -> Vec<String> {
    config
        .get("secure")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Sets `theme`, `look` and `layout` on the top level and in the diagram's section, with the
/// first usable value across `layers`. The reference's `resolveAppearance` does the same.
fn resolve_appearance(config: &mut Value, layers: &[&Value], diagram_key: Option<&str>) {
    let Some(diagram_key) = diagram_key else {
        return;
    };
    for key in APPEARANCE_KEYS {
        let Some(value) = layers
            .iter()
            .find_map(|layer| read_appearance(layer, diagram_key, key))
        else {
            continue;
        };
        let Value::Object(map) = config else {
            return;
        };
        map.insert(key.to_owned(), value.clone());
        if let Some(Value::Object(section)) = map.get_mut(diagram_key)
            && section.contains_key(key)
        {
            section.insert(key.to_owned(), value);
        }
    }
}

fn read_appearance(layer: &Value, diagram_key: &str, key: &str) -> Option<Value> {
    let section = layer.get(diagram_key).and_then(|section| section.get(key));
    [section, layer.get(key)]
        .into_iter()
        .flatten()
        .find(|value| is_usable_appearance(key, value))
        .cloned()
}

fn is_usable_appearance(key: &str, value: &Value) -> bool {
    match (key, value) {
        ("theme", Value::String(name)) => name == "null" || THEMES.contains(&name.as_str()),
        ("look", Value::String(name)) => LOOKS.contains(&name.as_str()),
        ("look", _) => false,
        ("layout", _) => !value.is_null(),
        _ => false,
    }
}

/// Keeps the entries of `tala.pins` that are pins: a node id that is not an object key of
/// JavaScript's prototype chain, with integer `x` and `y` of at most 1e9 either way. An entry's
/// other keys are dropped.
fn sanitize_pins(pins: &mut Value) {
    let Value::Object(entries) = pins else {
        drop_iterative(std::mem::take(pins));
        return;
    };
    let pin = |field: Option<&Value>| {
        field
            .and_then(Value::as_f64)
            .is_some_and(|n| n.fract() == 0.0 && n.abs() <= 1e9)
    };
    entries.retain(|id, entry| {
        let keep = !id.starts_with("__")
            && !id.contains("proto")
            && !id.contains("constr")
            && pin(entry.get("x"))
            && pin(entry.get("y"));
        if keep && let Value::Object(fields) = entry {
            fields.retain(|key, _| key == "x" || key == "y");
        } else {
            drop_iterative(std::mem::take(entry));
        }
        keep
    });
}

fn dictionary_pattern(key: &str) -> Option<&'static Regex> {
    static NODE_COLORS: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    static ICONS: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    match key {
        "nodeColors" => Some(NODE_COLORS.get_or_init(|| {
            Regex::new(
                r"(?i)\A#[0-9a-f]{3,8}\z|\Argb\([0-9\s%,.]+\)\z|\Ahsl\([0-9\s%,.]+\)\z|\A[a-z]+\z",
            )
            .expect("a fixed pattern")
        })),
        "filenameIcons" | "extensionIcons" => Some(ICONS.get_or_init(|| {
            Regex::new(r"\A[A-Za-z0-9_-]+(?::[A-Za-z0-9_-]+)?\z").expect("a fixed pattern")
        })),
        _ => None,
    }
}

fn sanitize_dictionary(map: &mut Map<String, Value>, pattern: &Regex) {
    let rejected: Vec<String> = map
        .iter()
        .filter(|(key, entry)| {
            key.starts_with("__")
                || key.contains("proto")
                || key.contains("constr")
                || !matches!(entry, Value::String(text) if pattern.is_match(text))
        })
        .map(|(key, _)| key.clone())
        .collect();
    for key in rejected {
        if let Some(removed) = map.remove(&key) {
            drop_iterative(removed);
        }
    }
}

fn theme_value_pattern() -> &'static Regex {
    static PATTERN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r##"\A[0-9 "#%(),.;A-Za-z]+\z"##).expect("a fixed pattern"))
}

/// Returns the CSS unchanged when its braces balance, and an error comment otherwise, as
/// `sanitizeCss` does.
fn sanitize_css(text: &str) -> String {
    const ERROR: &str = "{ /* ERROR: Unbalanced CSS */ }";
    let mut open = 0_usize;
    let mut close = 0_usize;
    for c in text.chars() {
        if open < close {
            return ERROR.to_owned();
        }
        match c {
            '{' => open += 1,
            '}' => close += 1,
            _ => {}
        }
    }
    if open == close {
        text.to_owned()
    } else {
        ERROR.to_owned()
    }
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
    fn assign_merges_objects_two_levels_deep() {
        let mut dst = json!({ "a": { "b": { "x": 1 } }, "c": 1 });
        assign_with_depth(&mut dst, &json!({ "a": { "b": { "y": 2 } } }), 2);
        assert_eq!(dst, json!({ "a": { "b": { "x": 1, "y": 2 } }, "c": 1 }));
    }

    #[test]
    fn assign_does_not_clobber_objects_with_primitives() {
        let mut dst = json!({ "foo": { "bar": "bar" }, "bar": "foo" });
        assign_with_depth(&mut dst, &json!({ "foo": "foo", "bar": "bar" }), 2);
        assert_eq!(dst, json!({ "foo": { "bar": "bar" }, "bar": "bar" }));
    }

    #[test]
    fn assign_appends_missing_array_items() {
        let mut dst = json!({ "list": ["a"] });
        assign_with_depth(&mut dst, &json!({ "list": ["a", "b"] }), 2);
        assert_eq!(dst, json!({ "list": ["a", "b"] }));
    }

    #[test]
    fn deep_merge_takes_later_values_and_merges_objects() {
        let mut target = json!({ "gantt": { "a": 1 }, "theme": "dark" });
        deep_merge(
            &mut target,
            &json!({ "gantt": { "b": 2 }, "theme": "forest" }),
        );
        assert_eq!(
            target,
            json!({ "gantt": { "a": 1, "b": 2 }, "theme": "forest" })
        );
    }

    #[test]
    fn directive_keeps_configuration_keys_only() {
        let mut directive = json!({
            "theme": "forest",
            "nonsense": 1,
            "__proto__": { "x": 1 },
            "look": null,
            "secure": ["theme"],
        });
        sanitize_directive(&mut directive);
        assert_eq!(directive, json!({ "theme": "forest" }));
    }

    #[test]
    fn grid_placements_keep_node_ids_and_only_valid_fields() {
        let mut directive = json!({"grid": {"placements": {
            "Service": [
                {"row": -1, "column": 0, "horizontalAlign": "right", "other": 1},
                {"row": 2, "verticalAlign": "bottom", "horizontalAlign": "invalid"}
            ],
            "A": {"column": 1, "verticalAlign": "left"},
            "B": [],
            "C": [{"row": 2}, 1],
            "constructor": {"column": 9},
            "prototype": {"column": 10}
        }}});
        sanitize_directive(&mut directive);
        assert_eq!(
            directive,
            json!({"grid": {"placements": {
                "Service": [
                    {"row": -1, "column": 0, "horizontalAlign": "right"},
                    {"row": 2, "verticalAlign": "bottom"}
                ],
                "A": {"column": 1}
            }}})
        );
    }

    #[test]
    fn tala_pins_keep_node_ids_with_integer_corners() {
        let mut directive = json!({"tala": {"pins": {
            "A": {"x": -40, "y": 120, "other": 1},
            "B": {"x": 1.5, "y": 0},
            "C": {"x": 0},
            "D": "40,120",
            "E": {"x": 2e9, "y": 0},
            "__proto__": {"x": 0, "y": 0},
            "constructor": {"x": 0, "y": 0}
        }}});
        sanitize_directive(&mut directive);
        assert_eq!(
            directive,
            json!({"tala": {"pins": {"A": {"x": -40, "y": 120}}}})
        );
        // Pins that are not a map of node ids pin nothing.
        let mut directive = json!({"tala": {"pins": "A: 10, 20"}});
        sanitize_directive(&mut directive);
        assert_eq!(directive, json!({"tala": {"pins": null}}));
    }

    #[test]
    fn directive_drops_unbalanced_css_and_odd_theme_variables() {
        let mut directive = json!({
            "fontFamily": "a { b",
            "themeVariables": { "primaryColor": "#fff", "lineColor": "<x>" },
        });
        sanitize_directive(&mut directive);
        assert_eq!(
            directive["fontFamily"],
            json!("{ /* ERROR: Unbalanced CSS */ }")
        );
        assert_eq!(directive["themeVariables"]["primaryColor"], json!("#fff"));
        assert_eq!(directive["themeVariables"]["lineColor"], json!(""));
    }

    #[test]
    fn the_secure_keys_leave_a_directive_at_every_depth() {
        let site = SiteConfig::new(Some(&json!({ "secure": ["padding", "theme"] })));
        let mut directive = json!({
            "theme": "dark",
            "mindmap": { "padding": 80, "maxNodeWidth": 60 },
            "themeVariables": [{ "padding": 1, "lineColor": "red" }],
        });
        site.drop_secure_keys(&mut directive);
        assert_eq!(
            directive,
            json!({
                "mindmap": { "maxNodeWidth": 60 },
                "themeVariables": [{ "lineColor": "red" }],
            })
        );
        // The merge cuts what lies deeper than a configuration can, so the walk ends there.
        let mut deep = json!({ "theme": "dark" });
        for _ in 0..MAX_DEPTH {
            deep = json!({ "a": deep });
        }
        let before = deep.clone();
        site.drop_secure_keys(&mut deep);
        assert_eq!(deep, before);
    }

    #[test]
    fn a_directive_cannot_set_a_secure_key() {
        // `sanitize_directive` drops the integrator-only keys; the site's other secure keys are
        // removed when the directive joins the configuration, in `effective`.
        let mut directive = json!({ "securityLevel": "loose", "theme": "forest" });
        sanitize_directive(&mut directive);
        assert_eq!(directive, json!({ "theme": "forest" }));
        let config = effective(None, None, &json!({ "securityLevel": "loose" }));
        assert_eq!(config["securityLevel"], json!("strict"));
        // A site that empties `secure` does not open the integrator-only keys to the text.
        let site = json!({ "secure": [] });
        let config = effective(
            Some(&site),
            None,
            &json!({ "securityLevel": "loose", "imageLabels": true }),
        );
        assert_eq!(config["securityLevel"], json!("strict"));
        assert_eq!(config["imageLabels"], json!(false));
    }

    #[test]
    fn diagram_text_loses_the_keys_mermaid_13_removed_and_look() {
        let mut directive = json!({
            "look": "handDrawn",
            "htmlLabels": false,
            "themeCSS": ".node { fill: red }",
            "theme": "forest",
            "flowchart": { "htmlLabels": false, "look": "neo", "curve": "linear" },
            "class": { "htmlLabels": true },
            "journey": { "sectionFills": ["#fff"] },
            "themeVariables": { "look": "kept" },
        });
        let site = SiteConfig::new(None);
        assert_eq!(
            site.host_only_settings(&directive),
            [
                "class.htmlLabels",
                "flowchart.htmlLabels",
                "flowchart.look",
                "htmlLabels",
                "journey.sectionFills",
                "look",
                "themeCSS",
            ]
        );
        sanitize_directive(&mut directive);
        assert_eq!(site.host_only_settings(&directive), [""; 0]);
        assert_eq!(
            directive,
            json!({
                "theme": "forest",
                "flowchart": { "curve": "linear" },
                "class": {},
                "journey": {},
                "themeVariables": { "look": "kept" },
            })
        );
        // A directive that is not an object has no keys to lose.
        let mut text = json!("look: classic");
        assert_eq!(site.host_only_settings(&text), [""; 0]);
        sanitize_directive(&mut text);
        assert_eq!(text, json!("look: classic"));
    }

    #[test]
    fn the_secure_keys_of_a_site_are_host_only_at_every_depth() {
        let site = SiteConfig::new(Some(&json!({ "secure": ["theme", "nodePlacement"] })));
        let directive = json!({
            "theme": "dark",
            "maxEdges": 5,
            "elk": { "deeper": { "nodePlacement": 1 } },
            "flowchart": { "theme": "dark", "curve": "linear" },
            "themeVariables": [{ "theme": 1 }],
        });
        assert_eq!(
            site.host_only_settings(&directive),
            [
                "elk.deeper.nodePlacement",
                "flowchart.theme",
                "maxEdges",
                "theme",
                "themeVariables.theme"
            ]
        );
        // What lies deeper than a configuration can is not read, so it is not named either.
        let mut deep = json!({ "theme": "dark" });
        for _ in 0..MAX_DEPTH {
            deep = json!({ "a": deep });
        }
        assert_eq!(site.host_only_settings(&deep), [""; 0]);
    }

    #[test]
    fn font_family_is_filtered_from_arrays_of_theme_overrides() {
        let site = json!({
            "secure": ["fontFamily"],
            "themeVariables": { "fontFamily": "Alpha" },
        });
        let directive = json!({
            "themeVariables": [{ "fontFamily": "Beta", "lineColor": "#123456" }],
        });
        let resolved = SiteConfig::new(Some(&site));
        let overrides = json!({ "fontFamily": "Alpha", "lineColor": "#123456" });
        assert_eq!(resolved.user_theme_variables(&directive), overrides);
        assert_eq!(user_theme_variables(Some(&site), &directive), overrides);
        let config = resolved.effective(None, &directive);
        assert_eq!(config["themeVariables"]["fontFamily"], json!("Alpha"));
        assert_eq!(config["themeVariables"]["lineColor"], json!("#123456"));
    }

    #[test]
    fn the_diagram_section_wins_over_the_top_level_appearance() {
        let directive = json!({ "theme": "dark", "pie": { "theme": "forest" } });
        let config = effective(None, Some("pie"), &directive);
        assert_eq!(config["theme"], json!("forest"));
        assert_eq!(config["pie"]["theme"], json!("forest"));
    }

    #[test]
    fn an_unknown_theme_name_falls_through_to_the_site_config() {
        let site = json!({ "theme": "neutral" });
        let config = effective(Some(&site), Some("pie"), &json!({ "theme": "nope" }));
        assert_eq!(config["theme"], json!("neutral"));
    }

    #[test]
    fn site_configuration_keys_are_not_sanitized() {
        let site = json!({ "unknownKey": 1 });
        let config = effective(Some(&site), None, &json!({}));
        assert_eq!(config["unknownKey"], json!(1));
    }

    #[test]
    fn a_flowchart_defaults_to_the_neo_look_and_the_redux_color_theme() {
        // `config.appearance.spec.ts`: the flowchart section's defaults resolve onto the top level.
        let config = effective(None, Some("flowchart"), &json!({}));
        assert_eq!(config["look"], json!("neo"));
        assert_eq!(config["theme"], json!("redux-color"));
        // Diagram text cannot change the look (Mermaid 13 removed `look`); the site can.
        let text = effective(None, Some("flowchart"), &json!({ "look": "classic" }));
        assert_eq!(text["look"], json!("neo"));
        let site = json!({ "look": "classic" });
        let classic = effective(Some(&site), Some("flowchart"), &json!({}));
        assert_eq!(classic["look"], json!("classic"));
    }

    #[test]
    fn a_site_configuration_resolved_once_gives_the_effective_configuration_of_each_call() {
        // A renderer keeps the site configuration and merges each diagram's directive on top of it;
        // the result must be the one `effective` gives in one call, for every diagram section.
        let site = json!({
            "theme": "neutral",
            "themeVariables": { "primaryColor": "#336699" },
            "flowchart": { "curve": "basis" },
            "secure": ["fontSize"],
        });
        let directives = [
            json!({}),
            json!({ "theme": "forest", "pie": { "theme": "dark" } }),
            json!({ "fontSize": 40, "themeVariables": { "lineColor": "#ff00aa" } }),
            json!({ "fontFamily": "Arial", "look": "handDrawn", "layout": "elk" }),
        ];
        let resolved = SiteConfig::new(Some(&site));
        for key in [None, Some("pie"), Some("flowchart"), Some("mindmap")] {
            for directive in &directives {
                assert_eq!(
                    resolved.effective(key, directive),
                    effective(Some(&site), key, directive),
                    "{key:?} with {directive:?}"
                );
                assert_eq!(
                    resolved.user_theme_variables(directive),
                    user_theme_variables(Some(&site), directive),
                );
            }
        }
        assert_eq!(resolved, SiteConfig::new(Some(&site)));
        // Site-level theme variables are cached by pointer once resolved.
        let first_light = resolved.site_theme_variables(Theme::ReduxColor);
        let second_light = resolved.site_theme_variables(Theme::ReduxColor);
        assert!(std::ptr::eq(first_light, second_light));
    }

    #[test]
    fn effective_for_matches_effective_on_every_included_key_and_theme_variables() {
        let sites = [
            json!({}),
            json!({
                "theme": "neutral",
                "themeVariables": { "primaryColor": "#336699", "fontFamily": "Fixture" },
                "flowchart": { "curve": "basis" },
                "secure": ["fontSize"],
            }),
            json!({ "theme": "dark", "themeVariables": { "lineColor": "#abcdef" } }),
        ];
        let directives = [
            json!({}),
            json!({ "theme": "forest", "pie": { "theme": "dark", "textPosition": 0.9 } }),
            json!({ "fontSize": 40, "themeVariables": { "lineColor": "#ff00aa" } }),
            json!({ "fontFamily": "Arial", "look": "handDrawn", "layout": "elk" }),
            json!({ "themeVariables": {} }),
            json!({ "themeVariables": 3, "gantt": { "barHeight": 30 } }),
        ];
        for site in &sites {
            let resolved = SiteConfig::new(Some(site));
            for (diagram_key, sections) in [
                (None, &[][..]),
                (Some("pie"), &[][..]),
                (
                    Some("flowchart"),
                    &["flowchart", "elk", "class", "er", "state"][..],
                ),
                (Some("kanban"), &["mindmap"][..]),
                (Some("treemap"), &[][..]),
            ] {
                for directive in &directives {
                    let full = resolved.effective(diagram_key, directive);
                    let (scoped, sum) = resolved.effective_for(diagram_key, sections, directive);
                    let theme_vars = resolved.resolve_theme_variables(&sum, &scoped);
                    let scoped_map = scoped.as_object().expect("scoped config is an object");
                    assert!(!scoped_map.contains_key("themeVariables"));
                    for (key, value) in scoped_map {
                        assert_eq!(
                            full.get(key),
                            Some(value),
                            "mismatch for key {key} ({diagram_key:?}, {directive:?})"
                        );
                    }
                    if let Some(diagram_key) = diagram_key {
                        assert_eq!(
                            scoped.get(diagram_key),
                            full.get(diagram_key),
                            "diagram section {diagram_key}"
                        );
                    }
                    for &section in sections {
                        assert_eq!(
                            scoped.get(section),
                            full.get(section),
                            "extra section {section}"
                        );
                    }
                    let actual_vars = match &theme_vars {
                        ResolvedThemeVariables::Site(theme) => {
                            resolved.site_theme_variables(*theme)
                        }
                        ResolvedThemeVariables::Custom(vars) => vars,
                    };
                    assert_eq!(
                        Some(actual_vars),
                        full.get("themeVariables"),
                        "themeVariables mismatch ({diagram_key:?}, {directive:?})"
                    );
                }
            }
        }
    }

    #[test]
    fn sanitize_directive_bounds_deeply_nested_theme_variables() {
        let mut nested = json!({ "primaryColor": "red;}</style><script>alert(1)</script>" });
        for _ in 0..512 {
            nested = Value::Array(vec![nested]);
        }
        let mut directive = Value::Object(Map::from([("themeVariables".to_owned(), nested)]));
        sanitize_directive(&mut directive);
        let mut cursor = directive.get("themeVariables");
        let mut depth = 0;
        while let Some(Value::Array(items)) = cursor {
            depth += 1;
            cursor = items.first();
        }
        assert!(depth <= MAX_DEPTH);
        assert!(cursor.is_none());
    }

    #[test]
    fn shared_site_base_matches_full_two_pass_merge_across_edge_cases() {
        let cases = [
            None,
            Some(json!({})),
            Some(json!({ "htmlLabels": false })),
            Some(json!({ "theme": "dark", "secure": ["fontSize"], "customKey": 42 })),
            Some(
                json!({ "theme": null, "secure": null, "flowchart": { "nodeSpacing": 99, "padding": null } }),
            ),
            Some(json!({ "theme": { "bad": true }, "flowchart": "not-an-object" })),
            Some(json!([{ "theme": "forest" }, { "htmlLabels": false }])),
            Some(json!(123)),
            Some(json!(null)),
        ];
        for site in cases {
            let resolved = SiteConfig::new(site.as_ref());
            let settings = site
                .as_ref()
                .map(|v| v.clone_bounded(MAX_DEPTH))
                .unwrap_or_else(Value::empty_object);
            let mut merged = Value::empty_object();
            assign_with_depth(&mut merged, cached_defaults(), 2);
            assign_with_depth(&mut merged, &settings, 2);
            let expected_secure = secure_keys(&merged);
            let expected_theme = theme_name(&merged, "default");
            let mut expected_first = Value::empty_object();
            assign_with_depth(&mut expected_first, &merged, 2);

            assert_eq!(
                resolved.clone_first_layer(),
                expected_first,
                "site={site:?}"
            );
            assert_eq!(
                &*resolved.secure,
                expected_secure.as_slice(),
                "site={site:?}"
            );
            assert_eq!(resolved.site_theme, expected_theme, "site={site:?}");
            assert_eq!(
                resolved.is_default(),
                site.as_ref().is_none_or(is_empty_object),
                "site={site:?}"
            );
        }
    }
}
