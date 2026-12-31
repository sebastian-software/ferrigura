//! From the document to what is drawn: boxes of rows (`docs/diagrams/json.md`,
//! `docs/diagrams/yaml.md`).
//!
//! A box is an object or an array, and a row is a key or an index with its value. A nested value
//! that is not empty is a summary in its row, which leads to the value's own box. An array whose
//! items are all objects or arrays that are not empty has no box: its row leads to one box for each
//! item. What is folded, and everything under it, is left out.
//!
//! An alias of YAML is a row as well. One that stands for a scalar shows it, and one that stands for
//! a nested value refers to the boxes of that value.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::rc::Rc;

use ferrigura_model::json::{JsonAlias, JsonContent, JsonDiagram, JsonTarget, JsonValue, JsonView};

/// The most characters of a name that the header of an item repeats. Every item of an array repeats
/// it, so a name without a bound would grow the drawing with the product of both.
const ITEM_NAME_LENGTH: usize = 120;

/// What the value of a row is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A string.
    String,
    /// A number.
    Number,
    /// `true` or `false`.
    Boolean,
    /// `null`.
    Null,
    /// `{ }`, `[ ]`, how much a nested value holds, or the name of an alias that stands for one.
    Summary,
}

/// One row of a box.
#[derive(Debug)]
pub(super) struct Row<'a> {
    /// The key or the index. A document that is a scalar has neither.
    pub key: Option<Cow<'a, str>>,
    /// Whether the key is the index of an array's item.
    pub index: bool,
    /// The value as drawn. Only a literal block has line breaks.
    pub text: Cow<'a, str>,
    /// A string that can be a color, for the swatch.
    pub swatch: Option<&'a str>,
    /// What the value is drawn as.
    pub kind: Kind,
    /// The value, for its classes and styles.
    pub value: &'a JsonValue,
    /// The boxes that the row leads to, in order.
    pub children: Vec<usize>,
    /// The boxes that the alias in the row refers to, in order. All aliases of a value share them.
    pub refers_to: Option<Rc<[usize]>>,
    /// Whether the value would have boxes and none of them is drawn.
    pub folded: bool,
}

impl Row<'_> {
    /// Whether the row shows the classes and styles of its value: a value with a box of its own
    /// shows them there.
    pub fn is_styled(&self) -> bool {
        self.key.is_some()
            && (self.folded || !is_nested(self.value) || items_to_fan(self.value).is_some())
    }

    /// The number of the nested value that the row stands for as an alias.
    pub fn target(&self) -> Option<usize> {
        match &self.value.content {
            JsonContent::Alias(JsonAlias {
                target: JsonTarget::Value(number),
                ..
            }) => Some(*number),
            _ => None,
        }
    }
}

/// A box: an object, an array, or the document.
#[derive(Debug)]
pub(super) struct JsonBox<'a> {
    /// The header. The document's box has the title of the diagram, or none.
    pub header: Option<Cow<'a, str>>,
    /// How deep the box is nested; the document's is 0.
    pub depth: usize,
    /// The value, for its classes and styles.
    pub value: &'a JsonValue,
    /// The rows, in document order.
    pub rows: Vec<Row<'a>>,
    /// What an array's item holds that is folded by its own statement. Such a box is drawn as its
    /// header alone.
    pub folded: Option<String>,
}

/// A box that is still to be added.
struct Pending<'a> {
    value: &'a JsonValue,
    depth: usize,
    /// How the items of the value are headed: its key, its index in an array, or `$`.
    name: Cow<'a, str>,
    header: Option<Cow<'a, str>>,
    /// Whether the value is under `view: expanded`, which the configured depth does not fold.
    open: bool,
    folded: bool,
    /// The row that leads here.
    from: Option<(usize, usize)>,
}

