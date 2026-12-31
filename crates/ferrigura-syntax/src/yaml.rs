//! YAML as the TypeScript reference reads it: `js-yaml` 4's `load` with `JSON_SCHEMA`.
//!
//! The reference reads the front matter, the shape data of flowcharts and the other YAML of the
//! diagrams with this one configuration, so this module is shared by every parser that needs YAML.
//! The reader is a port of `js-yaml`'s own loader (`lib/loader.js` of the version the reference
//! installs), state for state: its indentation and tab rules, its flow collections, its block
//! scalars, its anchor transactions and its errors. `js-yaml` is not a YAML 1.2 reader in every
//! detail (a flow collection may continue at any indentation, a tab may separate a key from its
//! value, a `:` with no key is an error), so a general YAML parser does not agree with it. The unit
//! tests here and `tests/yaml_coverage.rs` pin these rules.
//!
//! As in `js-yaml`, a collection is an object while it is read: an alias to a collection that is
//! still open sees the entries it gets later. The finished document is converted to a tree; a
//! collection that contains itself has no tree, and `js-yaml`'s canonical form of it does not end,
//! so it is an error here too. Expansion is bounded in node count, string bytes, and collection
//! nesting depth so aliased DAGs cannot exhaust memory or stack space.
//!
//! The typing is the JSON schema's, as `js-yaml` gives it (`lib/type/null.js`, `bool.js`, `int.js`,
//! `float.js`, `schema/json.js`):
//!
//! - a plain scalar is typed by the schema: `null` (`~`, `null`, `Null`, `NULL`, or an empty node),
//!   booleans in the spellings `true`/`True`/`TRUE` and `false`/`False`/`FALSE`, integers (decimal,
//!   `0b`, `0x`, `0o`) and floats (decimal, `.inf`, `.nan`); anything else is a string;
//! - a quoted or block scalar is always a string;
//! - an explicit core tag (`!!str`, `!!seq`, ...) types the node, and an empty node takes the tag's
//!   empty value (`""`, `[]`, `{}`) or `null`; a tag the schema does not know is an error;
//! - mapping keys become strings, as `String(key)` makes them, and a repeated key is an error;
//! - a stream with more than one document is an error; an empty stream is no document.
//!
//! Numbers are `f64`, as in JavaScript, so `.inf` and `.nan` are numbers too. A lone UTF-16
//! surrogate (a `\u` escape of one) is not a character, and a Rust string cannot hold it: it is read
//! as U+FFFD, which is what the reference's output (UTF-8) writes for it.
//!
//! The YAML diagram shows a document as it is written, which `document` reads in a mode of its own.

mod document;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;

use ferrigura_model::value::Value;

pub(crate) use document::document;
use document::{NO_COMPLEX_KEYS, NO_TAGS, Written};

/// A YAML value as `js-yaml` with `JSON_SCHEMA` reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Yaml {
    /// `null`, `~`, or an empty node.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number, including `.inf`, `-.inf` and `.nan`.
    Number(f64),
    /// A string.
    String(String),
    /// A sequence, in order.
    Sequence(Vec<Yaml>),
    /// A mapping, in the order of its keys. Keys are unique.
    Mapping(Vec<(String, Yaml)>),
}

/// A YAML error. The position is the reader's own: `line` counts from 1, `column` from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    /// Line of the error.
    pub line: usize,
    /// Column of the error.
    pub column: usize,
    /// What went wrong.
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl std::error::Error for YamlError {}

/// The configuration value of a YAML value. Numbers stay numbers, `.inf` and `.nan` included.
impl From<&Yaml> for Value {
    fn from(value: &Yaml) -> Self {
        match value {
            Yaml::Null => Value::Null,
            Yaml::Bool(flag) => Value::Bool(*flag),
            Yaml::Number(number) => Value::Number(*number),
            Yaml::String(text) => Value::String(text.clone()),
            Yaml::Sequence(items) => Value::Array(items.iter().map(Value::from).collect()),
            Yaml::Mapping(pairs) => Value::Object(
                pairs
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::from(value)))
                    .collect(),
            ),
        }
    }
}

impl Yaml {
    /// `String(value)` as JavaScript gives it: arrays join their items with commas (an empty item
    /// is the empty string), and a mapping is `[object Object]`.
    #[must_use]
    pub fn js_string(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Bool(flag) => flag.to_string(),
            Self::Number(number) => js_number_string(*number),
            Self::String(text) => text.clone(),
            Self::Sequence(items) => items
                .iter()
                .map(|item| {
                    if *item == Self::Null {
                        String::new()
                    } else {
                        item.js_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
            Self::Mapping(_) => "[object Object]".to_owned(),
        }
    }

    /// The string of a truthy value, as `if (value) String(value)` gives it; `None` for the falsy
    /// values: `null`, `false`, zero, `NaN` and the empty string.
    #[must_use]
    pub fn truthy_string(&self) -> Option<String> {
        let truthy = match self {
            Self::Null => false,
            Self::Bool(flag) => *flag,
            Self::Number(number) => *number != 0.0 && !number.is_nan(),
            Self::String(text) => !text.is_empty(),
            Self::Sequence(_) | Self::Mapping(_) => true,
        };
        truthy.then(|| self.js_string())
    }
}

/// Loads the single document of `text`, as `js-yaml`'s `load` does. `None` is a stream with no
/// document to read, which `load` returns as `undefined`.
pub fn load(text: &str) -> Result<Option<Yaml>, YamlError> {
    load_with(text, Mode::Resolved)
}

/// The error for a tag, an anchor or an alias in [`load_without_properties`], in Mermaid 13's
/// words.
pub const NO_PROPERTIES: &str = "tags, anchors and aliases (`!`, `&`, `*`) are not supported";

/// Loads `text` as [`load`] does, except that a tag (`!`), an anchor (`&`) or an alias (`*`) is an
/// error. Mermaid 13 reads front matter and flowchart shape data with a YAML reader of its own that
/// rejects them, where Mermaid 12's `js-yaml` accepted them.
pub fn load_without_properties(text: &str) -> Result<Option<Yaml>, YamlError> {
    load_with(text, Mode::Refused)
}

/// What becomes of the tags, the anchors and the aliases, and of how a value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// They are resolved, as in `js-yaml`.
    Resolved,
    /// Each one is an error ([`load_without_properties`]).
    Refused,
    /// The document keeps how it is written ([`document`]): its aliases, the spelling of its numbers
    /// and repeated keys. A tag and a `?` key are errors.
    Document,
}

fn load_with(text: &str, mode: Mode) -> Result<Option<Yaml>, YamlError> {
    let mut state = open(text, mode)?;
    while state.position + 1 < state.length {
        state.read_document()?;
    }
    match state.documents.len() {
        0 => Ok(None),
        1 => {
            let document = state.documents.pop().unwrap_or(Node::Null);
            state.to_yaml(document).map(Some)
        }
        _ => Err(state.error("expected a single document in the stream, but found more")),
    }
}

/// The reader at the first character of `text` that is no space.
fn open(text: &str, mode: Mode) -> Result<State, YamlError> {
    // `loadDocuments`: a line break is added at the end when there is none, and a byte order mark
    // is removed.
    let mut input: Vec<u16> = text.encode_utf16().collect();
    if !input.is_empty() {
        if !matches!(input.last(), Some(&LF | &CR)) {
            input.push(LF);
        }
        if input.first() == Some(&0xFEFF) {
            input.remove(0);
        }
    }
    if let Some(position) = input.iter().position(|&unit| unit == 0) {
        let before = &input[..position];
        let line_start = before
            .iter()
            .rposition(|&unit| unit == LF)
            .map_or(0, |i| i + 1);
        return Err(YamlError {
            line: before.iter().filter(|&&unit| unit == LF).count() + 1,
            column: position - line_start,
            message: "null byte is not allowed in input".to_owned(),
        });
    }
    let mut state = State::new(input, text.len(), mode);
    while state.at(state.position) == SPACE {
        state.line_indent += 1;
        state.position += 1;
    }
    Ok(state)
}

const CYCLIC: &str = "a collection that contains itself has no tree";
const EXPANSION_LIMIT: &str = "YAML alias expansion exceeded size limit";
const EXPANSION_DEPTH_LIMIT: &str = "YAML alias expansion exceeded nesting limit";

/// Returns `true` when `message` is an alias-expansion limit or cyclic-anchor error, including
/// a front matter error that wraps it.
#[must_use]
pub fn is_limit_or_cycle_error(message: &str) -> bool {
    let core = message
        .strip_prefix("invalid front matter: ")
        .unwrap_or(message);
    matches!(core, CYCLIC | EXPANSION_LIMIT | EXPANSION_DEPTH_LIMIT)
}

const TAB: u16 = 0x09;
const LF: u16 = 0x0A;
const CR: u16 = 0x0D;
const SPACE: u16 = 0x20;

/// `MAX_DEPTH` of `js-yaml`: the nesting of nodes.
const MAX_DEPTH: usize = 100;

/// Minimum expanded `Yaml` node budget; larger inputs scale linearly with input size so
/// alias-free documents with more than `MIN_EXPANDED_NODES` literal nodes still load.
const MIN_EXPANDED_NODES: usize = 50_000;

/// Multiplier on input bytes for the expanded `Yaml` node budget.
const EXPANDED_NODES_PER_INPUT_BYTE: usize = 2;

/// Minimum expanded string and key byte budget; larger inputs scale linearly with input size.
const MIN_EXPANDED_BYTES: usize = 1024 * 1024;

/// Multiplier on input bytes for the expanded string and key byte budget.
const EXPANDED_BYTES_PER_INPUT_BYTE: usize = 8;

/// Maximum collection depth when expanding a document tree. A non-aliased document at `MAX_DEPTH`
/// can nest at most two collections per level (a flow sequence and a single-pair mapping inside
/// it), so `2 * MAX_DEPTH` accepts every valid non-aliased document while bounding deep alias
/// chains.
const MAX_EXPANDED_DEPTH: usize = MAX_DEPTH * 2;

fn expanded_node_budget(input_bytes: usize) -> usize {
    input_bytes
        .saturating_mul(EXPANDED_NODES_PER_INPUT_BYTE)
        .max(MIN_EXPANDED_NODES)
}

fn expanded_byte_budget(input_bytes: usize) -> usize {
    input_bytes
        .saturating_mul(EXPANDED_BYTES_PER_INPUT_BYTE)
        .max(MIN_EXPANDED_BYTES)
}

fn unit(c: u8) -> u16 {
    u16::from(c)
}

fn is_eol(c: u16) -> bool {
    c == LF || c == CR
}

fn is_whitespace(c: u16) -> bool {
    c == TAB || c == SPACE
}

fn is_ws_or_eol(c: u16) -> bool {
    is_whitespace(c) || is_eol(c)
}

fn is_flow_indicator(c: u16) -> bool {
    matches!(c, 0x2C | 0x5B | 0x5D | 0x7B | 0x7D)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Context {
    FlowIn,
    FlowOut,
    BlockIn,
    BlockOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Scalar,
    Sequence,
    Mapping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chomping {
    Clip,
    Strip,
    Keep,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CollectionId {
    Sequence(usize),
    Mapping(usize),
}

struct ExpandBudget {
    remaining_nodes: usize,
    remaining_bytes: usize,
}

impl ExpandBudget {
    fn new(input_bytes: usize) -> Self {
        Self {
            remaining_nodes: expanded_node_budget(input_bytes),
            remaining_bytes: expanded_byte_budget(input_bytes),
        }
    }

    fn take_node(&mut self) -> Result<(), &'static str> {
        self.remaining_nodes = self.remaining_nodes.checked_sub(1).ok_or(EXPANSION_LIMIT)?;
        Ok(())
    }

    fn take_bytes(&mut self, bytes: usize) -> Result<(), &'static str> {
        self.remaining_bytes = self
            .remaining_bytes
            .checked_sub(bytes)
            .ok_or(EXPANSION_LIMIT)?;
        Ok(())
    }
}

/// A node while it is read. Strings and collections live in flat arenas on `State` so an alias
/// shares the same handle without reference cycles, string duplication, or leaks when dropped.
#[derive(Clone, Copy)]
enum Node {
    Null,
    Bool(bool),
    Number(f64),
    String(usize),
    Sequence(usize),
    Mapping(usize),
    /// A value of which [`Mode::Document`] keeps how it is written.
    Written(usize),
}

impl Node {
    fn is_null(self) -> bool {
        matches!(self, Self::Null)
    }
}

/// The types of the JSON schema, by the tag they answer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TypeId {
    Str,
    Seq,
    Map,
    Null,
    Bool,
    Int,
    Float,
}

impl TypeId {
    fn tag(self) -> &'static str {
        match self {
            Self::Str => "tag:yaml.org,2002:str",
            Self::Seq => "tag:yaml.org,2002:seq",
            Self::Map => "tag:yaml.org,2002:map",
            Self::Null => "tag:yaml.org,2002:null",
            Self::Bool => "tag:yaml.org,2002:bool",
            Self::Int => "tag:yaml.org,2002:int",
            Self::Float => "tag:yaml.org,2002:float",
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Str | Self::Null | Self::Bool | Self::Int | Self::Float => Kind::Scalar,
            Self::Seq => Kind::Sequence,
            Self::Map => Kind::Mapping,
        }
    }
}

