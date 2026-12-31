//! The flowchart scanner: the rules of `flow.jison`, with its start conditions, in the grammar's
//! order. The first rule that matches wins, as in Jison; keyword literals match only at a word
//! boundary. See `docs/diagrams/flowchart.md#parsing`.
//!
//! The scanner runs over the whole prepared text before parsing. The grammar's actions never
//! change the lexer's state, so the token sequence does not depend on the parser, except for the
//! first `graph` keyword, which the scanner decides itself.
//!
//! The header words and the keyword literals of the INITIAL state are the [`Dialect`] of the
//! flowchart, [`FLOWCHART`].

use std::borrow::Cow;

use crate::embed::{self, Host, Unclosed, block_at, opener_at};
use crate::scan::{StateStack, delimited_form_len, line_len, literal_len, space_len, word_len};
use crate::text::{is_js_space, is_line_term};

use super::unicode::is_unicode_text;

/// The start conditions of the flowchart lexer (the states of `flow.jison`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Initial,
    Quoted,
    MdString,
    AccTitle,
    AccDescr,
    AccDescrMulti,
    Dir,
    Text,
    EllipseText,
    TrapText,
    EdgeText,
    ThickEdgeText,
    DottedEdgeText,
    Click,
    CallbackName,
    CallbackArgs,
    ShapeData,
    ShapeDataStr,
}

/// The token kinds of the flowchart grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Eof,
    Newline,
    Space,
    Semi,
    /// A whole `mermaid <id> { … }` block, which is not in `flow.jison`.
    Block,
    Graph,
    NoDir,
    Dir,
    Subgraph,
    End,
    LinkTarget,
    Style,
    LinkStyle,
    ClassDef,
    Class,
    Default,
    Interpolate,
    Href,
    Click,
    CallbackName,
    CallbackArgs,
    DirectionTb,
    DirectionBt,
    DirectionRl,
    DirectionLr,
    DirectionTd,
    AccTitle,
    AccTitleValue,
    AccDescr,
    AccDescrValue,
    AccDescrMultiValue,
    ShapeData,
    Link,
    StartLink,
    LinkId,
    EdgeText,
    Str,
    MdStr,
    Text,
    Num,
    NodeString,
    Minus,
    Brkt,
    Down,
    Up,
    Mult,
    Colon,
    StyleSeparator,
    Amp,
    Comma,
    UnicodeText,
    Pipe,
    Ps,
    Pe,
    Sqs,
    Sqe,
    DoubleCircleStart,
    DoubleCircleEnd,
    StadiumStart,
    StadiumEnd,
    SubroutineStart,
    SubroutineEnd,
    CylinderStart,
    CylinderEnd,
    DiamondStart,
    DiamondStop,
    TagStart,
    TagEnd,
    TrapStart,
    TrapEnd,
    InvTrapStart,
    InvTrapEnd,
    EllipseStart,
    EllipseEnd,
    VertexWithPropsStart,
}

/// What a keyword takes after itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trailing {
    /// Nothing: the keyword is the token.
    Nothing,
    /// `\s*`: line breaks included.
    Spaces,
}

/// One keyword literal of the INITIAL state, with its token and what it takes after itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Keyword {
    pub word: &'static str,
    pub kind: Kind,
    pub trailing: Trailing,
}

/// The header words and the keyword literals of a lexer that follows the rules of `flow.jison`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dialect {
    /// The words that open the header (`graph` and the others), each followed by a direction.
    pub graph_words: &'static [&'static str],
    /// The keyword literals of the INITIAL state, in the order of the grammar's rules. `href` is
    /// not here: it takes one blank after it.
    pub keywords: &'static [Keyword],
}

/// The flowchart's values: `flow.jison`.
pub(crate) const FLOWCHART: Dialect = Dialect {
    graph_words: &["flowchart-elk", "swimlane-beta", "graph", "flowchart"],
    keywords: &[
        Keyword {
            word: "style",
            kind: Kind::Style,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "default",
            kind: Kind::Default,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "linkStyle",
            kind: Kind::LinkStyle,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "interpolate",
            kind: Kind::Interpolate,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "classDef",
            kind: Kind::ClassDef,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "class",
            kind: Kind::Class,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "subgraph",
            kind: Kind::Subgraph,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "_self",
            kind: Kind::LinkTarget,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "_blank",
            kind: Kind::LinkTarget,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "_parent",
            kind: Kind::LinkTarget,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "_top",
            kind: Kind::LinkTarget,
            trailing: Trailing::Nothing,
        },
        Keyword {
            word: "end",
            kind: Kind::End,
            trailing: Trailing::Spaces,
        },
    ],
};

/// One token: its kind, its value as the lexer's `yytext` would give it, and its byte offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token<'a> {
    pub kind: Kind,
    pub value: Cow<'a, str>,
    pub start: usize,
}

/// Why the text could not be read on at byte `offset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LexError {
    pub offset: usize,
    /// The block whose closing `}` is missing. Without one, no rule matches.
    pub unclosed: Option<Unclosed>,
}

impl LexError {
    fn unrecognized(offset: usize) -> Self {
        Self {
            offset,
            unclosed: None,
        }
    }

