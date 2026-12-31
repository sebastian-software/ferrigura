//! The document of a YAML diagram, which shows what stands in the text: the reader of the parent
//! module keeps the spelling of the numbers, the block scalars, the aliases and every one of a
//! repeated key, and refuses tags and `?` keys, as Mermaid 13 does. Its errors are at the place
//! where the author has to change something: an open quote or bracket is reported where it opens.

use std::collections::HashMap;
use std::ops::Range;

use ferrigura_model::json::{JsonAlias, JsonContent, JsonMember, JsonTarget, JsonValue};

use super::{
    CollectionId, Context, EXPANSION_LIMIT, ExpandBudget, Mark, Mode, Node, Res, SPACE, Span,
    State, YamlError, is_eol, js_number_string, unit,
};
use crate::json::warn_of_repeated_keys;

pub(super) const NO_TAGS: &str = "tags (`!`) are not supported";
pub(super) const NO_COMPLEX_KEYS: &str = "complex (`?`) mapping keys are not supported";

/// How the errors of the reader for an open quote or bracket start.
const UNEXPECTED_END: &str = "unexpected end of the ";

/// A value of which the document keeps how it is written.
pub(super) enum Written {
    /// A number.
    Number(String),
    /// The text of a `|` block.
    Literal(String),
    Alias(Alias),
}

/// `*name`, with the node of the anchor.
pub(super) struct Alias {
    name: String,
    node: Node,
    span: Span,
}

/// Reads the one document that `text` holds, which has no document markers and no directives. What
/// has no effect in it is added to `warnings`.
pub(crate) fn document(text: &str, warnings: &mut Vec<String>) -> Result<JsonValue, YamlError> {
    let mut state = super::open(text, Mode::Document)?;
    state.skip_separation_space(true);
    state.compose_node(state.line_indent - 1, Context::BlockOut, false, true)?;
    state.skip_separation_space(true);
    if state.ch() != 0 {
        return Err(state.misplaced("unexpected text after the value"));
    }
    let root = state.result;
    Builder {
        budget: ExpandBudget::new(state.input_bytes),
        state,
        numbers: HashMap::new(),
        next: 0,
        warnings,
    }
    .value(root)
}

impl State {
    pub(super) fn write(&mut self, written: Written) -> Node {
        self.written.push(written);
        Node::Written(self.written.len() - 1)
    }

    pub(super) fn write_alias(&mut self, name: String, node: Node, mark: Mark) -> Res<Node> {
        let span = mark.span();
        if self.anchor.is_some() {
            return Err(anchor_of_alias(span));
        }
        Ok(self.write(Written::Alias(Alias { name, node, span })))
    }