/// `typeMap[kind || 'fallback'][tag]`: the type a tag names among those of a node's kind.
fn find_type(tag: &str, kind: Option<Kind>) -> Option<TypeId> {
    const SCALARS: [TypeId; 5] = [
        TypeId::Str,
        TypeId::Null,
        TypeId::Bool,
        TypeId::Int,
        TypeId::Float,
    ];
    const ALL: [TypeId; 7] = [
        TypeId::Str,
        TypeId::Seq,
        TypeId::Map,
        TypeId::Null,
        TypeId::Bool,
        TypeId::Int,
        TypeId::Float,
    ];
    let candidates: &[TypeId] = match kind {
        Some(Kind::Scalar) => &SCALARS,
        Some(Kind::Sequence) => &[TypeId::Seq],
        Some(Kind::Mapping) => &[TypeId::Map],
        None => &ALL,
    };
    candidates.iter().copied().find(|t| t.tag() == tag)
}

type Span = (usize, usize);
type SequenceItem = (Node, Span);

/// A place in the input.
#[derive(Clone, Copy)]
struct Mark {
    position: usize,
    line: usize,
    line_start: usize,
}

impl Mark {
    fn span(self) -> Span {
        (self.line + 1, self.position.saturating_sub(self.line_start))
    }
}

#[derive(Clone, Copy)]
struct MappingEntry {
    key: usize,
    value: Node,
    key_span: Span,
    value_span: Span,
}

/// The state of `js-yaml`'s reader: the input in UTF-16 code units (so that columns and
/// indentation count as they do in JavaScript), and the position, the line and the node being read.
struct State {
    input: Vec<u16>,
    input_bytes: usize,
    length: usize,
    position: usize,
    line: usize,
    line_start: usize,
    line_indent: isize,
    depth: usize,
    first_tab_in_line: Option<usize>,
    version_seen: bool,
    tag_map: HashMap<String, String>,
    anchor_map: HashMap<String, Node>,
    transactions: Vec<HashMap<String, Option<Node>>>,
    strings: Vec<String>,
    written: Vec<Written>,
    sequences: Vec<Vec<SequenceItem>>,
    sequence_spans: Vec<Span>,
    sequence_keys: Vec<Option<(usize, usize)>>,
    mappings: Vec<Vec<MappingEntry>>,
    mapping_spans: Vec<Span>,
    remaining_key_bytes: usize,
    documents: Vec<Node>,
    tag: Option<Cow<'static, str>>,
    anchor: Option<String>,
    kind: Option<Kind>,
    result: Node,
    last_node_span: Span,
    last_node_start: usize,
    mode: Mode,
    /// The mappings that were started for an anchor before a node that is none, and that node. In
    /// the order of the mappings.
    stand_ins: Vec<(usize, Node)>,
}

/// The reader's state, saved and restored by `js-yaml` when it reads a node twice.
#[derive(Clone)]
struct Snapshot {
    position: usize,
    line: usize,
    line_start: usize,
    line_indent: isize,
    first_tab_in_line: Option<usize>,
    tag: Option<Cow<'static, str>>,
    anchor: Option<String>,
    kind: Option<Kind>,
    result: Node,
    last_node_span: Span,
}

type Res<T> = Result<T, YamlError>;

impl State {
    /// `input` ends with the line break that `load` adds; the terminating NUL is read past its end.
    fn new(mut input: Vec<u16>, input_bytes: usize, mode: Mode) -> Self {
        let length = input.len();
        input.push(0);
        Self {
            input,
            input_bytes,
            length,
            position: 0,
            line: 0,
            line_start: 0,
            line_indent: 0,
            depth: 0,
            first_tab_in_line: None,
            version_seen: false,
            tag_map: HashMap::new(),
            anchor_map: HashMap::new(),
            transactions: Vec::new(),
            strings: Vec::new(),
            written: Vec::new(),
            sequences: Vec::new(),
            sequence_spans: Vec::new(),
            sequence_keys: Vec::new(),
            mappings: Vec::new(),
            mapping_spans: Vec::new(),
            remaining_key_bytes: expanded_byte_budget(input_bytes),
            documents: Vec::new(),
            tag: None,
            anchor: None,
            kind: None,
            result: Node::Null,
            last_node_span: (1, 0),
            last_node_start: 0,
            mode,
            stand_ins: Vec::new(),
        }
    }

    fn intern_string(&mut self, text: String) -> Node {
        let id = self.strings.len();
        self.strings.push(text);
        Node::String(id)
    }

    fn alloc_sequence(&mut self) -> usize {
        let id = self.sequences.len();
        self.sequences.push(Vec::new());
        self.sequence_spans
            .push((self.line + 1, self.position.saturating_sub(self.line_start)));
        self.sequence_keys.push(None);
        id
    }

    fn alloc_mapping(&mut self) -> usize {
        self.alloc_mapping_at((self.line + 1, self.position.saturating_sub(self.line_start)))
    }

    fn alloc_mapping_at(&mut self, span: Span) -> usize {
        let id = self.mappings.len();
        self.mappings.push(Vec::new());
        self.mapping_spans.push(span);
        id
    }

    /// `resolve` then `construct` of a type for the data of a node: `None` when the type does not
    /// accept the data. The string type and the collections take an empty node as their empty
    /// value.
    fn construct(&mut self, t: TypeId, data: Node) -> Option<Node> {
        match t {
            TypeId::Str => Some(match data {
                Node::Null => self.intern_string(String::new()),
                other => other,
            }),
            TypeId::Seq => Some(match data {
                Node::Null => Node::Sequence(self.alloc_sequence()),
                other => other,
            }),
            TypeId::Map => Some(match data {
                Node::Null => Node::Mapping(self.alloc_mapping()),
                other => other,
            }),
            TypeId::Null => match data {
                Node::Null => Some(Node::Null),
                Node::String(id) if resolve_null(&self.strings[id]) => Some(Node::Null),
                _ => None,
            },
            TypeId::Bool => match data {
                Node::String(id) => resolve_bool(&self.strings[id]).map(Node::Bool),
                _ => None,
            },
            TypeId::Int => match data {
                Node::String(id) => resolve_integer(&self.strings[id]).map(Node::Number),
                _ => None,
            },
            TypeId::Float => match data {
                Node::String(id) => resolve_float(&self.strings[id]).map(Node::Number),
                _ => None,
            },
        }
    }

    /// Resolves a plain scalar's text against the implicit JSON schema types without interning it
    /// into the string arena when it becomes `null`, a boolean, or a number.
    fn resolve_plain_text(text: &str) -> Option<(TypeId, Node)> {
        if resolve_null(text) {
            return Some((TypeId::Null, Node::Null));
        }
        if let Some(flag) = resolve_bool(text) {
            return Some((TypeId::Bool, Node::Bool(flag)));
        }
        if let Some(number) = resolve_integer(text) {
            return Some((TypeId::Int, Node::Number(number)));
        }
        resolve_float(text).map(|number| (TypeId::Float, Node::Number(number)))
    }

    /// The implicit types of a plain scalar that has no tag, in the order of the schema: the first
    /// one that resolves the data gives the value and its tag.
    fn implicit_resolve(&mut self, data: Node) -> Option<(TypeId, Node)> {
        [TypeId::Null, TypeId::Bool, TypeId::Int, TypeId::Float]
            .into_iter()
            .find_map(|t| self.construct(t, data).map(|value| (t, value)))
    }

    /// The tree of a finished node, or a `YamlError` positioned inside the YAML when a collection
    /// contains itself or exceeds expansion limits.
    fn to_yaml(&self, node: Node) -> Result<Yaml, YamlError> {
        let mut path = Vec::new();
        let mut budget = ExpandBudget::new(self.input_bytes);
        self.to_yaml_on(node, (1, 0), &mut path, &mut budget)
    }