    pub(crate) fn message(&self) -> String {
        match &self.unclosed {
            Some(block) => block.message(),
            None => String::from("unrecognized text"),
        }
    }
}

/// What a matching rule produced: how far it reads, and the token it gives, if any.
struct Hit<'a> {
    len: usize,
    kind: Option<Kind>,
    /// The value, when it is not the text that the rule read.
    value: Option<Cow<'a, str>>,
}

fn hit<'a>(len: usize, kind: Kind) -> Option<Hit<'a>> {
    Some(Hit {
        len,
        kind: Some(kind),
        value: None,
    })
}

fn silent<'a>(len: usize) -> Option<Hit<'a>> {
    Some(Hit {
        len,
        kind: None,
        value: None,
    })
}

/// The scanner as [`split`](crate::embed::split) uses it.
pub(crate) struct Along {
    pos: usize,
    states: StateStack<State>,
    first_graph: bool,
    /// The opener that the last call returned.
    opener: Option<usize>,
    /// Whether it stopped at a text that no rule takes.
    failed: bool,
}

impl Along {
    pub(crate) fn new() -> Self {
        Self {
            pos: 0,
            states: StateStack::new(State::Initial),
            first_graph: true,
            opener: None,
            failed: false,
        }
    }
}

impl embed::Along for Along {
    fn next_opener(&mut self, text: &str) -> Option<usize> {
        let mut lexer = Lexer {
            pos: self.pos,
            states: std::mem::replace(&mut self.states, StateStack::new(State::Initial)),
            first_graph: self.first_graph,
            blanks_end: 0,
            dots_end: 0,
            index: Index::new(text, self.pos),
            dialect: &FLOWCHART,
        };
        let found = loop {
            let start = lexer.pos;
            if self.opener != Some(start)
                && lexer.takes_block()
                && opener_at(text, start, Host::Flowchart).is_some()
            {
                self.opener = Some(start);
                break self.opener;
            }
            let (depth, state) = (lexer.states.depth(), lexer.states.top());
            let first_graph = lexer.first_graph;
            if lexer.token(text).is_err() {
                // The parser finds the error again and reports it.
                self.failed = true;
                break None;
            }
            if lexer.pos == text.len() {
                lexer.pos = start;
                lexer.states.undo_rule(depth, state);
                lexer.first_graph = first_graph;
                break None;
            }
        };
        self.pos = lexer.pos;
        self.states = lexer.states;
        self.first_graph = lexer.first_graph;
        found
    }

    fn goes_on_after(&self, line: &str) -> bool {
        if self.failed {
            return false;
        }
        match self.states.top() {
            State::AccDescrMulti => line.contains('}'),
            State::ShapeData => line.contains(['}', '^', '"']),
            State::ShapeDataStr | State::Quoted => line.contains('"'),
            State::CallbackName => line.contains('('),
            State::CallbackArgs => line.contains(')'),
            State::MdString => line.contains(['`', '"']),
            _ => true,
        }
    }
}

/// Tokenizes the prepared text with the rules of `dialect`. The last token is always [`Kind::Eof`].
pub(crate) fn tokenize<'a>(
    text: &'a str,
    dialect: &'static Dialect,
) -> Result<Vec<Token<'a>>, LexError> {
    let mut tokens = Vec::new();
    let mut lexer = Lexer {
        pos: 0,
        states: StateStack::new(State::Initial),
        first_graph: true,
        blanks_end: 0,
        dots_end: 0,
        index: Index::new(text, 0),
        dialect,
    };
    while lexer.pos < text.len() {
        tokens.extend(lexer.token(text)?);
    }
    // Jison reads the end of the input with every rule of the state it is in. The rules that
    // match the empty text give one more token there: the value of an open accessibility line,
    // an open callback, or an open click. The other states give nothing.
    let end = text.len();
    let state = lexer.states.top();
    if matches!(
        state,
        State::AccTitle
            | State::AccDescr
            | State::AccDescrMulti
            | State::CallbackName
            | State::CallbackArgs
            | State::Click
    ) && let Some(hit) = lexer.rule("", state)
        && let Some(kind) = hit.kind
    {
        tokens.push(Token {
            kind,
            value: Cow::Borrowed(""),
            start: end,
        });
    }
    tokens.push(Token {
        kind: Kind::Eof,
        value: Cow::Borrowed(""),
        start: text.len(),
    });
    Ok(tokens)
}

/// The kinds of the values that a rule may give empty: the accessibility lines' values.
fn is_value_kind(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::AccTitleValue | Kind::AccDescrValue | Kind::AccDescrMultiValue
    )
}

/// The words of the `.*direction\s+WORD` rules, in the order the rules are written.
const DIRECTION_WORDS: [&str; 5] = ["TB", "BT", "RL", "LR", "TD"];