/// The boxes of the diagram in document order, each before the boxes that its rows lead to.
/// `collapse_depth` is the deepest box that is drawn unless a statement opens it.
pub(super) fn of(diagram: &JsonDiagram, collapse_depth: Option<i64>) -> Vec<JsonBox<'_>> {
    let deepest = collapse_depth.map_or(usize::MAX, |depth| usize::try_from(depth).unwrap_or(0));
    let mut boxes: Vec<JsonBox<'_>> = Vec::new();
    // The next box is the last one.
    let mut pending = vec![Pending {
        value: &diagram.root,
        depth: 0,
        name: Cow::Borrowed("$"),
        header: (!diagram.title.is_empty()).then(|| drawn(&diagram.title)),
        open: diagram.root.view == Some(JsonView::Expanded),
        folded: false,
        from: None,
    }];
    while let Some(next) = pending.pop() {
        let id = boxes.len();
        if let Some((parent, row)) = next.from {
            boxes[parent].rows[row].children.push(id);
        }
        let first = pending.len();
        let rows = if next.folded {
            Vec::new()
        } else {
            rows(&next, id, deepest, &mut pending)
        };
        // The first box that a row leads to is the next one.
        pending[first..].reverse();
        boxes.push(JsonBox {
            header: next.header,
            depth: next.depth,
            value: next.value,
            rows,
            folded: next.folded.then(|| summary(&next.value.content)),
        });
    }
    refer(diagram, &mut boxes);
    boxes
}

/// Finds the boxes that the aliases refer to. A value that is folded has none.
fn refer(diagram: &JsonDiagram, boxes: &mut [JsonBox<'_>]) {
    let targets: BTreeSet<usize> = boxes
        .iter()
        .flat_map(|of| of.rows.iter().filter_map(Row::target))
        .collect();
    if targets.is_empty() {
        return;
    }
    let mut values: HashMap<*const JsonValue, usize> = HashMap::new();
    // The values in source order: the next one is the last one.
    let mut pending = vec![&diagram.root];
    let mut number = 0;
    while let Some(value) = pending.pop() {
        if targets.contains(&number) {
            values.insert(value, number);
        }
        number += 1;
        match &value.content {
            JsonContent::Array(items) => pending.extend(items.iter().rev()),
            JsonContent::Object(members) => {
                pending.extend(members.iter().rev().map(|member| &member.value));
            }
            _ => {}
        }
    }
    let number = |value: &JsonValue| values.get(&std::ptr::from_ref(value)).copied();
    let mut found: HashMap<usize, Rc<[usize]>> = number(&diagram.root)
        .map(|number| (number, Rc::from([0])))
        .into_iter()
        .collect();
    for of in &*boxes {
        for row in &of.rows {
            // An item of an array without a box is no row of its own.
            for &child in &row.children {
                if let Some(number) = number(boxes[child].value) {
                    found.insert(number, Rc::from([child]));
                }
            }
            if let Some(number) = number(row.value).filter(|_| !row.children.is_empty()) {
                found.insert(number, Rc::from(row.children.as_slice()));
            }
        }
    }
    for row in boxes.iter_mut().flat_map(|of| &mut of.rows) {
        row.refers_to = row.target().and_then(|target| found.get(&target).cloned());
    }
}

/// The rows of a box. The boxes that they lead to are added to `pending`, in row order.
fn rows<'a>(
    of: &Pending<'a>,
    id: usize,
    deepest: usize,
    pending: &mut Vec<Pending<'a>>,
) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    match &of.value.content {
        JsonContent::Object(members) if !members.is_empty() => {
            for member in members {
                let key = drawn(&member.key);
                let mut row = row(&member.value, Some(key), false);
                lead(of, (id, rows.len()), deepest, &mut row, pending);
                rows.push(row);
            }
        }
        JsonContent::Array(items) if !items.is_empty() => {
            for (index, item) in items.iter().enumerate() {
                let mut row = row(item, Some(Cow::Owned(index.to_string())), true);
                lead(of, (id, index), deepest, &mut row, pending);
                rows.push(row);
            }
        }
        _ => rows.push(row(of.value, None, false)),
    }
    rows
}