    /// `path` holds the collections being converted, outermost first.
    fn to_yaml_on(
        &self,
        node: Node,
        span: (usize, usize),
        path: &mut Vec<CollectionId>,
        budget: &mut ExpandBudget,
    ) -> Result<Yaml, YamlError> {
        let err = |message: &'static str, (line, column): (usize, usize)| YamlError {
            line,
            column,
            message: message.to_owned(),
        };
        budget.take_node().map_err(|msg| err(msg, span))?;
        Ok(match node {
            Node::Null | Node::Written(_) => Yaml::Null,
            Node::Bool(flag) => Yaml::Bool(flag),
            Node::Number(number) => Yaml::Number(number),
            Node::String(id) => {
                let text = &self.strings[id];
                budget
                    .take_bytes(text.len())
                    .map_err(|msg| err(msg, span))?;
                Yaml::String(text.clone())
            }
            Node::Sequence(id) => {
                // Advance the diagnostic position only forward in the source so following an alias
                // back to an earlier anchor keeps blaming the referencing entry that crossed the
                // budget.
                let next_span = self.sequence_spans[id].max(span);
                let collection = CollectionId::Sequence(id);
                if path.contains(&collection) {
                    return Err(err(CYCLIC, next_span));
                }
                if path.len() >= MAX_EXPANDED_DEPTH {
                    return Err(err(EXPANSION_DEPTH_LIMIT, next_span));
                }
                path.push(collection);
                let items = &self.sequences[id];
                let mut converted = Vec::with_capacity(items.len().min(budget.remaining_nodes));
                for &(item, item_span) in items {
                    let entry_span = item_span.max(next_span);
                    converted.push(self.to_yaml_on(item, entry_span, path, budget)?);
                }
                path.pop();
                Yaml::Sequence(converted)
            }
            Node::Mapping(id) => {
                let next_span = self.mapping_spans[id].max(span);
                let collection = CollectionId::Mapping(id);
                if path.contains(&collection) {
                    return Err(err(CYCLIC, next_span));
                }
                if path.len() >= MAX_EXPANDED_DEPTH {
                    return Err(err(EXPANSION_DEPTH_LIMIT, next_span));
                }
                path.push(collection);
                let pairs = &self.mappings[id];
                let mut converted = Vec::with_capacity(pairs.len().min(budget.remaining_nodes));
                for entry in pairs {
                    let key_span = entry.key_span.max(next_span);
                    let value_span = entry.value_span.max(next_span);
                    let key = &self.strings[entry.key];
                    budget
                        .take_bytes(key.len())
                        .map_err(|msg| err(msg, key_span))?;
                    converted.push((
                        key.clone(),
                        self.to_yaml_on(entry.value, value_span, path, budget)?,
                    ));
                }
                path.pop();
                Yaml::Mapping(converted)
            }
        })
    }

    /// The code unit at `index`; past the input it is the NUL that ends it.
    fn at(&self, index: usize) -> u16 {
        self.input.get(index).copied().unwrap_or(0)
    }

    fn ch(&self) -> u16 {
        self.at(self.position)
    }

    /// Where the reader is.
    fn mark(&self) -> Mark {
        Mark {
            position: self.position,
            line: self.line,
            line_start: self.line_start,
        }
    }

    fn error(&self, message: &str) -> YamlError {
        YamlError {
            line: self.line + 1,
            column: self.position.saturating_sub(self.line_start),
            message: message.to_owned(),
        }
    }

    /// The string of captured code units. A lone surrogate becomes U+FFFD, as the output of the
    /// reference writes it.
    fn text(&self, units: &[u16]) -> String {
        let mut out = String::with_capacity(units.len());
        out.extend(
            char::decode_utf16(units.iter().copied())
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
        );
        out
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            position: self.position,
            line: self.line,
            line_start: self.line_start,
            line_indent: self.line_indent,
            first_tab_in_line: self.first_tab_in_line,
            tag: self.tag.clone(),
            anchor: self.anchor.clone(),
            kind: self.kind,
            result: self.result,
            last_node_span: self.last_node_span,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.position = snapshot.position;
        self.line = snapshot.line;
        self.line_start = snapshot.line_start;
        self.line_indent = snapshot.line_indent;
        self.first_tab_in_line = snapshot.first_tab_in_line;
        self.tag = snapshot.tag;
        self.anchor = snapshot.anchor;
        self.kind = snapshot.kind;
        self.result = snapshot.result;
        self.last_node_span = snapshot.last_node_span;
    }

    /// `storeAnchor`: the first store in a transaction records what the name held before it.
    fn store_anchor(&mut self, name: &str, value: Node) {
        if let Some(transaction) = self.transactions.last_mut()
            && !transaction.contains_key(name)
        {
            transaction.insert(name.to_owned(), self.anchor_map.get(name).copied());
        }
        self.anchor_map.insert(name.to_owned(), value);
    }

    /// Stores the node that holds the anchor of the current node, if it has one.
    fn store_current_anchor(&mut self) {
        // A collection had its anchor from its start. An entry can have taken the name since, and
        // the last one before an alias counts, which `js-yaml` does not heed.
        let is_collection = matches!(self.result, Node::Sequence(_) | Node::Mapping(_));
        if self.mode == Mode::Document && is_collection {
            return;
        }
        if let Some(name) = self.anchor.clone() {
            self.store_anchor(&name, self.result);
        }
    }

    fn begin_transaction(&mut self) {
        self.transactions.push(HashMap::new());
    }

    fn commit_transaction(&mut self) {
        let transaction = self.transactions.pop().unwrap_or_default();
        if let Some(parent) = self.transactions.last_mut() {
            for (name, previous) in transaction {
                parent.entry(name).or_insert(previous);
            }
        }
    }

    fn rollback_transaction(&mut self) {
        let transaction = self.transactions.pop().unwrap_or_default();
        for (name, previous) in transaction {
            match previous {
                Some(node) => {
                    self.anchor_map.insert(name, node);
                }
                None => {
                    self.anchor_map.remove(&name);
                }
            }
        }
    }

    /// `skipSeparationSpace`: the blanks, a comment when `allow_comments`, and the line breaks with
    /// the indentation of the next line. Returns the number of line breaks.
    fn skip_separation_space(&mut self, allow_comments: bool) -> usize {
        let mut line_breaks = 0;
        let mut ch = self.ch();
        while ch != 0 {
            while is_whitespace(ch) {
                if ch == TAB && self.first_tab_in_line.is_none() {
                    self.first_tab_in_line = Some(self.position);
                }
                self.position += 1;
                ch = self.ch();
            }
            if allow_comments && ch == unit(b'#') {
                loop {
                    self.position += 1;
                    ch = self.ch();
                    if ch == LF || ch == CR || ch == 0 {
                        break;
                    }
                }
            }
            if !is_eol(ch) {
                break;
            }
            self.break_line();
            ch = self.ch();
            line_breaks += 1;
            self.line_indent = 0;
            while ch == SPACE {
                self.line_indent += 1;
                self.position += 1;
                ch = self.ch();
            }
        }
        line_breaks
    }

    /// `readLineBreak` at a line break: LF, CR or CRLF.
    fn break_line(&mut self) {
        if self.ch() == LF {
            self.position += 1;
        } else {
            self.position += 1;
            if self.ch() == LF {
                self.position += 1;
            }
        }
        self.line += 1;
        self.line_start = self.position;
        self.first_tab_in_line = None;
    }

    fn read_line_break(&mut self) -> Res<()> {
        if !is_eol(self.ch()) {
            return Err(self.error("a line break is expected"));
        }
        self.break_line();
        Ok(())
    }

    /// `testDocumentSeparator`: `---` or `...` followed by a blank, a line break or the end.
    fn test_document_separator(&self) -> bool {
        let ch = self.ch();
        if (ch == unit(b'-') || ch == unit(b'.'))
            && ch == self.at(self.position + 1)
            && ch == self.at(self.position + 2)
        {
            let following = self.at(self.position + 3);
            return following == 0 || is_ws_or_eol(following);
        }
        false
    }

    /// `captureSegment`: appends the code units `start..end`. A quoted scalar may hold any character
    /// from a space on; a plain or block scalar may not hold a non-printable one.
    fn capture(&self, out: &mut Vec<u16>, start: usize, end: usize, check_json: bool) -> Res<()> {
        out.extend_from_slice(self.segment(start, end, check_json)?);
        Ok(())
    }

    /// The code units `start..end`, checked as [`State::capture`] says. An `end` before `start` is
    /// an empty segment.
    fn segment(&self, start: usize, end: usize, check_json: bool) -> Res<&[u16]> {
        let segment = self.input.get(start..end).unwrap_or_default();
        if check_json {
            if segment.iter().any(|&c| c != TAB && c < 0x20) {
                return Err(self.error("expected valid JSON character"));
            }
        } else if has_non_printable(segment) {
            return Err(self.error("the stream contains non-printable characters"));
        }
        Ok(segment)
    }

    /// `readDocument`: the directives, the document's node, and the end of the document.
    fn read_document(&mut self) -> Res<()> {
        self.version_seen = false;
        self.tag_map.clear();
        self.anchor_map.clear();
        let mut has_directives = false;
        while self.ch() != 0 {
            self.skip_separation_space(true);
            let ch = self.ch();
            if self.line_indent > 0 || ch != unit(b'%') {
                break;
            }
            has_directives = true;
            self.position += 1;
            let mut ch = self.ch();
            let name_start = self.position;
            while ch != 0 && !is_ws_or_eol(ch) {
                self.position += 1;
                ch = self.ch();
            }
            let name = String::from_utf16_lossy(&self.input[name_start..self.position]);
            if name.is_empty() {
                return Err(
                    self.error("directive name must not be less than one character in length")
                );
            }
            let mut args: Vec<String> = Vec::new();
            while ch != 0 {
                while is_whitespace(ch) {
                    self.position += 1;
                    ch = self.ch();
                }
                if ch == unit(b'#') {
                    loop {
                        self.position += 1;
                        ch = self.ch();
                        if ch == 0 || is_eol(ch) {
                            break;
                        }
                    }
                    break;
                }
                if is_eol(ch) {
                    break;
                }
                let arg_start = self.position;
                while ch != 0 && !is_ws_or_eol(ch) {
                    self.position += 1;
                    ch = self.ch();
                }
                args.push(String::from_utf16_lossy(
                    &self.input[arg_start..self.position],
                ));
            }
            if ch != 0 {
                self.read_line_break()?;
            }
            match name.as_str() {
                "YAML" => self.yaml_directive(&args)?,
                "TAG" => self.tag_directive(&args)?,
                // An unknown directive is a warning in `js-yaml`.
                _ => {}
            }
        }

        self.skip_separation_space(true);
        if self.line_indent == 0
            && self.at(self.position) == unit(b'-')
            && self.at(self.position + 1) == unit(b'-')
            && self.at(self.position + 2) == unit(b'-')
        {
            self.position += 3;
            self.skip_separation_space(true);
        } else if has_directives {
            return Err(self.error("directives end mark is expected"));
        }

        self.compose_node(self.line_indent - 1, Context::BlockOut, false, true)?;
        self.skip_separation_space(true);
        let document = std::mem::replace(&mut self.result, Node::Null);
        self.documents.push(document);

        if self.position == self.line_start && self.test_document_separator() {
            if self.ch() == unit(b'.') {
                self.position += 3;
                self.skip_separation_space(true);
            }
            return Ok(());
        }
        if self.position + 1 < self.length {
            return Err(self.error("end of the stream or a document separator is expected"));
        }
        Ok(())
    }

    /// The `%YAML` directive: one version argument, of major version 1.
    fn yaml_directive(&mut self, args: &[String]) -> Res<()> {
        if self.version_seen {
            return Err(self.error("duplication of %YAML directive"));
        }
        let [version] = args else {
            return Err(self.error("YAML directive accepts exactly one argument"));
        };
        let Some((major, _minor)) = split_version(version) else {
            return Err(self.error("ill-formed argument of the YAML directive"));
        };
        if major.trim_start_matches('0') != "1" {
            return Err(self.error("unacceptable YAML version of the document"));
        }
        self.version_seen = true;
        Ok(())
    }

    /// The `%TAG` directive: a handle and a prefix, which is percent-decoded.
    fn tag_directive(&mut self, args: &[String]) -> Res<()> {
        let [handle, prefix] = args else {
            return Err(self.error("TAG directive accepts exactly two arguments"));
        };
        if !is_tag_handle(handle) {
            return Err(self.error("ill-formed tag handle (first argument) of the TAG directive"));
        }
        if self.tag_map.contains_key(handle) {
            return Err(self.error(&format!(
                "there is a previously declared suffix for \"{handle}\" tag handle"
            )));
        }
        let units: Vec<u16> = prefix.encode_utf16().collect();
        if !is_tag_uri(&units) {
            return Err(self.error("ill-formed tag prefix (second argument) of the TAG directive"));
        }
        let decoded = decode_uri_component(&units)
            .ok_or_else(|| self.error(&format!("tag prefix is malformed: {prefix}")))?;
        self.tag_map.insert(handle.clone(), decoded);
        Ok(())
    }

    /// `composeNode`: one node, with its properties, at the indentation the context allows.
    fn compose_node(
        &mut self,
        parent_indent: isize,
        context: Context,
        allow_to_seek: bool,
        allow_compact: bool,
    ) -> Res<bool> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("nesting exceeded maxDepth (100)"));
        }
        self.depth += 1;
        self.tag = None;
        self.anchor = None;
        self.kind = None;
        self.result = Node::Null;

        let allow_block_styles = matches!(context, Context::BlockOut | Context::BlockIn);
        let allow_block_scalars = allow_block_styles;
        let mut allow_block_collections = allow_block_styles;
        let mut at_new_line = false;
        let mut indent_status = 1;
        let mut has_content = false;
        let mut property_start: Option<Snapshot> = None;

        if allow_to_seek && self.skip_separation_space(true) > 0 {
            at_new_line = true;
            indent_status = indent_relation(self.line_indent, parent_indent);
        }

        if indent_status == 1 {
            loop {
                let ch = self.ch();
                let property_state = self.snapshot();
                // A duplicate property after a line break is the first key of a nested mapping.
                if at_new_line
                    && ((ch == unit(b'!') && self.tag.is_some())
                        || (ch == unit(b'&') && self.anchor.is_some()))
                {
                    break;
                }
                if !self.read_tag_property()? && !self.read_anchor_property()? {
                    break;
                }
                if property_start.is_none() {
                    property_start = Some(property_state);
                }
                if self.skip_separation_space(true) > 0 {
                    at_new_line = true;
                    allow_block_collections = allow_block_styles;
                    indent_status = indent_relation(self.line_indent, parent_indent);
                } else {
                    allow_block_collections = false;
                }
            }
        }

        if allow_block_collections {
            allow_block_collections = at_new_line || allow_compact;
        }

        let mut plain_resolved = false;
        let start = self.mark();
        if indent_status == 1 || context == Context::BlockOut {
            let flow_indent = if matches!(context, Context::FlowIn | Context::FlowOut) {
                parent_indent
            } else {
                parent_indent + 1
            };
            let block_indent = self.position as isize - self.line_start as isize;

            if indent_status == 1 {
                // An anchor on the line of a flow collection is that of a first key where a `:`
                // follows, which `js-yaml` reads only before a scalar.
                let is_flow = [b'[', b'{'].map(unit).contains(&self.ch());
                let block = if let Some(start) = property_start.clone()
                    && self.mode == Mode::Document
                    && is_flow
                    && allow_block_styles
                    && !allow_block_collections
                    && (at_new_line || allow_compact)
                {
                    self.try_read_block_mapping_from_property(start, flow_indent)?
                } else {
                    allow_block_collections
                        && (self.read_block_sequence(block_indent)?
                            || self.read_block_mapping(block_indent, flow_indent)?)
                };
                if block
                    || self
                        .read_flow_collection(flow_indent)
                        .map_err(|error| self.unclosed_flow(error, start, flow_indent, context))?
                {
                    has_content = true;
                } else {
                    let ch = self.ch();
                    if let Some(start) = property_start.clone()
                        && allow_block_styles
                        && !allow_block_collections
                        && ch != unit(b'|')
                        && ch != unit(b'>')
                        && self.try_read_block_mapping_from_property(start, flow_indent)?
                    {
                        has_content = true;
                    } else if (allow_block_scalars && self.read_block_scalar(flow_indent)?)
                        || self
                            .read_single_quoted()
                            .map_err(|error| self.unclosed(error, start))?
                        || self
                            .read_double_quoted()
                            .map_err(|error| self.unclosed(error, start))?
                    {
                        has_content = true;
                    } else if self.read_alias()? {
                        has_content = true;
                        if self.tag.is_some() || self.anchor.is_some() {
                            return Err(self.error("alias node should not have any properties"));
                        }
                    } else if let Some(text) =
                        self.read_plain_scalar(flow_indent, context == Context::FlowIn)?
                    {
                        has_content = true;
                        if self.tag.is_none() {
                            if let Some((t, value)) = Self::resolve_plain_text(&text) {
                                self.result = match value {
                                    Node::Number(_) if self.mode == Mode::Document => {
                                        self.write(Written::Number(text))
                                    }
                                    value => value,
                                };
                                self.tag = Some(Cow::Borrowed(t.tag()));
                            } else {
                                self.result = self.intern_string(text);
                                self.tag = Some(Cow::Borrowed("?"));
                            }
                            plain_resolved = true;
                        } else {
                            self.result = self.intern_string(text);
                        }
                    } else if self.mode == Mode::Document {
                        self.check_value_start(context)?;
                    }
                    self.store_current_anchor();
                }
            } else if indent_status == 0 {
                // A block sequence may have the indentation of its parent.
                has_content = allow_block_collections && self.read_block_sequence(block_indent)?;
            }
        }

        if !plain_resolved {
            match self.tag.clone() {
                None => self.store_current_anchor(),
                Some(tag) if tag == "?" => {
                    // The non-specific tag of a plain scalar: only a scalar can take it.
                    if !self.result.is_null() && self.kind != Some(Kind::Scalar) {
                        return Err(self.error(
                            "unacceptable node kind for !<?> tag; it should be \"scalar\"",
                        ));
                    }
                    if let Some((t, value)) = self.implicit_resolve(self.result) {
                        self.result = value;
                        self.tag = Some(Cow::Borrowed(t.tag()));
                        self.store_current_anchor();
                    }
                }
                // The non-specific tag `!` leaves the node as it is.
                Some(tag) if tag == "!" => {}
                Some(tag) => {
                    let Some(t) = find_type(&tag, self.kind) else {
                        return Err(self.error(&format!("unknown tag !<{tag}>")));
                    };
                    if !self.result.is_null() && Some(t.kind()) != self.kind {
                        return Err(self.error(&format!(
                            "unacceptable node kind for !<{tag}> tag; it should be \"{:?}\"",
                            t.kind()
                        )));
                    }
                    let Some(value) = self.construct(t, self.result) else {
                        return Err(self
                            .error(&format!("cannot resolve a node with !<{tag}> explicit tag")));
                    };
                    self.result = value;
                    self.store_current_anchor();
                }
            }
        }

        self.last_node_span = start.span();
        self.last_node_start = start.position;
        self.depth -= 1;
        Ok(self.tag.is_some() || self.anchor.is_some() || has_content)
    }

    /// `tryReadBlockMappingFromProperty`: reads the properties again as part of a block mapping's
    /// first key, when that is what they start.
    fn try_read_block_mapping_from_property(
        &mut self,
        start: Snapshot,
        flow_indent: isize,
    ) -> Res<bool> {
        let node_indent = start.position as isize - start.line_start as isize;
        let fallback = self.snapshot();
        let strings_len = self.strings.len();
        let written_len = self.written.len();
        let sequences_len = self.sequences.len();
        let mappings_len = self.mappings.len();
        let remaining_key_bytes = self.remaining_key_bytes;
        self.begin_transaction();
        self.restore(start);
        self.tag = None;
        self.anchor = None;
        self.kind = None;
        self.result = Node::Null;
        if self.read_block_mapping(node_indent, flow_indent)? && self.kind == Some(Kind::Mapping) {
            self.commit_transaction();
            return Ok(true);
        }
        self.rollback_transaction();
        self.strings.truncate(strings_len);
        self.written.truncate(written_len);
        self.sequences.truncate(sequences_len);
        self.sequence_spans.truncate(sequences_len);
        self.sequence_keys.truncate(sequences_len);
        self.mappings.truncate(mappings_len);
        self.mapping_spans.truncate(mappings_len);
        let kept = self.stand_ins.partition_point(|(id, _)| *id < mappings_len);
        self.stand_ins.truncate(kept);
        self.remaining_key_bytes = remaining_key_bytes;
        self.restore(fallback);
        Ok(false)
    }

    /// `readTagProperty`.
    fn read_tag_property(&mut self) -> Res<bool> {
        if self.ch() != unit(b'!') {
            return Ok(false);
        }
        match self.mode {
            Mode::Resolved => {}
            Mode::Refused => return Err(self.error(NO_PROPERTIES)),
            Mode::Document => return Err(self.error(NO_TAGS)),
        }
        if self.tag.is_some() {
            return Err(self.error("duplication of a tag property"));
        }
        self.position += 1;
        let mut ch = self.ch();
        let mut is_verbatim = false;
        let mut is_named = false;
        let mut tag_handle: Vec<u16> = vec![unit(b'!')];
        if ch == unit(b'<') {
            is_verbatim = true;
            self.position += 1;
            ch = self.ch();
        } else if ch == unit(b'!') {
            is_named = true;
            tag_handle = vec![unit(b'!'), unit(b'!')];
            self.position += 1;
            ch = self.ch();
        }

        let mut name_start = self.position;
        let tag_name: Vec<u16>;
        if is_verbatim {
            loop {
                self.position += 1;
                ch = self.ch();
                if ch == 0 || ch == unit(b'>') {
                    break;
                }
            }
            if self.position >= self.length {
                return Err(self.error("unexpected end of the stream within a verbatim tag"));
            }
            tag_name = self.input[name_start..self.position].to_vec();
            self.position += 1;
        } else {
            while ch != 0 && !is_ws_or_eol(ch) {
                if ch == unit(b'!') {
                    if is_named {
                        return Err(self.error("tag suffix cannot contain exclamation marks"));
                    }
                    tag_handle = self.input[name_start - 1..self.position + 1].to_vec();
                    if !is_tag_handle(&String::from_utf16_lossy(&tag_handle)) {
                        return Err(self.error("named tag handle cannot contain such characters"));
                    }
                    is_named = true;
                    name_start = self.position + 1;
                }
                self.position += 1;
                ch = self.ch();
            }
            tag_name = self.input[name_start..self.position].to_vec();
            if tag_name.iter().any(|&c| is_flow_indicator(c)) {
                return Err(self.error("tag suffix cannot contain flow indicator characters"));
            }
        }

        if !tag_name.is_empty() && !is_tag_uri(&tag_name) {
            return Err(self.error(&format!(
                "tag name cannot contain such characters: {}",
                String::from_utf16_lossy(&tag_name)
            )));
        }
        let name = decode_uri_component(&tag_name).ok_or_else(|| {
            self.error(&format!(
                "tag name is malformed: {}",
                String::from_utf16_lossy(&tag_name)
            ))
        })?;
        let handle = String::from_utf16_lossy(&tag_handle);
        self.tag = Some(Cow::Owned(if is_verbatim {
            name
        } else if let Some(prefix) = self.tag_map.get(&handle) {
            format!("{prefix}{name}")
        } else if handle == "!" {
            format!("!{name}")
        } else if handle == "!!" {
            format!("tag:yaml.org,2002:{name}")
        } else {
            return Err(self.error(&format!("undeclared tag handle \"{handle}\"")));
        }));
        Ok(true)
    }

    /// `readAnchorProperty`.
    fn read_anchor_property(&mut self) -> Res<bool> {
        if self.ch() != unit(b'&') {
            return Ok(false);
        }
        if self.mode == Mode::Refused {
            return Err(self.error(NO_PROPERTIES));
        }
        if self.anchor.is_some() {
            return Err(self.error("duplication of an anchor property"));
        }
        self.position += 1;
        let start = self.position;
        let mut ch = self.ch();
        while ch != 0 && !is_ws_or_eol(ch) && !is_flow_indicator(ch) {
            self.position += 1;
            ch = self.ch();
        }
        if self.position == start {
            return Err(self.error("name of an anchor node must contain at least one character"));
        }
        self.anchor = Some(String::from_utf16_lossy(&self.input[start..self.position]));
        Ok(true)
    }

    /// `readAlias`: the node that the anchor names, which may be a collection still being read.
    fn read_alias(&mut self) -> Res<bool> {
        if self.ch() != unit(b'*') {
            return Ok(false);
        }
        if self.mode == Mode::Refused {
            return Err(self.error(NO_PROPERTIES));
        }
        let mark = self.mark();
        self.position += 1;
        let start = self.position;
        let mut ch = self.ch();
        while ch != 0 && !is_ws_or_eol(ch) && !is_flow_indicator(ch) {
            self.position += 1;
            ch = self.ch();
        }
        if self.position == start {
            return Err(self.error("name of an alias node must contain at least one character"));
        }
        let name = String::from_utf16_lossy(&self.input[start..self.position]);
        let Some(&node) = self.anchor_map.get(&name) else {
            return Err(self.no_anchor(&name, mark));
        };
        self.result = if self.mode == Mode::Document {
            self.write_alias(name, node, mark)?
        } else {
            node
        };
        self.skip_separation_space(true);
        Ok(true)
    }

    /// `readBlockSequence`: `- ` entries at `node_indent`.
    fn read_block_sequence(&mut self, node_indent: isize) -> Res<bool> {
        let saved_tag = self.tag.clone();
        let saved_anchor = self.anchor.clone();
        let mut detected = false;

        // A leading tab means the line is not a block collection.
        if self.first_tab_in_line.is_some() {
            return Ok(false);
        }
        // Defer arena allocation for unanchored probes so scalar entries do not leave empty
        // collections in the arena. Anchored collections still get an ID early for self-references.
        let mut items = self.anchor.clone().map(|name| {
            let id = self.alloc_sequence();
            self.store_anchor(&name, Node::Sequence(id));
            id
        });

        let mut ch = self.ch();
        while ch != 0 {
            if let Some(tab) = self.first_tab_in_line {
                self.position = tab;
                return Err(self.error("tab characters must not be used in indentation"));
            }
            if ch != unit(b'-') || !is_ws_or_eol(self.at(self.position + 1)) {
                break;
            }
            detected = true;
            let item_span = (self.line + 1, self.position.saturating_sub(self.line_start));
            let items_id = *items.get_or_insert_with(|| self.alloc_sequence());
            self.position += 1;

            if self.skip_separation_space(true) > 0 && self.line_indent <= node_indent {
                self.sequences[items_id].push((Node::Null, item_span));
                ch = self.ch();
                continue;
            }

            let line = self.line;
            self.compose_node(node_indent, Context::BlockIn, false, true)?;
            let item = std::mem::replace(&mut self.result, Node::Null);
            self.sequences[items_id].push((item, self.last_node_span.max(item_span)));
            self.skip_separation_space(true);
            ch = self.ch();

            if (self.line == line || self.line_indent > node_indent) && ch != 0 {
                return Err(self.error("bad indentation of a sequence entry"));
            } else if self.line_indent < node_indent {
                break;
            }
        }

        if detected {
            let items_id = items.unwrap_or_else(|| self.alloc_sequence());
            self.tag = saved_tag;
            self.anchor = saved_anchor;
            self.kind = Some(Kind::Sequence);
            self.result = Node::Sequence(items_id);
        }
        Ok(detected)
    }

    /// `readBlockMapping`: the pairs of a block mapping at `node_indent`, with explicit (`?`) and
    /// implicit keys.
    fn read_block_mapping(&mut self, node_indent: isize, flow_indent: isize) -> Res<bool> {
        let saved_tag = self.tag.clone();
        let saved_anchor = self.anchor.clone();
        let mut at_explicit_key = false;
        let mut detected = false;
        // Set on every path that reaches the composing of a key or a value below.
        let mut allow_compact: bool;

        if self.first_tab_in_line.is_some() {
            return Ok(false);
        }
        let mut pairs = self.anchor.clone().map(|name| {
            let id = self.alloc_mapping();
            self.store_anchor(&name, Node::Mapping(id));
            id
        });
        let mut key_node = Node::Null;
        let mut value_node = Node::Null;
        let mut key_span = (self.line + 1, self.position.saturating_sub(self.line_start));

        let mut ch = self.ch();
        while ch != 0 {
            if !at_explicit_key && let Some(tab) = self.first_tab_in_line {
                self.position = tab;
                return Err(self.error("tab characters must not be used in indentation"));
            }

            let following = self.at(self.position + 1);
            let line = self.line;
            let entry_start = (self.line + 1, self.position.saturating_sub(self.line_start));

            if (ch == unit(b'?') || ch == unit(b':')) && is_ws_or_eol(following) {
                if ch == unit(b'?') {
                    if self.mode == Mode::Document {
                        return Err(self.error(NO_COMPLEX_KEYS));
                    }
                    if at_explicit_key {
                        let pairs_id = *pairs.get_or_insert_with(|| self.alloc_mapping());
                        self.store_pair(pairs_id, key_node, Node::Null, key_span, key_span)?;
                        key_node = Node::Null;
                        value_node = Node::Null;
                    }
                    detected = true;
                    pairs.get_or_insert_with(|| self.alloc_mapping());
                    at_explicit_key = true;
                    allow_compact = true;
                    key_span = entry_start;
                } else if at_explicit_key {
                    at_explicit_key = false;
                    allow_compact = true;
                } else {
                    return Err(self.error(
                        "incomplete explicit mapping pair; a key node is missed; or followed by a non-tabulated empty line",
                    ));
                }
                self.position += 1;
                ch = following;
            } else {
                let start = self.mark();
                if !self.compose_node(flow_indent, Context::FlowOut, false, true)? {
                    break;
                }
                let composed_span = self.last_node_span;
                let composed = self.last_node_start..self.position;
                if self.line == line {
                    ch = self.ch();
                    while is_whitespace(ch) {
                        self.position += 1;
                        ch = self.ch();
                    }
                    if ch == unit(b':') {
                        self.position += 1;
                        ch = self.ch();
                        if !is_ws_or_eol(ch) {
                            return Err(self.error(
                                "a whitespace character is expected after the key-value separator within a block mapping",
                            ));
                        }
                        if at_explicit_key {
                            let pairs_id = *pairs.get_or_insert_with(|| self.alloc_mapping());
                            self.store_pair(pairs_id, key_node, Node::Null, key_span, key_span)?;
                            value_node = Node::Null;
                        }
                        detected = true;
                        pairs.get_or_insert_with(|| self.alloc_mapping_at(composed_span));
                        at_explicit_key = false;
                        allow_compact = false;
                        key_node = self.key_as_written(self.result, composed)?;
                        key_span = composed_span;
                    } else if detected {
                        return Err(
                            self.error("can not read an implicit mapping pair; a colon is missed")
                        );
                    } else {
                        return self.end_without_mapping(saved_tag, saved_anchor, pairs, start);
                    }
                } else if detected {
                    return Err(self.error(
                        "can not read a block mapping entry; a multiline key may not be an implicit key",
                    ));
                } else {
                    return self.end_without_mapping(saved_tag, saved_anchor, pairs, start);
                }
            }

            if self.line == line || self.line_indent > node_indent {
                let mut value_span = key_span;
                if self.compose_node(node_indent, Context::BlockOut, true, allow_compact)? {
                    let node = std::mem::replace(&mut self.result, Node::Null);
                    if at_explicit_key {
                        key_node = node;
                        key_span = self.last_node_span;
                    } else {
                        value_node = node;
                        value_span = self.last_node_span;
                    }
                }
                if !at_explicit_key {
                    let pairs_id = *pairs.get_or_insert_with(|| self.alloc_mapping());
                    self.store_pair(pairs_id, key_node, value_node, key_span, value_span)?;
                    key_node = Node::Null;
                    value_node = Node::Null;
                }
                self.skip_separation_space(true);
                ch = self.ch();
            }

            if (self.line == line || self.line_indent > node_indent) && ch != 0 {
                return Err(self.error("bad indentation of a mapping entry"));
            } else if self.line_indent < node_indent {
                break;
            }
        }

        if at_explicit_key {
            let pairs_id = *pairs.get_or_insert_with(|| self.alloc_mapping());
            self.store_pair(pairs_id, key_node, Node::Null, key_span, key_span)?;
        }
        if detected {
            let pairs_id = pairs.unwrap_or_else(|| self.alloc_mapping());
            self.tag = saved_tag;
            self.anchor = saved_anchor;
            self.kind = Some(Kind::Mapping);
            self.result = Node::Mapping(pairs_id);
        } else if self.mode == Mode::Document {
            // What stands here is no key, such as a block scalar, and the anchor is still to be
            // given to it. `js-yaml` leaves it to the mapping.
            self.anchor = saved_anchor;
        }
        Ok(detected)
    }

    /// The end of [`State::read_block_mapping`] at a node that is no key: the result is that node's.
    /// `pairs` is the mapping that was started for the anchor.
    fn end_without_mapping(
        &mut self,
        tag: Option<Cow<'static, str>>,
        anchor: Option<String>,
        pairs: Option<usize>,
        start: Mark,
    ) -> Res<bool> {
        if self.mode == Mode::Document
            && let Some((name, pairs)) = anchor.as_ref().zip(pairs)
        {
            self.give_anchor_to_node(name, pairs, start)?;
        }
        self.tag = tag;
        self.anchor = anchor;
        Ok(true)
    }

    /// `storeMappingPair`: the key as an interned string ID, and the pair if the key is new.
    fn store_pair(
        &mut self,
        pairs: usize,
        key: Node,
        value: Node,
        key_span: Span,
        value_span: Span,
    ) -> Res<()> {
        let key_id = match key {
            // Reusing an existing arena handle allocates and copies zero bytes; retained keys are
            // charged against `ExpandBudget` when `to_yaml_on` clones them into the public tree.
            Node::String(id) => id,
            Node::Sequence(seq_id)
                if matches!(self.sequences[seq_id].as_slice(), [(Node::String(_), _)]) =>
            {
                let [(Node::String(id), _)] = self.sequences[seq_id].as_slice() else {
                    unreachable!()
                };
                *id
            }
            Node::Sequence(seq_id)
                if let Some((cached_len, key_id)) = self.sequence_keys[seq_id]
                    && cached_len == self.sequences[seq_id].len() =>
            {
                key_id
            }
            other => {
                let name = key_string(
                    &self.strings,
                    &self.sequences,
                    &mut self.remaining_key_bytes,
                    other,
                )
                .map_err(|message| {
                    let (line, column) = if let Node::Sequence(seq_id) = other {
                        self.sequence_spans[seq_id].max(key_span)
                    } else {
                        key_span
                    };
                    YamlError {
                        line,
                        column,
                        message: message.to_owned(),
                    }
                })?;
                let id = self.strings.len();
                self.strings.push(name);
                if let Node::Sequence(seq_id) = other {
                    self.sequence_keys[seq_id] = Some((self.sequences[seq_id].len(), id));
                }
                id
            }
        };
        let key_text = &self.strings[key_id];
        if self.mode != Mode::Document
            && self.mappings[pairs]
                .iter()
                .any(|entry| self.strings[entry.key] == *key_text)
        {
            return Err(self.error("duplicated mapping key"));
        }
        self.mappings[pairs].push(MappingEntry {
            key: key_id,
            value,
            key_span,
            value_span,
        });
        Ok(())
    }

    /// `readFlowCollection`: `[...]` or `{...}`, over as many lines as it takes.
    fn read_flow_collection(&mut self, node_indent: isize) -> Res<bool> {
        let saved_tag = self.tag.clone();
        let saved_anchor = self.anchor.clone();
        let (terminator, is_mapping) = match self.ch() {
            c if c == unit(b'[') => (unit(b']'), false),
            c if c == unit(b'{') => (unit(b'}'), true),
            _ => return Ok(false),
        };
        let collection = if is_mapping {
            let pairs = self.alloc_mapping();
            if let Some(name) = self.anchor.clone() {
                self.store_anchor(&name, Node::Mapping(pairs));
            }
            CollectionId::Mapping(pairs)
        } else {
            let items = self.alloc_sequence();
            if let Some(name) = self.anchor.clone() {
                self.store_anchor(&name, Node::Sequence(items));
            }
            CollectionId::Sequence(items)
        };

        self.position += 1;
        let mut ch = self.ch();
        let mut read_next = true;

        while ch != 0 {
            self.skip_separation_space(true);
            ch = self.ch();

            if ch == terminator {
                self.position += 1;
                self.tag = saved_tag;
                self.anchor = saved_anchor;
                self.kind = Some(if is_mapping {
                    Kind::Mapping
                } else {
                    Kind::Sequence
                });
                self.result = match collection {
                    CollectionId::Mapping(pairs) => Node::Mapping(pairs),
                    CollectionId::Sequence(items) => Node::Sequence(items),
                };
                return Ok(true);
            } else if !read_next {
                return Err(self.error("missed comma between flow collection entries"));
            } else if ch == unit(b',') {
                return Err(self.error("expected the node content, but found ','"));
            }

            let mut is_pair = false;
            let mut is_explicit_pair = false;
            if ch == unit(b'?') && is_ws_or_eol(self.at(self.position + 1)) {
                if self.mode == Mode::Document {
                    return Err(self.error(NO_COMPLEX_KEYS));
                }
                is_pair = true;
                is_explicit_pair = true;
                self.position += 1;
                self.skip_separation_space(true);
            }

            let line = self.line;
            self.compose_node(node_indent, Context::FlowIn, false, true)?;
            let key_span = self.last_node_span;
            let key = self.last_node_start..self.position;
            let mut key_node = std::mem::replace(&mut self.result, Node::Null);
            self.skip_separation_space(true);
            ch = self.ch();

            let mut value_node = Node::Null;
            let mut value_span = key_span;
            if (is_explicit_pair || self.line == line) && ch == unit(b':') {
                is_pair = true;
                self.position += 1;
                self.skip_separation_space(true);
                self.compose_node(node_indent, Context::FlowIn, false, true)?;
                value_span = self.last_node_span;
                value_node = std::mem::replace(&mut self.result, Node::Null);
            }
            if is_mapping || is_pair {
                key_node = self.key_as_written(key_node, key)?;
            }

            match collection {
                CollectionId::Mapping(pairs) => {
                    self.store_pair(pairs, key_node, value_node, key_span, value_span)?;
                }
                CollectionId::Sequence(items) if is_pair => {
                    // A pair in a sequence is a mapping of its own.
                    let single = self.alloc_mapping();
                    self.mapping_spans[single] = key_span;
                    self.store_pair(single, key_node, value_node, key_span, value_span)?;
                    self.sequences[items].push((Node::Mapping(single), key_span));
                }
                CollectionId::Sequence(items) => {
                    self.sequences[items].push((key_node, key_span));
                }
            }

            self.skip_separation_space(true);
            ch = self.ch();
            if ch == unit(b',') {
                read_next = true;
                self.position += 1;
                ch = self.ch();
            } else {
                read_next = false;
            }
        }

        Err(self.error("unexpected end of the stream within a flow collection"))
    }

    /// `readBlockScalar`: `|` (literal) or `>` (folded) with its header.
    fn read_block_scalar(&mut self, node_indent: isize) -> Res<bool> {
        let folding = match self.ch() {
            c if c == unit(b'|') => false,
            c if c == unit(b'>') => true,
            _ => return Ok(false),
        };
        self.kind = Some(Kind::Scalar);
        let mut out: Vec<u16> = Vec::new();
        let mut chomping = Chomping::Clip;
        let mut did_read = false;
        let mut detected_indent = false;
        let mut text_indent = node_indent;
        let mut empty_lines: usize = 0;
        let mut at_more_indented = false;

        let mut ch = self.ch();
        while ch != 0 {
            self.position += 1;
            ch = self.ch();
            if ch == unit(b'+') || ch == unit(b'-') {
                if chomping != Chomping::Clip {
                    return Err(self.error("repeat of a chomping mode identifier"));
                }
                chomping = if ch == unit(b'+') {
                    Chomping::Keep
                } else {
                    Chomping::Strip
                };
            } else if (unit(b'0')..=unit(b'9')).contains(&ch) {
                let digit = isize::from(u8::try_from(ch - unit(b'0')).unwrap_or(0));
                if digit == 0 {
                    return Err(self.error(
                        "bad explicit indentation width of a block scalar; it cannot be less than one",
                    ));
                }
                if detected_indent {
                    return Err(self.error("repeat of an indentation width identifier"));
                }
                text_indent = node_indent + digit - 1;
                detected_indent = true;
            } else {
                break;
            }
        }

        if is_whitespace(ch) {
            loop {
                self.position += 1;
                ch = self.ch();
                if !is_whitespace(ch) {
                    break;
                }
            }
            if ch == unit(b'#') {
                loop {
                    self.position += 1;
                    ch = self.ch();
                    if is_eol(ch) || ch == 0 {
                        break;
                    }
                }
            }
        }

        while ch != 0 {
            self.read_line_break()?;
            self.line_indent = 0;
            ch = self.ch();

            while (!detected_indent || self.line_indent < text_indent) && ch == SPACE {
                self.line_indent += 1;
                self.position += 1;
                ch = self.ch();
            }

            if !detected_indent && self.line_indent > text_indent {
                text_indent = self.line_indent;
            }

            if is_eol(ch) {
                empty_lines += 1;
                continue;
            }

            if !detected_indent && text_indent == 0 {
                return Err(self.error("missing indentation for block scalar"));
            }

            // The end of the scalar: the chomping decides the trailing line breaks.
            if self.line_indent < text_indent {
                match chomping {
                    Chomping::Keep => {
                        push_line_breaks(
                            &mut out,
                            if did_read {
                                1 + empty_lines
                            } else {
                                empty_lines
                            },
                        );
                    }
                    Chomping::Clip => {
                        if did_read {
                            out.push(LF);
                        }
                    }
                    Chomping::Strip => {}
                }
                break;
            }

            if folding {
                if is_whitespace(ch) {
                    // A more-indented line is not folded.
                    at_more_indented = true;
                    push_line_breaks(
                        &mut out,
                        if did_read {
                            1 + empty_lines
                        } else {
                            empty_lines
                        },
                    );
                } else if at_more_indented {
                    at_more_indented = false;
                    push_line_breaks(&mut out, empty_lines + 1);
                } else if empty_lines == 0 {
                    if did_read {
                        out.push(SPACE);
                    }
                } else {
                    push_line_breaks(&mut out, empty_lines);
                }
            } else {
                push_line_breaks(
                    &mut out,
                    if did_read {
                        1 + empty_lines
                    } else {
                        empty_lines
                    },
                );
            }

            did_read = true;
            detected_indent = true;
            empty_lines = 0;
            let start = self.position;
            while !is_eol(ch) && ch != 0 {
                self.position += 1;
                ch = self.ch();
            }
            self.capture(&mut out, start, self.position, false)?;
        }

        let text = self.text(&out);
        self.result = if self.mode == Mode::Document && !folding {
            self.write(Written::Literal(text))
        } else {
            self.intern_string(text)
        };
        Ok(true)
    }

    /// `readSingleQuotedScalar`.
    fn read_single_quoted(&mut self) -> Res<bool> {
        if self.ch() != unit(b'\'') {
            return Ok(false);
        }
        self.kind = Some(Kind::Scalar);
        self.position += 1;
        let mut out: Vec<u16> = Vec::new();
        let mut capture_start = self.position;
        let mut capture_end = self.position;

        loop {
            let mut ch = self.ch();
            if ch == 0 {
                break;
            }
            if ch == unit(b'\'') {
                self.capture(&mut out, capture_start, self.position, true)?;
                self.position += 1;
                ch = self.ch();
                if ch == unit(b'\'') {
                    capture_start = self.position;
                    self.position += 1;
                    capture_end = self.position;
                } else {
                    let text = self.text(&out);
                    self.result = self.intern_string(text);
                    return Ok(true);
                }
            } else if is_eol(ch) {
                self.capture(&mut out, capture_start, capture_end, true)?;
                let breaks = self.skip_separation_space(false);
                write_folded_lines(&mut out, breaks);
                capture_start = self.position;
                capture_end = self.position;
            } else if self.position == self.line_start && self.test_document_separator() {
                return Err(
                    self.error("unexpected end of the document within a single quoted scalar")
                );
            } else {
                self.position += 1;
                if !is_whitespace(ch) {
                    capture_end = self.position;
                }
            }
        }
        Err(self.error("unexpected end of the stream within a single quoted scalar"))
    }

    /// `readDoubleQuotedScalar`, with its escapes.
    fn read_double_quoted(&mut self) -> Res<bool> {
        if self.ch() != unit(b'"') {
            return Ok(false);
        }
        self.kind = Some(Kind::Scalar);
        self.position += 1;
        let mut out: Vec<u16> = Vec::new();
        let mut capture_start = self.position;
        let mut capture_end = self.position;

        loop {
            let mut ch = self.ch();
            if ch == 0 {
                break;
            }
            if ch == unit(b'"') {
                self.capture(&mut out, capture_start, self.position, true)?;
                self.position += 1;
                let text = self.text(&out);
                self.result = self.intern_string(text);
                return Ok(true);
            } else if ch == unit(b'\\') {
                self.capture(&mut out, capture_start, self.position, true)?;
                self.position += 1;
                ch = self.ch();
                if is_eol(ch) {
                    // An escaped line break joins the lines, with no fold.
                    self.skip_separation_space(false);
                } else if let Some(escaped) = simple_escape(ch) {
                    out.push(escaped);
                    self.position += 1;
                } else if let Some(digits) = escaped_hex_len(ch) {
                    let mut value: i32 = 0;
                    for _ in 0..digits {
                        self.position += 1;
                        let digit = from_hex(self.ch())
                            .ok_or_else(|| self.error("expected hexadecimal character"))?;
                        value = value.wrapping_shl(4).wrapping_add(digit);
                    }
                    out.extend(code_units(value));
                    self.position += 1;
                } else {
                    return Err(self.error("unknown escape sequence"));
                }
                capture_start = self.position;
                capture_end = self.position;
            } else if is_eol(ch) {
                self.capture(&mut out, capture_start, capture_end, true)?;
                let breaks = self.skip_separation_space(false);
                write_folded_lines(&mut out, breaks);
                capture_start = self.position;
                capture_end = self.position;
            } else if self.position == self.line_start && self.test_document_separator() {
                return Err(
                    self.error("unexpected end of the document within a double quoted scalar")
                );
            } else {
                self.position += 1;
                if !is_whitespace(ch) {
                    capture_end = self.position;
                }
            }
        }
        Err(self.error("unexpected end of the stream within a double quoted scalar"))
    }

    /// `readPlainScalar`: a scalar that may run over several lines, as far as its indentation goes.
    fn read_plain_scalar(&mut self, node_indent: isize, within_flow: bool) -> Res<Option<String>> {
        let saved_kind = self.kind;
        let saved_result = self.result;
        let mut ch = self.ch();

        if is_ws_or_eol(ch)
            || is_flow_indicator(ch)
            || matches!(
                ch,
                0x23 | 0x26 | 0x2A | 0x21 | 0x7C | 0x3E | 0x27 | 0x22 | 0x25 | 0x40 | 0x60
            )
        {
            return Ok(None);
        }
        if ch == unit(b'?') || ch == unit(b'-') {
            let following = self.at(self.position + 1);
            if is_ws_or_eol(following) || (within_flow && is_flow_indicator(following)) {
                return Ok(None);
            }
        }

        self.kind = Some(Kind::Scalar);
        let mut out: Vec<u16> = Vec::new();
        let mut capture_start = self.position;
        let mut capture_end = self.position;
        let mut has_pending_content = false;
        // The line of the last line break that was skipped, for the folding of the lines.
        let mut pending_line = self.line;

        while ch != 0 {
            if ch == unit(b':') {
                let following = self.at(self.position + 1);
                if is_ws_or_eol(following) || (within_flow && is_flow_indicator(following)) {
                    break;
                }
            } else if ch == unit(b'#') {
                let preceding = if self.position == 0 {
                    0
                } else {
                    self.input[self.position - 1]
                };
                if is_ws_or_eol(preceding) {
                    break;
                }
            } else if (self.position == self.line_start && self.test_document_separator())
                || (within_flow && is_flow_indicator(ch))
            {
                break;
            } else if is_eol(ch) {
                let (line, line_start, line_indent) =
                    (self.line, self.line_start, self.line_indent);
                pending_line = line;
                self.skip_separation_space(false);

                if self.line_indent >= node_indent {
                    has_pending_content = true;
                    ch = self.ch();
                    continue;
                }
                // The next line belongs to another node: the scalar ends where it did.
                self.position = capture_end;
                self.line = line;
                self.line_start = line_start;
                self.line_indent = line_indent;
                break;
            }

            if has_pending_content {
                self.capture(&mut out, capture_start, capture_end, false)?;
                write_folded_lines(&mut out, self.line - pending_line);
                capture_start = self.position;
                capture_end = self.position;
                has_pending_content = false;
            }

            if !is_whitespace(ch) {
                capture_end = self.position + 1;
            }
            self.position += 1;
            ch = self.ch();
        }

        let last = self.segment(capture_start, capture_end, false)?;
        if out.is_empty() && !last.is_empty() {
            return Ok(Some(self.text(last)));
        }
        out.extend_from_slice(last);
        if !out.is_empty() {
            return Ok(Some(self.text(&out)));
        }
        self.kind = saved_kind;
        self.result = saved_result;
        Ok(None)
    }
}