/// Positions the look-ahead rules need, found once per text, so that each token costs a binary
/// search instead of a scan of the rest of the line.
struct Index {
    /// The length of the text.
    len: usize,
    /// Blanks, quotes, brackets and `|`: a run of a link id stops at one of these. Empty in a text
    /// without an `@`, which has no link id.
    breaks: Vec<usize>,
    /// Line terminators: the `.` of the direction rules cannot cross one. Empty in a text without
    /// a direction statement.
    line_breaks: Vec<usize>,
    /// Every `@`.
    ats: Vec<usize>,
    /// For each direction word, the `direction` occurrences that a `\s+WORD` follows, as the start
    /// of `direction` and the end of the word.
    directions: [Vec<(usize, usize)>; DIRECTION_WORDS.len()],
    /// The start of the last of all `directions`: no direction rule matches after it.
    last_direction: Option<usize>,
}

impl Index {
    /// The positions in `text` from `start` on.
    fn new(text: &str, start: usize) -> Self {
        let unread = &text[start..];
        let positions = |matches: fn(char) -> bool| {
            unread
                .char_indices()
                .filter(|&(_, c)| matches(c))
                .map(|(index, _)| start + index)
                .collect::<Vec<_>>()
        };
        let ats: Vec<usize> = unread
            .match_indices('@')
            .map(|(index, _)| start + index)
            .collect();
        let breaks = if ats.is_empty() {
            Vec::new()
        } else {
            positions(|c| {
                is_js_space(c) || matches!(c, '"' | '[' | ']' | '(' | ')' | '{' | '}' | '|')
            })
        };
        let mut directions: [Vec<(usize, usize)>; DIRECTION_WORDS.len()] = Default::default();
        let mut last_direction = None;
        for (index, _) in unread.match_indices("direction") {
            let start = start + index;
            let after = start + "direction".len();
            let spaces = space_len(&text[after..]);
            if spaces == 0 {
                continue;
            }
            let word_start = after + spaces;
            for (word, occurrences) in DIRECTION_WORDS.iter().zip(directions.iter_mut()) {
                if text[word_start..].starts_with(word) {
                    occurrences.push((start, word_start + word.len()));
                    last_direction = Some(start);
                }
            }
        }
        let line_breaks = if last_direction.is_some() {
            positions(is_line_term)
        } else {
            Vec::new()
        };
        Self {
            len: text.len(),
            breaks,
            line_breaks,
            ats,
            directions,
            last_direction,
        }
    }
}

struct Lexer {
    pos: usize,
    states: StateStack<State>,
    /// Whether the next graph keyword is the first one, which starts the header (`firstGraph`).
    first_graph: bool,
    /// The end of the last run of blanks that [`Lexer::blanks`] found.
    blanks_end: usize,
    /// The end of the last run of dots that [`Lexer::dots`] found.
    dots_end: usize,
    index: Index,
    dialect: &'static Dialect,
}

impl Lexer {
    /// The length of the blanks at the start of `rest`, which is the text from the current place.
    ///
    /// The rules of the links skip them, and in the states that read a blank as one character they
    /// are asked again at each of them. The end is kept, so that a run is read once.
    fn blanks(&mut self, rest: &str) -> usize {
        if self.pos >= self.blanks_end {
            self.blanks_end = self.pos + space_len(rest);
        }
        self.blanks_end - self.pos
    }

    /// The length of the dots at the start of `text`, which is the text from the place `at`.
    ///
    /// The rule for the end of a dotted link looks ahead to them from every blank and every dot
    /// before their end, so that end is kept too. The places it asks for never go back.
    fn dots(&mut self, at: usize, text: &str) -> usize {
        if at >= self.dots_end {
            self.dots_end = at + text.len() - text.trim_start_matches('.').len();
        }
        self.dots_end - at
    }

    /// `[xo<]?\-?\.+\-[xo>]?\s*`: the end of a dotted link, which starts at the place `at`.
    fn dotted_link_end_len(&mut self, at: usize, link: &str) -> Option<usize> {
        let mut p = head_len(link);
        if link[p..].starts_with("-.") {
            p += 1;
        }
        let dots = self.dots(at + p, &link[p..]);
        if dots == 0 || !link[p + dots..].starts_with('-') {
            return None;
        }
        let mut end = p + dots + 1;
        if link[end..].starts_with(['x', 'o', '>']) {
            end += 1;
        }
        Some(end + space_len(&link[end..]))
    }

    /// Whether a block can start here: nothing in one follows the rules of this grammar.
    fn takes_block(&self) -> bool {
        self.states.top() == State::Initial
    }