/// Adds the boxes that the row at `from` leads to, or marks it folded when none is drawn.
fn lead<'a>(
    of: &Pending<'a>,
    from: (usize, usize),
    deepest: usize,
    row: &mut Row<'a>,
    pending: &mut Vec<Pending<'a>>,
) {
    let from = Some(from);
    let value = row.value;
    if !is_nested(value) {
        return;
    }
    let name = row.key.clone().unwrap_or_default();
    let depth = of.depth + 1;
    let collapsed = value.view == Some(JsonView::Collapsed);
    let open = of.open || value.view == Some(JsonView::Expanded);
    let Some(items) = items_to_fan(value) else {
        if collapsed || (depth > deepest && !open) {
            row.folded = true;
            return;
        }
        let header = if row.index {
            Cow::Owned(item_header(
                &of.name,
                row.key.as_deref().unwrap_or_default(),
            ))
        } else {
            name.clone()
        };
        pending.push(Pending {
            value,
            depth,
            name,
            header: Some(header),
            open,
            folded: false,
            from,
        });
        return;
    };
    let first = pending.len();
    for (index, item) in items.iter().enumerate() {
        let open = open || item.view == Some(JsonView::Expanded);
        if collapsed || (depth > deepest && !open) {
            continue;
        }
        let index = index.to_string();
        pending.push(Pending {
            value: item,
            depth,
            header: Some(Cow::Owned(item_header(&name, &index))),
            name: Cow::Owned(index),
            open,
            folded: item.view == Some(JsonView::Collapsed),
            from,
        });
    }
    row.folded = pending.len() == first;
}

fn row<'a>(value: &'a JsonValue, key: Option<Cow<'a, str>>, index: bool) -> Row<'a> {
    let (text, kind) = shown(&value.content);
    let content = match &value.content {
        JsonContent::Alias(JsonAlias {
            target: JsonTarget::Content(content),
            ..
        }) => content,
        content => content,
    };
    Row {
        key,
        index,
        text,
        swatch: match content {
            JsonContent::String(text) => Some(text),
            _ => None,
        },
        kind,
        value,
        children: Vec::new(),
        refers_to: None,
        folded: false,
    }
}

/// What a row shows of a value.
fn shown(content: &JsonContent) -> (Cow<'_, str>, Kind) {
    match content {
        JsonContent::String(text) => (drawn(text), Kind::String),
        JsonContent::Literal(text) => {
            let text = text.strip_suffix('\n').unwrap_or(text);
            let lines: Vec<Cow<'_, str>> = text.split('\n').map(drawn).collect();
            (Cow::Owned(lines.join("\n")), Kind::String)
        }
        JsonContent::Number(text) => (Cow::Borrowed(text.as_str()), Kind::Number),
        JsonContent::Boolean(flag) => (
            Cow::Borrowed(if *flag { "true" } else { "false" }),
            Kind::Boolean,
        ),
        JsonContent::Null => (Cow::Borrowed("null"), Kind::Null),
        JsonContent::Array(_) | JsonContent::Object(_) => {
            (Cow::Owned(summary(content)), Kind::Summary)
        }
        JsonContent::Alias(JsonAlias { name, target }) => {
            let name = drawn(name);
            let JsonTarget::Content(content) = target else {
                return (Cow::Owned(format!("*{name}")), Kind::Summary);
            };
            let (text, kind) = shown(content);
            let blank = if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                " "
            };
            (Cow::Owned(format!("{text}{blank}(*{name})")), kind)
        }
    }
}

/// How much an object or an array holds: `{2 keys}`, `[1 item]`, or `{ }` and `[ ]` for nothing.
fn summary(content: &JsonContent) -> String {
    let (open, close, one) = match content {
        JsonContent::Array(_) => ('[', ']', "item"),
        _ => ('{', '}', "key"),
    };
    let count = content.entry_count().unwrap_or_default();
    match count {
        0 => format!("{open} {close}"),
        1 => format!("{open}1 {one}{close}"),
        _ => format!("{open}{count} {one}s{close}"),
    }
}

/// The header of the item `index` of the array with the name `name`.
fn item_header(name: &str, index: &str) -> String {
    match name.char_indices().nth(ITEM_NAME_LENGTH) {
        Some((end, _)) => format!("{}…[{index}]", &name[..end]),
        None => format!("{name}[{index}]"),
    }
}

/// Whether the value is an object or an array that is not empty.
fn is_nested(value: &JsonValue) -> bool {
    value.content.entry_count().is_some_and(|count| count > 0)
}

/// The items of an array that has no box because each of them has one.
fn items_to_fan(value: &JsonValue) -> Option<&[JsonValue]> {
    match &value.content {
        JsonContent::Array(items) if !items.is_empty() && items.iter().all(is_nested) => {
            Some(items)
        }
        _ => None,
    }
}

/// A text as drawn: a character that a line of text cannot hold is written as its JSON escape.
fn drawn(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| c.is_ascii_control()) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}