/// `composeNode`'s indentation of a node against its parent: 1 for deeper, 0 for equal, -1 for
/// shallower.
fn indent_relation(line_indent: isize, parent_indent: isize) -> i8 {
    match line_indent.cmp(&parent_indent) {
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Less => -1,
    }
}

/// `writeFoldedLines`: one line break folds to a space, more are kept but the first.
fn write_folded_lines(out: &mut Vec<u16>, breaks: usize) {
    match breaks {
        0 => {}
        1 => out.push(SPACE),
        many => push_line_breaks(out, many - 1),
    }
}

fn push_line_breaks(out: &mut Vec<u16>, count: usize) {
    out.extend(std::iter::repeat_n(LF, count));
}

/// `PATTERN_NON_PRINTABLE`, with a surrogate pair as one character.
fn has_non_printable(units: &[u16]) -> bool {
    for (i, &c) in units.iter().enumerate() {
        if matches!(
            c,
            0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F | 0x7F..=0x84 | 0x86..=0x9F | 0xFFFE | 0xFFFF
        ) {
            return true;
        }
        if (0xD800..=0xDBFF).contains(&c) {
            if !units
                .get(i + 1)
                .is_some_and(|next| (0xDC00..=0xDFFF).contains(next))
            {
                return true;
            }
        } else if (0xDC00..=0xDFFF).contains(&c)
            && (i == 0 || !(0xD800..=0xDBFF).contains(&units[i - 1]))
        {
            return true;
        }
    }
    false
}