    /// Gives the anchor `name` to the node that was just read, which starts at `start`. The anchor
    /// is on a line before it, and so it was given to the mapping `stand_in` first, which could have
    /// started there. The aliases in the node have that mapping.
    pub(super) fn give_anchor_to_node(
        &mut self,
        name: &str,
        stand_in: usize,
        start: Mark,
    ) -> Res<()> {
        if self.anchor.is_some() {
            return Err(error_at(start, "duplication of an anchor property"));
        }
        match self.result {
            Node::Written(id) if let Written::Alias(alias) = &self.written[id] => {
                Err(anchor_of_alias(alias.span))
            }
            node @ (Node::Sequence(_) | Node::Mapping(_)) => {
                // An entry of the node can have taken the name since.
                let holder = self.anchor_map.get(name);
                if matches!(holder, Some(Node::Mapping(id)) if *id == stand_in) {
                    self.store_anchor(name, node);
                }
                self.stand_ins.push((stand_in, node));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The node that an alias refers to, for a mapping that only stood in for it.
    fn settled(&self, node: Node) -> Node {
        let Node::Mapping(id) = node else {
            return node;
        };
        let found = self.stand_ins.binary_search_by_key(&id, |(id, _)| *id);
        found.map_or(node, |at| self.stand_ins[at].1)
    }

    /// The error for the alias at `mark`, whose name no anchor has.
    pub(super) fn no_anchor(&self, name: &str, mark: Mark) -> YamlError {
        if self.mode == Mode::Document {
            error_at(
                mark,
                format!("no value before this alias has the anchor `&{name}`"),
            )
        } else {
            self.error(&format!("unidentified alias \"{name}\""))
        }
    }

    /// The text of a key: that of a string or of the scalar that an alias stands for, and otherwise
    /// what stands at `place`.
    pub(super) fn key_as_written(&mut self, key: Node, place: Range<usize>) -> Res<Node> {
        let text = match key {
            _ if self.mode != Mode::Document => return Ok(key),
            Node::String(_) => return Ok(key),
            Node::Written(id) if let Written::Alias(alias) = &self.written[id] => self
                .scalar_text(alias.node)
                .unwrap_or_else(|| format!("*{}", alias.name)),
            _ => match self.text(&self.input[place]).trim_end() {
                "" => "null".to_owned(),
                text => text.to_owned(),
            },
        };
        self.remaining_key_bytes = self
            .remaining_key_bytes
            .checked_sub(text.len())
            .ok_or_else(|| self.error(EXPANSION_LIMIT))?;
        Ok(self.intern_string(text))
    }

    /// The text of a scalar; `None` for a collection.
    fn scalar_text(&self, node: Node) -> Option<String> {
        Some(match node {
            Node::Null => "null".to_owned(),
            Node::Bool(flag) => flag.to_string(),
            Node::Number(number) => js_number_string(number),
            Node::String(id) => self.strings[id].clone(),
            Node::Written(id) => match &self.written[id] {
                Written::Number(text) | Written::Literal(text) => text.clone(),
                Written::Alias(_) => return None,
            },
            Node::Sequence(_) | Node::Mapping(_) => return None,
        })
    }

    /// An error if what stands here, which the reader took for no value, cannot start one.
    pub(super) fn check_value_start(&self, context: Context) -> Res<()> {
        let in_flow = context == Context::FlowIn;
        let first = u8::try_from(self.ch()).unwrap_or_default();
        Err(match first {
            b'?' => self.misplaced(NO_COMPLEX_KEYS),
            b'-' => self.misplaced("a list item cannot start here"),
            b'@' | b'`' | b'%' => self.no_start(first),
            b',' | b']' | b'}' if !in_flow => self.no_start(first),
            b'|' | b'>' if in_flow => self.no_start(first),
            _ => return Ok(()),
        })
    }

    fn no_start(&self, first: u8) -> YamlError {
        self.error(&format!(
            "a value cannot start with {}: put it in quotes",
            quoted(first)
        ))
    }

    /// An error for text that cannot stand here. When the line is indented with a tab, that is the
    /// reason.
    fn misplaced(&self, message: &str) -> YamlError {
        let is_indentation = |tab: &usize| {
            self.input[self.line_start..*tab]
                .iter()
                .all(|&c| c == SPACE)
        };
        match self.first_tab_in_line.filter(is_indentation) {
            Some(position) => error_at(
                Mark {
                    position,
                    ..self.mark()
                },
                "tab characters must not be used in indentation",
            ),
            None => self.error(message),
        }
    }

    /// The error of a quoted scalar that opened at `opener`.
    pub(super) fn unclosed(&self, error: YamlError, opener: Mark) -> YamlError {
        if self.mode != Mode::Document || !error.message.starts_with(UNEXPECTED_END) {
            return error;
        }
        let quote = quoted(self.at(opener.position).to_le_bytes()[0]);
        error_at(opener, format!("this {quote} is never closed"))
    }

    /// The error of a flow collection that opened at `opener`. When a line before the error is not
    /// indented by `indent`, it goes on with what is around the collection, whose bracket is what is
    /// missing.
    pub(super) fn unclosed_flow(
        &self,
        error: YamlError,
        opener: Mark,
        indent: isize,
        context: Context,
    ) -> YamlError {
        // The outermost collection decides.
        if self.mode != Mode::Document || context == Context::FlowIn {
            return error;
        }
        if !error.message.starts_with(UNEXPECTED_END) && !self.leaves(opener, indent) {
            return error;
        }
        let (open, close) = if self.at(opener.position) == unit(b'[') {
            (b'[', b']')
        } else {
            (b'{', b'}')
        };
        error_at(
            opener,
            format!(
                "this {} is never closed with {}",
                quoted(open),
                quoted(close)
            ),
        )
    }

    /// Whether a line from `opener` to here holds something at less than `indent`, besides a closing
    /// bracket or a comment.
    fn leaves(&self, opener: Mark, indent: isize) -> bool {
        let end = (self.position + 1).min(self.length);
        let read = &self.input[opener.position..end];
        read.split(|&c| is_eol(c)).skip(1).any(|line| {
            let text = line.iter().position(|&c| c != SPACE);
            text.is_some_and(|at| {
                let closes = b"]}#".map(unit).contains(&line[at]);
                !closes && at.cast_signed() < indent
            })
        })
    }
}

fn quoted(c: u8) -> String {
    let fence = if c == b'`' { "\"" } else { "`" };
    format!("{fence}{}{fence}", char::from(c))
}

fn error_at(mark: Mark, message: impl Into<String>) -> YamlError {
    error_in(mark.span(), message)
}

fn error_in((line, column): Span, message: impl Into<String>) -> YamlError {
    YamlError {
        line,
        column,
        message: message.into(),
    }
}

fn anchor_of_alias(alias: Span) -> YamlError {
    error_in(alias, "an alias cannot have an anchor of its own")
}

/// Makes the values of the diagram from the nodes.
struct Builder<'a> {
    state: State,
    /// What the copies of scalars may take, so that aliases cannot make a document of any size.
    budget: ExpandBudget,
    /// The numbers of the objects and arrays that have a place in the document.
    numbers: HashMap<CollectionId, usize>,
    /// The number of the next value.
    next: usize,
    warnings: &'a mut Vec<String>,
}

impl Builder<'_> {
    fn value(&mut self, node: Node) -> Res<JsonValue> {
        let number = self.next;
        self.next += 1;
        let content = match node {
            Node::Sequence(id) => {
                self.numbers.insert(CollectionId::Sequence(id), number);
                let mut items = Vec::new();
                // An item is copied out of the list, which another one can refer to.
                for at in 0..self.state.sequences[id].len() {
                    let (item, _) = self.state.sequences[id][at];
                    items.push(self.value(item)?);
                }
                JsonContent::Array(items)
            }
            Node::Mapping(id) => {
                self.numbers.insert(CollectionId::Mapping(id), number);
                let mut members = Vec::new();
                for at in 0..self.state.mappings[id].len() {
                    let entry = self.state.mappings[id][at];
                    let key = self.text(entry.key, entry.key_span)?;
                    let value = self.value(entry.value)?;
                    members.push(JsonMember { key, value });
                }
                warn_of_repeated_keys(&members, self.warnings);
                JsonContent::Object(members)
            }
            Node::Written(id) if let Written::Alias(alias) = &self.state.written[id] => {
                let (name, node, span) = (alias.name.clone(), alias.node, alias.span);
                let target = self.target(node, span)?;
                JsonContent::Alias(JsonAlias { name, target })
            }
            scalar => self.scalar(scalar, (1, 0))?,
        };
        Ok(JsonValue::from(content))
    }

    /// What an alias stands for.
    fn target(&mut self, node: Node, span: Span) -> Res<JsonTarget> {
        let (id, empty) = match self.state.settled(node) {
            Node::Sequence(id) => {
                let empty = self.state.sequences[id].is_empty();
                (
                    CollectionId::Sequence(id),
                    empty.then(|| JsonContent::Array(Vec::new())),
                )
            }
            Node::Mapping(id) => {
                let empty = self.state.mappings[id].is_empty();
                (
                    CollectionId::Mapping(id),
                    empty.then(|| JsonContent::Object(Vec::new())),
                )
            }
            scalar => {
                let content = self.scalar(scalar, span)?;
                return Ok(JsonTarget::Content(Box::new(content)));
            }
        };
        Ok(match empty {
            Some(content) => JsonTarget::Content(Box::new(content)),
            None => self
                .numbers
                .get(&id)
                .map_or(JsonTarget::Key, |&number| JsonTarget::Value(number)),
        })
    }

    fn scalar(&mut self, node: Node, span: Span) -> Res<JsonContent> {
        Ok(match node {
            Node::Bool(flag) => JsonContent::Boolean(flag),
            Node::String(id) => JsonContent::String(self.text(id, span)?),
            Node::Written(id) => {
                let (text, content): (_, fn(String) -> JsonContent) = match &self.state.written[id]
                {
                    Written::Number(text) => (text, JsonContent::Number),
                    Written::Literal(text) => (text, JsonContent::Literal),
                    Written::Alias(alias) => (&alias.name, JsonContent::String),
                };
                charge(&mut self.budget, text, span)?;
                content(text.clone())
            }
            _ => JsonContent::Null,
        })
    }

    fn text(&mut self, id: usize, span: Span) -> Res<String> {
        let text = &self.state.strings[id];
        charge(&mut self.budget, text, span)?;
        Ok(text.clone())
    }
}

fn charge(budget: &mut ExpandBudget, text: &str, span: Span) -> Res<()> {
    let charged = budget.take_bytes(text.len());
    charged.map_err(|message| error_in(span, message))
}