    /// Reads the next token of `text`. `None` for text that gives none.
    fn token<'a>(&mut self, text: &'a str) -> Result<Option<Token<'a>>, LexError> {
        let start = self.pos;
        if self.takes_block()
            && let Some(block) = block_at(text, start, Host::Flowchart)
        {
            let len = block.map_err(|unclosed| LexError {
                offset: start,
                unclosed: Some(unclosed),
            })?;
            self.pos += len;
            return Ok(Some(Token {
                kind: Kind::Block,
                value: Cow::Borrowed(&text[start..self.pos]),
                start,
            }));
        }
        let Some(hit) = self.rule(&text[start..], self.states.top()) else {
            return Err(LexError::unrecognized(start));
        };
        // A rule that matches the empty text gives an empty token only for the values of the
        // accessibility lines, which are `[^\n]*` and `[^}]*` in Jison and so can be empty.
        if hit.len == 0 && !hit.kind.is_some_and(is_value_kind) {
            return Err(LexError::unrecognized(start));
        }
        self.pos += hit.len;
        Ok(hit.kind.map(|kind| Token {
            kind,
            value: hit.value.unwrap_or(Cow::Borrowed(&text[start..self.pos])),
            start,
        }))
    }

    /// The first rule of the current state that matches at the start of `rest`, in the order of
    /// `flow.jison`. Every condition names its start condition, as the grammar does: a rule
    /// without one applies in `Initial` only, and a rule that the grammar gives to every state
    /// (`<*>`) has no condition.
    ///
    /// A group of rules that all start with one of a few characters is asked only for a text that
    /// starts with one of them.
    fn rule<'a>(&mut self, rest: &'a str, state: State) -> Option<Hit<'a>> {
        use State::*;

        let first = rest.as_bytes().first().copied();

        // accTitle\s*":"\s*  and  accDescr\s*":"\s*  (INITIAL), then the value up to the line end.
        if state == Initial
            && first == Some(b'a')
            && let Some(len) = delimited_form_len(rest, "accTitle", ':')
        {
            self.states.push(AccTitle);
            return hit(len, Kind::AccTitle);
        }
        if state == AccTitle {
            self.states.pop();
            return hit(line_len(rest), Kind::AccTitleValue);
        }
        if state == Initial
            && first == Some(b'a')
            && let Some(len) = delimited_form_len(rest, "accDescr", ':')
        {
            self.states.push(AccDescr);
            return hit(len, Kind::AccDescr);
        }
        if state == AccDescr {
            self.states.pop();
            return hit(line_len(rest), Kind::AccDescrValue);
        }
        // accDescr\s*"{"\s*  opens the block, which runs to its closing brace.
        if state == Initial
            && first == Some(b'a')
            && let Some(len) = delimited_form_len(rest, "accDescr", '{')
        {
            self.states.push(AccDescrMulti);
            return silent(len);
        }
        if state == AccDescrMulti {
            if rest.starts_with('}') {
                self.states.pop();
                return silent(1);
            }
            let len = rest.find('}').unwrap_or(rest.len());
            return hit(len, Kind::AccDescrMultiValue);
        }

        // Shape data: `@{` opens it; quoted strings in it keep their line breaks as <br/>.
        if state == Initial && rest.starts_with("@{") {
            self.states.push(ShapeData);
            return Some(Hit {
                len: 2,
                kind: Some(Kind::ShapeData),
                value: Some(Cow::Borrowed("")),
            });
        }
        if state == ShapeData && rest.starts_with('"') {
            self.states.push(ShapeDataStr);
            return hit(1, Kind::ShapeData);
        }
        if state == ShapeDataStr && rest.starts_with('"') {
            self.states.pop();
            return hit(1, Kind::ShapeData);
        }
        if state == ShapeDataStr {
            let len = rest.find('"').unwrap_or(rest.len());
            return Some(Hit {
                len,
                kind: Some(Kind::ShapeData),
                value: Some(Cow::Owned(line_breaks_to_br(&rest[..len]))),
            });
        }
        if state == ShapeData {
            let len = rest.find(['}', '^', '"']).unwrap_or(rest.len());
            if len > 0 {
                return hit(len, Kind::ShapeData);
            }
            if rest.starts_with('}') {
                self.states.pop();
                return silent(1);
            }
            return None;
        }

        // call\s+ opens the callback name; the name runs to `(`, the arguments to `)`.
        if state == Initial
            && let Some(word_end) = literal_len(rest, "call")
            && space_len(&rest[word_end..]) > 0
        {
            let spaces = space_len(&rest[word_end..]);
            self.states.push(CallbackName);
            return silent(word_end + spaces);
        }
        if state == CallbackName {
            if let Some(len) = callback_empty_args_len(rest) {
                self.states.pop();
                return silent(len);
            }
            if rest.starts_with('(') {
                self.states.pop();
                self.states.push(CallbackArgs);
                return silent(1);
            }
            let len = rest.find('(').unwrap_or(rest.len());
            return hit(len, Kind::CallbackName);
        }
        if state == CallbackArgs {
            if rest.starts_with(')') {
                self.states.pop();
                return silent(1);
            }
            let len = rest.find(')').unwrap_or(rest.len());
            return hit(len, Kind::CallbackArgs);
        }

        // Markdown strings: the text between backticks, closed by a backtick and a quote.
        if state == MdString {
            if rest.starts_with("`\"") {
                self.states.pop();
                return silent(2);
            }
            let len = rest.find(['`', '"']).unwrap_or(rest.len());
            if len > 0 {
                return hit(len, Kind::MdStr);
            }
            return None;
        }
        // A quote followed by a backtick opens a Markdown string, in every state.
        if rest.starts_with("\"`") {
            self.states.push(MdString);
            return silent(2);
        }
        // Plain strings: the text between quotes, which may not contain one.
        if state == Quoted {
            if rest.starts_with('"') {
                self.states.pop();
                return silent(1);
            }
            let len = rest.find('"').unwrap_or(rest.len());
            if len > 0 {
                return hit(len, Kind::Str);
            }
            return None;
        }
        if rest.starts_with('"') {
            self.states.push(Quoted);
            return silent(1);
        }

        // Keywords of the INITIAL state; each literal ends at a word boundary.
        if state == Initial
            && let Some(hit) = keyword(rest, self.dialect)
        {
            return Some(hit);
        }

        // `click` opens the click state; there, the id runs to the next blank, which ends it.
        if state == Initial
            && let Some(word_end) = literal_len(rest, "click")
            && space_len(&rest[word_end..]) > 0
        {
            let spaces = space_len(&rest[word_end..]);
            self.states.push(Click);
            return silent(word_end + spaces);
        }
        if state == Click {
            if let Some(c) = rest.chars().next().filter(|&c| is_js_space(c)) {
                self.states.pop();
                return silent(c.len_utf8());
            }
            let len = rest.find(is_js_space).unwrap_or(rest.len());
            return hit(len, Kind::Click);
        }

        // The first graph keyword opens the direction state.
        if state == Initial
            && let Some(len) = graph_keyword_len(rest, self.dialect)
        {
            if self.first_graph {
                self.first_graph = false;
                self.states.push(Dir);
            }
            return hit(len, Kind::Graph);
        }
        if state == Dir {
            return self.direction_state(rest);
        }

        // `.*direction\s+TB…` and the other directions: the rest of the line, from the start of
        // the token, which may take earlier text of the same line.
        if state == Initial
            && self
                .index
                .last_direction
                .is_some_and(|start| start >= self.pos)
        {
            for (word, kind) in DIRECTION_WORDS.iter().zip([
                Kind::DirectionTb,
                Kind::DirectionBt,
                Kind::DirectionRl,
                Kind::DirectionLr,
                Kind::DirectionTd,
            ]) {
                if let Some(len) = self.direction_len(rest, word) {
                    return hit(len, kind);
                }
            }
        }

        // Link ids, numbers, and the single-character tokens of the INITIAL state.
        if state == Initial
            && let Some(len) = self.link_id_len(rest)
        {
            return hit(len, Kind::LinkId);
        }
        if state == Initial
            && let Some(len) = digits_len(rest)
        {
            return hit(len, Kind::Num);
        }
        if state == Initial {
            match first {
                Some(b':') if rest.starts_with(":::") => return hit(3, Kind::StyleSeparator),
                Some(b'#') => return hit(1, Kind::Brkt),
                Some(b':') => return hit(1, Kind::Colon),
                Some(b'&') => return hit(1, Kind::Amp),
                Some(b';') => return hit(1, Kind::Semi),
                Some(b',') => return hit(1, Kind::Comma),
                Some(b'*') => return hit(1, Kind::Mult),
                _ => {}
            }
        }

        // Links: the solid, thick and dotted arrows, each with its start and its end; the text
        // inside a link is read in the state its start opens.
        // Each of their rules may start with blanks, which `link` is without.
        let blanks = self.blanks(rest);
        let link = &rest[blanks..];
        let bar = link_bar(link);
        if (state == Initial || state == EdgeText)
            && bar == Some(b'-')
            && let Some(len) = link_end_len(link, '-')
        {
            self.states.pop();
            return hit(blanks + len, Kind::Link);
        }
        if state == Initial
            && bar == Some(b'-')
            && let Some(len) = link_start_len(link, "--")
        {
            self.states.push(EdgeText);
            return hit(blanks + len, Kind::StartLink);
        }
        if state == EdgeText
            && let Some(len) = edge_text_len(rest, '-', '-')
        {
            return hit(len, Kind::EdgeText);
        }
        if (state == Initial || state == ThickEdgeText)
            && bar == Some(b'=')
            && let Some(len) = link_end_len(link, '=')
        {
            self.states.pop();
            return hit(blanks + len, Kind::Link);
        }
        if state == Initial
            && bar == Some(b'=')
            && let Some(len) = link_start_len(link, "==")
        {
            self.states.push(ThickEdgeText);
            return hit(blanks + len, Kind::StartLink);
        }
        if state == ThickEdgeText
            && let Some(len) = edge_text_len(rest, '=', '=')
        {
            return hit(len, Kind::EdgeText);
        }
        if (state == Initial || state == DottedEdgeText)
            && matches!(bar, Some(b'-' | b'.'))
            && let Some(len) = self.dotted_link_end_len(self.pos + blanks, link)
        {
            self.states.pop();
            return hit(blanks + len, Kind::Link);
        }
        if state == Initial
            && bar == Some(b'-')
            && let Some(len) = dotted_link_start_len(link)
        {
            self.states.push(DottedEdgeText);
            return hit(blanks + len, Kind::StartLink);
        }
        if state == DottedEdgeText
            && let Some(len) = edge_text_len(rest, '.', '-')
        {
            return hit(len, Kind::EdgeText);
        }
        if bar == Some(b'~')
            && let Some(len) = invisible_link_len(link)
        {
            return hit(blanks + len, Kind::Link);
        }

        // Ellipse text: `(-` … `-)`.
        if state == EllipseText
            && let Some(len) = ellipse_end_len(rest)
        {
            self.states.pop();
            return hit(len, Kind::EllipseEnd);
        }
        if state == EllipseText
            && let Some(c) = rest.chars().next()
            && !matches!(c, '(' | ')' | '[' | ']' | '{' | '}')
        {
            return hit(c.len_utf8(), Kind::Text);
        }
        if rest.starts_with("(-") {
            self.states.push(EllipseText);
            return hit(2, Kind::EllipseStart);
        }

        // Shape brackets: the openers push the text state, the closers pop it.
        if matches!(first, Some(b'(' | b'[' | b')' | b']' | b'>')) {
            if state == Text && rest.starts_with("])") {
                self.states.pop();
                return hit(2, Kind::StadiumEnd);
            }
            if rest.starts_with("([") {
                self.states.push(Text);
                return hit(2, Kind::StadiumStart);
            }
            if state == Text && rest.starts_with("]]") {
                self.states.pop();
                return hit(2, Kind::SubroutineEnd);
            }
            if rest.starts_with("[[") {
                self.states.push(Text);
                return hit(2, Kind::SubroutineStart);
            }
            if state == Initial && rest.starts_with("[|") {
                return hit(2, Kind::VertexWithPropsStart);
            }
            if state == Initial && rest.starts_with('>') {
                self.states.push(Text);
                return hit(1, Kind::TagEnd);
            }
            if state == Text && rest.starts_with(")]") {
                self.states.pop();
                return hit(2, Kind::CylinderEnd);
            }
            if rest.starts_with("[(") {
                self.states.push(Text);
                return hit(2, Kind::CylinderStart);
            }
            if state == Text && rest.starts_with(")))") {
                self.states.pop();
                return hit(3, Kind::DoubleCircleEnd);
            }
            if rest.starts_with("(((") {
                self.states.push(Text);
                return hit(3, Kind::DoubleCircleStart);
            }
        }

        // Trapezoids: the ends are a bracket and a closing character; the body keeps slashes.
        if state == TrapText
            && let Some(kind) = trap_end_kind(rest)
        {
            self.states.pop();
            return hit(2, kind);
        }
        if state == TrapText
            && let Some(len) = trap_text_len(rest)
        {
            return hit(len, Kind::Text);
        }
        if rest.starts_with("[/") {
            self.states.push(TrapText);
            return hit(2, Kind::TrapStart);
        }
        if rest.starts_with("[\\") {
            self.states.push(TrapText);
            return hit(2, Kind::InvTrapStart);
        }

        // Single characters and keywords of the INITIAL state.
        if state == Initial && rest.starts_with('<') {
            return hit(1, Kind::TagStart);
        }
        if state == Initial && rest.starts_with('^') {
            return hit(1, Kind::Up);
        }
        if state == Initial
            && let Some(len) = word_len(rest, "v")
        {
            return hit(len, Kind::Down);
        }

        // Node strings, the minus sign, and characters of UNICODE_TEXT (INITIAL only).
        if state == Initial {
            let len = node_string_len(rest);
            if len > 0 {
                return hit(len, Kind::NodeString);
            }
            if rest.starts_with('-') {
                return hit(1, Kind::Minus);
            }
            if let Some(c) = rest.chars().next()
                && is_unicode_text(c)
            {
                return hit(c.len_utf8(), Kind::UnicodeText);
            }
        }

        // Pipes open a text state; the closing pipe pops it.
        if state == Text && rest.starts_with('|') {
            self.states.pop();
            return hit(1, Kind::Pipe);
        }
        if rest.starts_with('|') {
            self.states.push(Text);
            return hit(1, Kind::Pipe);
        }

        // Plain brackets and the text between them.
        if state == Text && rest.starts_with(')') {
            self.states.pop();
            return hit(1, Kind::Pe);
        }
        if rest.starts_with('(') {
            self.states.push(Text);
            return hit(1, Kind::Ps);
        }
        if state == Text && rest.starts_with(']') {
            self.states.pop();
            return hit(1, Kind::Sqe);
        }
        if rest.starts_with('[') {
            self.states.push(Text);
            return hit(1, Kind::Sqs);
        }
        if state == Text && rest.starts_with('}') {
            self.states.pop();
            return hit(1, Kind::DiamondStop);
        }
        if rest.starts_with('{') {
            self.states.push(Text);
            return hit(1, Kind::DiamondStart);
        }
        if state == Text {
            let len = run_len(rest, &['[', ']', '(', ')', '{', '}', '|', '"']);
            if len > 0 {
                return hit(len, Kind::Text);
            }
        }

        // Line breaks and spaces (INITIAL only).
        if state == Initial {
            if let Some(len) = newline_len(rest) {
                return hit(len, Kind::Newline);
            }
            let len = rest
                .char_indices()
                .find(|&(_, c)| !is_js_space(c) || c == '\n' || c == '\r')
                .map_or(rest.len(), |(index, _)| index);
            if len > 0 {
                return hit(len, Kind::Space);
            }
        }
        None
    }

    /// The direction state, after `graph`: the header's direction, or the line break that ends
    /// the header without one.
    fn direction_state<'a>(&mut self, rest: &str) -> Option<Hit<'a>> {
        if let Some(len) = newline_then_blank_len(rest) {
            self.states.pop();
            return hit(len, Kind::NoDir);
        }
        let spaces = space_len(rest);
        for word in ["LR", "RL", "TB", "BT", "TD", "BR", "<", ">", "^", "v"] {
            if rest[spaces..].starts_with(word) {
                self.states.pop();
                return hit(spaces + word.len(), Kind::Dir);
            }
        }
        None
    }
}