/// `simpleEscapeSequence`: the escapes that take one character.
fn simple_escape(c: u16) -> Option<u16> {
    Some(match c {
        0x30 => 0x00,
        0x61 => 0x07,
        0x62 => 0x08,
        0x74 | 0x09 => 0x09,
        0x6E => 0x0A,
        0x76 => 0x0B,
        0x66 => 0x0C,
        0x72 => 0x0D,
        0x65 => 0x1B,
        0x20 => 0x20,
        0x22 => 0x22,
        0x2F => 0x2F,
        0x5C => 0x5C,
        0x4E => 0x85,
        0x5F => 0xA0,
        0x4C => 0x2028,
        0x50 => 0x2029,
        _ => return None,
    })
}

/// `escapedHexLen`: the digits of `\x`, `\u` and `\U`.
fn escaped_hex_len(c: u16) -> Option<usize> {
    match c {
        0x78 => Some(2),
        0x75 => Some(4),
        0x55 => Some(8),
        _ => None,
    }
}

fn from_hex(c: u16) -> Option<i32> {
    match c {
        0x30..=0x39 => Some(i32::from(c - 0x30)),
        0x41..=0x46 | 0x61..=0x66 => Some(i32::from((c | 0x20) - 0x61 + 10)),
        _ => None,
    }
}

