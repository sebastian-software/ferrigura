//! Canonical model of a JSON diagram and of a YAML diagram.

use serde::{Deserialize, Serialize};

use crate::CANONICAL_VERSION;

/// A parsed JSON or YAML diagram: its header texts, its direction, its classes and its document.
///
/// Texts are the source text with the escapes and the folding of its notation resolved, unsanitized;
/// the conventions are in `docs/canonical-model.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonDiagram {
    /// Canonical model version, see [`CANONICAL_VERSION`].
    pub version: u32,
    /// Title from the front matter, which heads the document's box; empty if none.
    pub title: String,
    /// Accessible title from `accTitle`, empty if absent.
    pub acc_title: String,
    /// Accessible description from `accDescr`, empty if absent.
    pub acc_descr: String,
    /// Direction: `LR` unless the last `direction` statement gave `RL`, `TB` or `BT`; `TD` is `TB`.
    pub direction: String,
    /// The `classDef` statements, in source order: a later one adds to the classes that it names.
    pub classes: Vec<JsonClass>,
    /// The document.
    pub root: JsonValue,
}

/// One `classDef` statement: the classes that it names and the styles that it gives to each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonClass {
    /// The names of the classes.
    pub ids: Vec<String>,
    /// The style declarations, trimmed.
    pub styles: Vec<String>,
}

/// One value of the document, with what the statements say about its path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonValue {
    /// The value itself.
    pub content: JsonContent,
    /// The classes that `class` statements give the value, in source order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// The declarations that `style` statements give the value, in source order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<String>,
    /// Whether a statement folds or opens the value; `None` if none does. Only an object or an array
    /// that is not empty has one, and the document is never folded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<JsonView>,
}

/// What a value is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JsonContent {
    /// `null`.
    Null,
    /// `true` or `false`.
    Boolean(bool),
    /// A number as written: `1.50` stays `1.50`.
    Number(String),
    /// A string. An escaped surrogate without its other half is U+FFFD.
    String(String),
    /// The text of a literal block of YAML (`|`), which keeps its lines in the drawing.
    Literal(String),
    /// An array.
    Array(Vec<JsonValue>),
    /// An object. Its members are in source order, and a repeated key keeps all of its members.
    Object(Vec<JsonMember>),
    /// An alias of YAML (`*name`).
    Alias(JsonAlias),
}

/// An alias: a value that stands for the value with the anchor of the same name (`&name`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonAlias {
    /// The name, without the `*`.
    pub name: String,
    /// What it stands for.
    pub target: JsonTarget,
}

/// What an alias stands for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JsonTarget {
    /// A copy of a scalar, or of an object or an array that is empty.
    Content(Box<JsonContent>),
    /// The number of an object or an array of the document that is not empty. The values are counted
    /// in source order, from the document itself, which is 0; an alias is a value of its own.
    Value(usize),
    /// An object or an array in a key, which has no place in the document.
    Key,
}

/// One member of an object: its key and its value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonMember {
    /// The key.
    pub key: String,
    /// The value.
    pub value: JsonValue,
}

/// The state that `path@{ view: … }` gives an object or an array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JsonView {
    /// Folded: its row says what it holds, and it has no box.
    Collapsed,
    /// Open, also below the depth that the configuration folds.
    Expanded,
}

impl JsonDiagram {
    /// Creates a model with the current [`CANONICAL_VERSION`], direction `LR` and the document `null`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            version: CANONICAL_VERSION,
            title: String::new(),
            acc_title: String::new(),
            acc_descr: String::new(),
            direction: String::from("LR"),
            classes: Vec::new(),
            root: JsonValue::from(JsonContent::Null),
        }
    }
}

impl Default for JsonDiagram {
    fn default() -> Self {
        Self::new()
    }
}

impl From<JsonContent> for JsonValue {
    fn from(content: JsonContent) -> Self {
        Self {
            content,
            classes: Vec::new(),
            styles: Vec::new(),
            view: None,
        }
    }
}

impl JsonContent {
    /// How many members an object or items an array holds; `None` for a scalar and for an alias.
    #[must_use]
    pub fn entry_count(&self) -> Option<usize> {
        match self {
            Self::Array(items) => Some(items.len()),
            Self::Object(members) => Some(members.len()),
            _ => None,
        }
    }
}