impl Lexer {
    /// `[^\s"[\](){}|]+@(?=[^{"])` at the current position (`flow.jison` of Mermaid 12.3 and later):
    /// an id followed by `@`, with the longest run the look-ahead allows. The `@` must come after at
    /// least one character of the id, and the run stops at a blank, a quote, a bracket or `|`, so
    /// that `A[bla]e1@-->` reads the shape before the id and `E[me@example.com]` is no link id.
    fn link_id_len(&self, rest: &str) -> Option<usize> {
        if self.index.ats.is_empty() {
            return None;
        }
        let pos = self.pos;
        let breaks = &self.index.breaks;
        let run_end = breaks
            .get(breaks.partition_point(|&b| b < pos))
            .copied()
            .unwrap_or(self.index.len);
        let ats = &self.index.ats;
        let upper = ats.partition_point(|&at| at < run_end);
        for &at in ats[..upper].iter().rev() {
            if at <= pos {
                break;
            }
            let rel = at + 1 - pos;
            if let Some(next) = rest.get(rel..).and_then(|tail| tail.chars().next())
                && next != '{'
                && next != '"'
            {
                return Some(rel);
            }
        }
        None
    }

    /// `.*direction\s+WORD[^\n]*` at the current position: the last `direction` on the line that a
    /// `\s+WORD` follows, and the rest of the line. Earlier text of the line belongs to the token.
    fn direction_len(&self, rest: &str, word: &str) -> Option<usize> {
        let pos = self.pos;
        let word_index = DIRECTION_WORDS.iter().position(|&w| w == word)?;
        let line_breaks = &self.index.line_breaks;
        let line_end = line_breaks
            .get(line_breaks.partition_point(|&b| b < pos))
            .copied()
            .unwrap_or(self.index.len);
        let occurrences = &self.index.directions[word_index];
        let upper = occurrences.partition_point(|&(start, _)| start < line_end);
        let &(start, end) = occurrences[..upper].last()?;
        if start < pos {
            return None;
        }
        let rel_end = end - pos;
        let line_rest = rest.get(rel_end..)?;
        Some(rel_end + line_rest.find('\n').unwrap_or(line_rest.len()))
    }
}

