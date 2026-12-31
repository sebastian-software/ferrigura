//! Scanner helpers shared by the lexers that follow Jison's rules: the start-condition stack and
//! the matching of literals and runs of characters.
//!
//! Jison tries the rules of a lexer in the order they are written and takes the first one that
//! matches, not the longest. A literal keyword gets an implicit word boundary when it ends in a
//! word character. The helpers return byte lengths, so a rule table reads like the grammar.

use crate::text::{is_js_space, is_word};

/// The start conditions of a lexer: a base state and the states pushed on top of it. Popping the
/// base state is a no-op, as in Jison.
#[derive(Debug, Clone)]
pub(crate) struct StateStack<S: Copy> {
    base: S,
    pushed: Vec<S>,
}

impl<S: Copy> StateStack<S> {
    /// A stack holding only `base`.
    pub(crate) fn new(base: S) -> Self {
        Self {
            base,
            pushed: Vec::new(),
        }
    }

    /// The state on top of the stack.
    pub(crate) fn top(&self) -> S {
        self.pushed.last().copied().unwrap_or(self.base)
    }

    /// Enters `state` on top of the current one.
    pub(crate) fn push(&mut self, state: S) {
        self.pushed.push(state);
    }

    /// Leaves the current state; the base state stays.
    pub(crate) fn pop(&mut self) {
        self.pushed.pop();
    }

    /// How many states are on top of the base.
    pub(crate) fn depth(&self) -> usize {
        self.pushed.len()
    }

    /// Takes back what one rule did to the stack, which leaves at most one state and enters at most
    /// one: the stack had `depth` states on top of the base, and `top` on top.
    pub(crate) fn undo_rule(&mut self, depth: usize, top: S) {
        self.pushed.truncate(depth.saturating_sub(1));
        if depth > 0 {
            self.pushed.push(top);
        }
    }
}

/// Byte length of `literal` if `rest` starts with it.
pub(crate) fn literal_len(rest: &str, literal: &str) -> Option<usize> {
    rest.starts_with(literal).then_some(literal.len())
}

/// Byte length of `word` if `rest` starts with it and no word character follows, as Jison's
/// implicit `\b` after a keyword literal. `word` is not empty.
pub(crate) fn word_len(rest: &str, word: &str) -> Option<usize> {
    if rest.as_bytes().first() != word.as_bytes().first() {
        return None;
    }
    let after = rest.strip_prefix(word)?;
    (!after.chars().next().is_some_and(is_word)).then_some(word.len())
}

/// Whether `rest` starts with `word`, ignoring ASCII case, as a literal of a case-insensitive
/// lexer. Most positions fail at the first byte.
#[inline]
pub(crate) fn starts_with_ci(rest: &str, word: &str) -> bool {
    let (rest, word) = (rest.as_bytes(), word.as_bytes());
    matches!((rest.first(), word.first()), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
        && rest
            .get(..word.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(word))
}

/// [`word_len`], ignoring ASCII case.
#[inline]
pub(crate) fn word_len_ci(rest: &str, word: &str) -> Option<usize> {
    if !starts_with_ci(rest, word) {
        return None;
    }
    let next = rest[word.len()..].chars().next();
    (!next.is_some_and(is_word)).then_some(word.len())
}

/// Byte length of the run of whitespace at the start of `rest` (JavaScript `\s`).
pub(crate) fn space_len(rest: &str) -> usize {
    rest.char_indices()
        .find(|&(_, c)| !is_js_space(c))
        .map_or(rest.len(), |(index, _)| index)
}

/// Byte length of `word`, optional whitespace, the `delimiter` character, and optional whitespace:
/// `word\s*"delimiter"\s*`.
pub(crate) fn delimited_form_len(rest: &str, word: &str, delimiter: char) -> Option<usize> {
    delimiter_after_len(rest.strip_prefix(word)?, delimiter).map(|len| word.len() + len)
}

/// [`delimited_form_len`], ignoring ASCII case in `word`.
#[inline]
pub(crate) fn delimited_form_len_ci(rest: &str, word: &str, delimiter: char) -> Option<usize> {
    if !starts_with_ci(rest, word) {
        return None;
    }
    delimiter_after_len(&rest[word.len()..], delimiter).map(|len| word.len() + len)
}

/// Byte length of optional whitespace, the `delimiter` character, and optional whitespace.
fn delimiter_after_len(after_word: &str, delimiter: char) -> Option<usize> {
    let spaces = space_len(after_word);
    let after_spaces = &after_word[spaces..];
    let after_delimiter = after_spaces.strip_prefix(delimiter)?;
    let trailing = space_len(after_delimiter);
    Some(spaces + delimiter.len_utf8() + trailing)
}

/// Byte length up to, not including, the next line feed.
pub(crate) fn line_len(rest: &str) -> usize {
    rest.find('\n').unwrap_or(rest.len())
}