/// `charFromCodepoint` and `String.fromCharCode`: the code units of an escaped value. A value above
/// the BMP is a surrogate pair computed as `js-yaml` computes it, with each unit taken modulo 2^16.
fn code_units(value: i32) -> Vec<u16> {
    if value <= 0xFFFF {
        return vec![value.rem_euclid(0x1_0000) as u16];
    }
    let offset = i64::from(value) - 0x1_0000;
    vec![
        ((offset >> 10) + 0xD800).rem_euclid(0x1_0000) as u16,
        ((offset & 0x3FF) + 0xDC00) as u16,
    ]
}

/// The string a mapping key becomes, as `storeMappingPair` makes it with `String(keyNode)`: an
/// array joins its items, and an object is `[object Object]`.
fn key_string(
    strings: &[String],
    sequences: &[Vec<SequenceItem>],
    remaining_bytes: &mut usize,
    key: Node,
) -> Result<String, &'static str> {
    let take = |remaining: &mut usize, len: usize| -> Result<(), &'static str> {
        *remaining = remaining.checked_sub(len).ok_or(EXPANSION_LIMIT)?;
        Ok(())
    };
    Ok(match key {
        Node::Null | Node::Written(_) => {
            take(remaining_bytes, 4)?;
            "null".to_owned()
        }
        Node::Bool(flag) => {
            let text = if flag { "true" } else { "false" };
            take(remaining_bytes, text.len())?;
            text.to_owned()
        }
        Node::Number(number) => {
            let text = js_number_string(number);
            take(remaining_bytes, text.len())?;
            text
        }
        Node::String(id) => {
            let text = &strings[id];
            take(remaining_bytes, text.len())?;
            text.clone()
        }
        Node::Mapping(_) => {
            take(remaining_bytes, "[object Object]".len())?;
            "[object Object]".to_owned()
        }
        Node::Sequence(id) => {
            let items = &sequences[id];
            let mut out = String::new();
            for (index, &(item, _)) in items.iter().enumerate() {
                if index > 0 {
                    take(remaining_bytes, 1)?;
                    out.push(',');
                }
                match item {
                    Node::Sequence(_) => {
                        return Err("nested arrays are not supported inside keys");
                    }
                    Node::Null | Node::Written(_) => {}
                    Node::Bool(flag) => {
                        let text = if flag { "true" } else { "false" };
                        take(remaining_bytes, text.len())?;
                        out.push_str(text);
                    }
                    Node::Number(number) => {
                        let text = js_number_string(number);
                        take(remaining_bytes, text.len())?;
                        out.push_str(&text);
                    }
                    Node::String(str_id) => {
                        let text = &strings[str_id];
                        take(remaining_bytes, text.len())?;
                        out.push_str(text);
                    }
                    Node::Mapping(_) => {
                        take(remaining_bytes, "[object Object]".len())?;
                        out.push_str("[object Object]");
                    }
                }
            }
            out
        }
    })
}