/// The keyword of the INITIAL state at the start of `rest`, with its length: the keyword table of
/// the dialect, then `href`, which takes the blank after it.
fn keyword<'a>(rest: &str, dialect: &Dialect) -> Option<Hit<'a>> {
    for keyword in dialect.keywords {
        if let Some(len) = word_len(rest, keyword.word) {
            let trailing = match keyword.trailing {
                Trailing::Nothing => 0,
                Trailing::Spaces => space_len(&rest[len..]),
            };
            return hit(len + trailing, keyword.kind);
        }
    }
    if let Some(len) = literal_len(rest, "href")
        && let Some(c) = rest[len..].chars().next().filter(|&c| is_js_space(c))
    {
        return hit(len + c.len_utf8(), Kind::Href);
    }
    None
}

/// The graph keyword at the start of `rest`, with its length: the header words of the dialect.
fn graph_keyword_len(rest: &str, dialect: &Dialect) -> Option<usize> {
    dialect
        .graph_words
        .iter()
        .find_map(|word| word_len(rest, word))
}

/// The length of a run of characters that are none of `specials`.
fn run_len(rest: &str, specials: &[char]) -> usize {
    rest.find(|c: char| specials.contains(&c))
        .unwrap_or(rest.len())
}

/// The end of a trapezoid whose two characters `\(?=]`-class and `]` or `/]` close it.
fn trap_end_kind(rest: &str) -> Option<Kind> {
    let mut chars = rest.chars();
    let first = chars.next()?;
    let second = chars.next()?;
    if second != ']' {
        return None;
    }
    match first {
        '\\' | '(' | '?' | '=' | ']' | ')' => Some(Kind::TrapEnd),
        '/' => Some(Kind::InvTrapEnd),
        _ => None,
    }
}

/// `\(\s*\)`: the empty argument list of a callback.
fn callback_empty_args_len(rest: &str) -> Option<usize> {
    let after_open = rest.strip_prefix('(')?;
    let spaces = space_len(after_open);
    after_open[spaces..]
        .starts_with(')')
        .then_some(1 + spaces + 1)
}

/// `[0-9]+`.
fn digits_len(rest: &str) -> Option<usize> {
    let len = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    (len > 0).then_some(len)
}

/// Length of `[xo<]?` followed by a run of `bar` and a closing character from `[bar xo>]`, and
/// the spaces after it: the end of a solid (`-`) or thick (`=`) link. Greedy matching takes all
/// the bars first; a closing bar is given back when the run has three or more.
fn link_end_len(link: &str, bar: char) -> Option<usize> {
    let start = head_len(link);
    let bars = link[start..].len() - link[start..].trim_start_matches(bar).len();
    let after_bars = start + bars;
    let next = link[after_bars..].chars().next();
    let end = match next {
        Some(c) if bars >= 2 && matches!(c, 'x' | 'o' | '>') => after_bars + c.len_utf8(),
        _ if bars >= 3 => after_bars,
        _ => return None,
    };
    Some(end + space_len(&link[end..]))
}

/// Length of `[xo<]?\=\=\s*` (thick start) or `[xo<]?\-\-\s*` (solid start).
/// `bars` is the two bars of the link.
fn link_start_len(link: &str, bars: &str) -> Option<usize> {
    let after = link[head_len(link)..].strip_prefix(bars)?;
    Some(link.len() - after.len() + space_len(after))
}