/// The version of a `%YAML` directive: two runs of ASCII digits around a dot.
fn split_version(text: &str) -> Option<(&str, &str)> {
    let (major, minor) = text.split_once('.')?;
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (digits(major) && digits(minor)).then_some((major, minor))
}

/// `PATTERN_TAG_HANDLE`: `!`, `!!`, or `!` around a word of letters, digits and dashes.
fn is_tag_handle(text: &str) -> bool {
    match text {
        "!" | "!!" => true,
        _ => {
            let Some(inner) = text
                .strip_prefix('!')
                .and_then(|rest| rest.strip_suffix('!'))
            else {
                return false;
            };
            !inner.is_empty()
                && inner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }
    }
}

/// `PATTERN_TAG_URI`: a first character that is not a flow indicator, then percent escapes and the
/// characters of a URI.
fn is_tag_uri(units: &[u16]) -> bool {
    let Some((&first, rest)) = units.split_first() else {
        return false;
    };
    if is_flow_indicator(first) {
        return false;
    }
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == unit(b'%') {
            if !(rest.get(i + 1).is_some_and(|&c| hex_digit(c).is_some())
                && rest.get(i + 2).is_some_and(|&c| hex_digit(c).is_some()))
            {
                return false;
            }
            i += 3;
        } else if rest[i] < 0x80 && is_uri_char(rest[i] as u8) {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn is_uri_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-#;/?:@&=+$,_.!~*'()[]".contains(&b)
}

fn hex_digit(c: u16) -> Option<u8> {
    u8::try_from(c)
        .ok()
        .and_then(|b| (b as char).to_digit(16))
        .and_then(|digit| u8::try_from(digit).ok())
}

/// `decodeURIComponent`: the percent escapes as UTF-8 bytes, or `None` where JavaScript throws.
fn decode_uri_component(units: &[u16]) -> Option<String> {
    let mut bytes: Vec<u8> = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        if units[i] == unit(b'%') {
            let high = hex_digit(*units.get(i + 1)?)?;
            let low = hex_digit(*units.get(i + 2)?)?;
            bytes.push(high * 16 + low);
            i += 3;
        } else {
            let width = if (0xD800..=0xDBFF).contains(&units[i]) {
                2
            } else {
                1
            };
            let text = String::from_utf16(units.get(i..i + width)?).ok()?;
            bytes.extend_from_slice(text.as_bytes());
            i += width;
        }
    }
    String::from_utf8(bytes).ok()
}

/// The schema's null spellings.
fn resolve_null(text: &str) -> bool {
    matches!(text, "~" | "null" | "Null" | "NULL")
}