/// The byte after `[xo<]?`, where the rules of the links have their first bar.
fn link_bar(link: &str) -> Option<u8> {
    link.as_bytes().get(head_len(link)).copied()
}

/// `[xo<]?`: the head at the start of a link.
fn head_len(link: &str) -> usize {
    usize::from(link.starts_with(['x', 'o', '<']))
}

/// `[xo<]?\-\.\s*`: the start of a dotted link.
fn dotted_link_start_len(link: &str) -> Option<usize> {
    link_start_len(link, "-.")
}

/// `[^-]|\-(?!\-)` in the solid edge text state, the same with `=` in the thick one, and
/// `[^.]|\.(?!-)` in the dotted one: a character that is not `bar`, or a `bar` without `after`.
///
/// The grammar's token is one character, and its action joins the run. The characters that follow
/// are taken along up to one that can start another rule: a quote, or the end of a link.
fn edge_text_len(rest: &str, bar: char, after: char) -> Option<usize> {
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if first == bar && rest[1..].starts_with(after) {
        return None;
    }
    let end = chars
        .find(|&(_, c)| is_js_space(c) || matches!(c, '"' | 'x' | 'o' | '<' | '-' | '=' | '.'));
    Some(end.map_or(rest.len(), |(index, _)| index))
}

/// `~~[~]+\s*`: an invisible link.
fn invisible_link_len(link: &str) -> Option<usize> {
    let tildes = link.find(|c: char| c != '~').unwrap_or(link.len());
    (tildes >= 3).then(|| tildes + space_len(&link[tildes..]))
}

/// `[-/)][)]`: the end of ellipse text.
fn ellipse_end_len(rest: &str) -> Option<usize> {
    let mut chars = rest.chars();
    let first = chars.next()?;
    let second = chars.next()?;
    (matches!(first, '-' | '/' | ')') && second == ')').then_some(first.len_utf8() + 1)
}

/// The trapezoid text rules of `flow.jison` after the end patterns: a slash or a backslash not
/// followed by `]`, or a run of characters that are none of `\[](){}/`.
fn trap_text_len(rest: &str) -> Option<usize> {
    let mut chars = rest.chars();
    let first = chars.next()?;
    if matches!(first, '/' | '\\') {
        return (!rest[first.len_utf8()..].starts_with(']')).then_some(first.len_utf8());
    }
    let len = run_len(rest, &['\\', '[', ']', '(', ')', '{', '}', '/']);
    (len > 0).then_some(len)
}

/// The characters of `NODE_STRING`: `[A-Za-z0-9!"#$%&'*+._`?\/]`, a `-` not followed by `>`,
/// `-` or `.`, and an `=` not followed by `=`. The quote is inside the class, so a quote after
/// the first character of an id belongs to the id.
fn node_string_len(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let takes = |index: usize, byte: u8| match byte {
        b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => true,
        b'!' | b'"' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'.' | b'_' | b'`'
        | b'?' | b'\\' | b'/' => true,
        b'-' => !matches!(bytes.get(index + 1), None | Some(b'>' | b'-' | b'.')),
        b'=' => bytes.get(index + 1) != Some(&b'='),
        _ => false,
    };
    bytes
        .iter()
        .enumerate()
        .position(|(index, &byte)| !takes(index, byte))
        .unwrap_or(bytes.len())
}

/// `(\r?\n)+`.
fn newline_len(rest: &str) -> Option<usize> {
    let mut end = 0;
    loop {
        let tail = &rest[end..];
        if tail.starts_with("\r\n") {
            end += 2;
        } else if tail.starts_with('\n') {
            end += 1;
        } else {
            break;
        }
    }
    (end > 0).then_some(end)
}

/// `(\r?\n)*\s*\n` in the direction state: the leading whitespace up to its last line feed.
fn newline_then_blank_len(rest: &str) -> Option<usize> {
    let spaces = space_len(rest);
    rest[..spaces].rfind('\n').map(|index| index + 1)
}

/// `\n\s*` replaced by `<br/>`, as the shape data of a quoted string is written.
fn line_breaks_to_br(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            out.push_str("<br/>");
            while chars.peek().is_some_and(|&next| is_js_space(next)) {
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}