fn resolve_bool(text: &str) -> Option<bool> {
    match text {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

/// The schema's integer: an optional sign, then decimal digits, or `0b`, `0x`, `0o` with digits
/// of their base. `None` when the text is not one, or when its value is not finite.
fn resolve_integer(text: &str) -> Option<f64> {
    let (sign, body) = match text.as_bytes().first() {
        Some(b'-') => (-1.0, &text[1..]),
        Some(b'+') => (1.0, &text[1..]),
        _ => (1.0, text),
    };
    if body == "0" {
        return Some(0.0);
    }
    let (radix, digits) = match body.as_bytes() {
        [b'0', b'b', ..] => (2, &body[2..]),
        [b'0', b'x', ..] => (16, &body[2..]),
        [b'0', b'o', ..] => (8, &body[2..]),
        _ => (10, body),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let value = if radix == 10 {
        digits.parse::<f64>().ok()?
    } else {
        digits.chars().fold(0.0, |acc, c| {
            acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
        })
    };
    value.is_finite().then_some(sign * value)
}

/// The schema's float pattern, including `.inf` and `.nan`. A decimal that overflows to infinity is
/// not a float, as in `js-yaml`:
/// `[-+]?[0-9]+(\.[0-9]*)?([eE][-+]?[0-9]+)?|\.[0-9]+([eE][-+]?[0-9]+)?|[-+]?\.(inf|Inf|INF)|\.(nan|NaN|NAN)`.
fn resolve_float(text: &str) -> Option<f64> {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    let signed = body.len() < text.len();
    let special = match body {
        ".inf" | ".Inf" | ".INF" if text.starts_with('-') => Some(f64::NEG_INFINITY),
        ".inf" | ".Inf" | ".INF" => Some(f64::INFINITY),
        ".nan" | ".NaN" | ".NAN" if !signed => Some(f64::NAN),
        _ => None,
    };
    if special.is_some() {
        return special;
    }
    let digits_len = |text: &str| -> usize {
        text.bytes()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    let whole = digits_len(body);
    let mut rest = &body[whole..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = digits_len(fraction);
        if whole == 0 && (signed || digits == 0) {
            return None;
        }
        rest = &fraction[digits..];
    } else if whole == 0 {
        return None;
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['-', '+']).unwrap_or(exponent);
        if exponent.is_empty() || digits_len(exponent) < exponent.len() {
            return None;
        }
    } else if !rest.is_empty() {
        return None;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// `Number.prototype.toString` as ECMAScript defines it for the shortest round-trip digits.
fn js_number_string(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_owned();
    }
    if number == 0.0 {
        return "0".to_owned();
    }
    let scientific = format!("{:e}", number.abs());
    let (mantissa, exponent) = scientific
        .split_once('e')
        .unwrap_or((scientific.as_str(), "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let length = digits.len() as i32;
    let point = exponent + 1;
    let body = if length <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - length) as usize))
    } else if 0 < point && point <= 21 {
        let (whole, fraction) = digits.split_at(point as usize);
        format!("{whole}.{fraction}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() {
            String::new()
        } else {
            format!(".{rest}")
        };
        let sign = if point > 0 { "+" } else { "-" };
        format!("{first}{rest}e{sign}{}", (point - 1).abs())
    };
    if number < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Yaml {
        load(text).expect("loads").expect("has a document")
    }

    fn pair(key: &str, value: Yaml) -> Yaml {
        Yaml::Mapping(vec![(key.into(), value)])
    }

    #[test]
    fn plain_scalars_follow_the_json_schema() {
        assert_eq!(value("a: ~"), pair("a", Yaml::Null));
        assert_eq!(value("a: TRUE"), pair("a", Yaml::Bool(true)));
        assert_eq!(value("a: tRUE"), pair("a", Yaml::String("tRUE".into())));
        assert_eq!(value("a: 0x1F"), pair("a", Yaml::Number(31.0)));
        assert_eq!(value("a: -0o17"), pair("a", Yaml::Number(-15.0)));
        assert_eq!(value("a: 007"), pair("a", Yaml::Number(7.0)));
        assert_eq!(value("a: .5"), pair("a", Yaml::Number(0.5)));
        assert_eq!(value("a: 1e5"), pair("a", Yaml::Number(100000.0)));
        assert_eq!(value("a: 1_000"), pair("a", Yaml::String("1_000".into())));
        assert_eq!(value("a: -.5"), pair("a", Yaml::String("-.5".into())));
        assert_eq!(value("a: 1e400"), pair("a", Yaml::String("1e400".into())));
        assert_eq!(value("a: 1.5E-2"), pair("a", Yaml::Number(0.015)));
        for text in ["1e", "1e+", "1e5x", "1.5.2"] {
            assert_eq!(
                value(&format!("a: {text}")),
                pair("a", Yaml::String(text.into()))
            );
        }
    }

    #[test]
    fn infinity_and_nan_are_numbers() {
        let Yaml::Mapping(pairs) = value("a: .inf\nb: -.Inf\nc: .NAN") else {
            panic!("a mapping");
        };
        assert_eq!(pairs[0].1, Yaml::Number(f64::INFINITY));
        assert_eq!(pairs[1].1, Yaml::Number(f64::NEG_INFINITY));
        assert!(matches!(pairs[2].1, Yaml::Number(number) if number.is_nan()));
        assert_eq!(Value::from(&pairs[0].1), Value::Number(f64::INFINITY));
    }

    #[test]
    fn quoted_and_block_scalars_are_strings() {
        assert_eq!(value("a: 'true'"), pair("a", Yaml::String("true".into())));
        assert_eq!(
            value("a: |\n  x\n  y\n"),
            pair("a", Yaml::String("x\ny\n".into()))
        );
        assert_eq!(
            value("a: >\n  x\n  y\n"),
            pair("a", Yaml::String("x y\n".into()))
        );
    }

    #[test]
    fn quoted_lines_may_have_any_indentation() {
        let inner = |text: &str| match value(text) {
            Yaml::Mapping(pairs) => pairs[0].1.clone(),
            other => other,
        };
        let inner_pair = |value: &str| pair("b", Yaml::String(value.into()));
        assert_eq!(inner("a:\n  b: \"x\ny\""), inner_pair("x y"));
        assert_eq!(inner("a:\n  b: \"x\n\ty\""), inner_pair("x y"));
        assert_eq!(inner("a:\n  b: 'x\n y ''z'''"), inner_pair("x y 'z'"));
        assert_eq!(inner("a:\n  b: \"x\n   \n y\n  \""), inner_pair("x\ny "));
        assert_eq!(inner("a:\n  b: \"x \\\ny\""), inner_pair("x y"));
        assert!(load("a:\n  b: \"x\n---\ny\"").is_err());
        assert!(load("a:\n  b: \"x\ny").is_err());
    }

    #[test]
    fn keys_become_strings() {
        assert_eq!(value("1.0: a"), pair("1", Yaml::String("a".into())));
        assert_eq!(value("null: a"), pair("null", Yaml::String("a".into())));
        assert_eq!(value("[a, b]: c"), pair("a,b", Yaml::String("c".into())));
        assert_eq!(value("[~]: c"), pair("", Yaml::String("c".into())));
    }

    #[test]
    fn a_repeated_key_is_an_error() {
        assert!(load("a: 1\na: 2").is_err());
    }

    #[test]
    fn two_documents_are_an_error() {
        assert!(load("--- 1\n--- 2").is_err());
    }

    #[test]
    fn an_empty_stream_is_no_document() {
        assert_eq!(load("").expect("loads"), None);
        assert_eq!(load("  \n").expect("loads"), None);
        assert_eq!(load("# only a comment").expect("loads"), Some(Yaml::Null));
    }

    #[test]
    fn core_tags_convert_and_others_are_errors() {
        assert_eq!(value("a: !!str 1"), pair("a", Yaml::String("1".into())));
        assert_eq!(value("a: !!int \"1\""), pair("a", Yaml::Number(1.0)));
        assert_eq!(value("a: !!map"), pair("a", Yaml::Mapping(vec![])));
        assert_eq!(value("a: !!seq"), pair("a", Yaml::Sequence(vec![])));
        assert!(load("a: !!int x").is_err());
        assert!(load("a: !!binary aGk=").is_err());
        assert!(load("a: !local 1").is_err());
    }

    #[test]
    fn aliases_copy_the_anchored_value() {
        assert_eq!(
            value("a: &x 1\nb: *x"),
            Yaml::Mapping(vec![
                ("a".into(), Yaml::Number(1.0)),
                ("b".into(), Yaml::Number(1.0))
            ])
        );
    }

    #[test]
    fn a_collection_that_contains_itself_has_no_tree() {
        assert!(load("a: &x [*x]").is_err());
        // The alias is not stored in the collection, so the mapping is a tree.
        assert_eq!(
            value("&x\n  *x : 1"),
            pair("[object Object]", Yaml::Number(1.0))
        );
    }

    #[test]
    fn billion_laughs_alias_dag_is_rejected() {
        // 15 levels (a0..a14) expand to ~131k nodes: well above `MIN_EXPANDED_NODES` (50,000),
        // yet small enough to fail cleanly rather than OOM the test process if the guard regresses.
        let mut yaml = String::from("a0: &a0 [1, 1]\n");
        for i in 1..15 {
            yaml.push_str(&format!("a{i}: &a{i} [*a{}, *a{}]\n", i - 1, i - 1));
        }
        let error = load(&yaml).expect_err("15-level alias DAG must fail");
        assert_eq!(error.message, EXPANSION_LIMIT);
    }

    #[test]
    fn alias_free_sequence_above_50_000_nodes_loads() {
        let mut yaml = String::from("series: [");
        for i in 0..50_000 {
            if i > 0 {
                yaml.push(',');
            }
            yaml.push('1');
        }
        yaml.push(']');
        let Yaml::Mapping(pairs) = value(&yaml) else {
            panic!("a mapping");
        };
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].0, "series");
        let Yaml::Sequence(items) = &pairs[0].1 else {
            panic!("a sequence");
        };
        assert_eq!(items.len(), 50_000);
    }

    #[test]
    fn small_alias_dag_within_budget_loads() {
        let mut yaml = String::from("a0: &a0 [1, 1]\n");
        for i in 1..8 {
            yaml.push_str(&format!("a{i}: &a{i} [*a{}, *a{}]\n", i - 1, i - 1));
        }
        let Yaml::Mapping(pairs) = value(&yaml) else {
            panic!("a mapping");
        };
        assert_eq!(pairs.len(), 8);
    }

    #[test]
    fn string_alias_amplification_is_rejected() {
        let payload = "x".repeat(40_000);
        let mut yaml = format!("s: &s \"{payload}\"\na: &a [*s, *s, *s, *s]\n");
        yaml.push_str("b: &b [*a, *a, *a, *a]\n");
        yaml.push_str("c: [*b, *b, *b, *b]\n");
        let error = load(&yaml).expect_err("string amplification DAG must fail");
        assert_eq!(error.message, EXPANSION_LIMIT);
    }

    #[test]
    fn mapping_key_alias_amplification_is_rejected() {
        // Direct unit test on `key_string` with a small remaining budget, independent of `to_yaml`.
        let strings = vec!["k".repeat(32)];
        let sequences = vec![vec![
            (Node::String(0), (1, 0)),
            (Node::String(0), (1, 0)),
            (Node::String(0), (1, 0)),
        ]];
        let mut remaining = 64;
        assert_eq!(
            key_string(&strings, &sequences, &mut remaining, Node::Sequence(0)),
            Err(EXPANSION_LIMIT)
        );

        // End-to-end check proving rejection occurs while reading the key (before the trailing
        // syntax error and before `to_yaml` runs): `s` alone is 40 KB, well under the 1 MiB budget.
        let payload = "k".repeat(40_000);
        let refs = vec!["*s"; 40].join(", ");
        let yaml = format!("s: &s \"{payload}\"\nm:\n  ? [{refs}]\n  : 1\n  [unterminated\n");
        let error = load(&yaml).expect_err("mapping key amplification must fail during parsing");
        assert_eq!(error.message, EXPANSION_LIMIT);
    }

    #[test]
    fn deep_alias_chain_is_rejected_without_stack_overflow() {
        let mut yaml = String::from("a0: &a0 [1]\n");
        for i in 1..=250 {
            yaml.push_str(&format!("a{i}: &a{i} [*a{}]\n", i - 1));
        }
        let error = load(&yaml).expect_err("deep alias chain must fail");
        assert_eq!(error.message, EXPANSION_DEPTH_LIMIT);
    }

    #[test]
    fn cyclic_anchors_reject_without_reference_cycles() {
        let payload = "a".repeat(40_000);
        let seq_cycle = format!("a: &x [*x, \"{payload}\"]\n");
        let map_cycle = format!("a: &x {{self: *x, data: \"{payload}\"}}\n");
        let mutual_cycle = "a: &x [b: &y [*x]]\n";
        for _ in 0..32 {
            assert_eq!(load(&seq_cycle).unwrap_err().message, CYCLIC);
            assert_eq!(load(&map_cycle).unwrap_err().message, CYCLIC);
            assert_eq!(load(mutual_cycle).unwrap_err().message, CYCLIC);
        }
    }

    #[test]
    fn a_colon_without_a_key_is_an_error() {
        assert!(load(":").is_err());
        assert!(load(": >-\n  a").is_err());
        assert!(load("a: 1\n: b").is_err());
        assert_eq!(
            value("? \n: a"),
            Yaml::Mapping(vec![("null".into(), Yaml::String("a".into()))])
        );
    }

    #[test]
    fn a_tab_separates_a_key_from_its_value() {
        assert_eq!(value("a:\tb"), pair("a", Yaml::String("b".into())));
    }

    #[test]
    fn flow_collections_may_continue_at_any_indentation() {
        assert_eq!(
            value("a: [1,\n2]"),
            pair(
                "a",
                Yaml::Sequence(vec![Yaml::Number(1.0), Yaml::Number(2.0)])
            )
        );
    }

    #[test]
    fn numbers_print_as_javascript_does() {
        assert_eq!(js_number_string(1.5), "1.5");
        assert_eq!(js_number_string(1e21), "1e+21");
        assert_eq!(js_number_string(1e-7), "1e-7");
        assert_eq!(js_number_string(-0.0), "0");
        assert_eq!(js_number_string(100.0), "100");
    }
}
