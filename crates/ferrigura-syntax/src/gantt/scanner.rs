//! The gantt lexer: the rules of `gantt.jison`, with its start conditions, in the grammar's order.
//! The first rule that matches wins, as in Jison, and a keyword literal matches case-insensitively
//! with the word boundary Jison adds to quoted literals. See `docs/diagrams/gantt.md#parsing`.
//!
//! The lexer never depends on the parser, so the whole token list is made before the grammar runs.
//! Every start condition has a rule that matches at the end of the text (the empty value rules), so
//! the lexer does not fail; a character no rule starts with is an `Invalid` token, which the grammar
//! rejects.

use crate::scan::{
    StateStack, delimited_form_len_ci as delimited_len, line_len, space_len, starts_with_ci,
    word_len_ci as keyword,
};
use crate::text::is_js_space;

/// The start conditions of the gantt lexer (the `%x` states of `gantt.jison`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Initial,
    AccTitle,
    AccDescr,
    AccDescrMulti,
    Href,
    CallbackName,
    CallbackArgs,
    Click,
}

/// The tokens of the gantt grammar. Tokens without a production are kept, so that the grammar
/// rejects them where Jison does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Token<'a> {
    /// The end of the text (`<<EOF>>`).
    Eof,
    /// A run of line breaks (`NL`).
    Newline,
    /// `%%{` outside a directive: no production.
    OpenDirective,
    /// `accTitle:` with the blanks after it.
    AccTitle,
    /// The rest of the line after `accTitle:`.
    AccTitleValue(&'a str),
    /// `accDescr:` with the blanks after it.
    AccDescr,
    /// The rest of the line after `accDescr:`.
    AccDescrValue(&'a str),
    /// The text of a block `accDescr { … }`, up to the closing brace; may be empty at the end.
    AccDescrMultiValue(&'a str),
    /// The address of a `click … href "…"`, without its quotes.
    Href(&'a str),
    /// The name of a `click … call name(…)`.
    CallbackName(&'a str),
    /// The arguments of a `call` between the parentheses.
    CallbackArgs(&'a str),
    /// The task id of a `click` line.
    ClickId(&'a str),
    /// The `gantt` keyword.
    Gantt,
    /// `dateFormat` and the rest of its line (the keyword and one blank are included).
    DateFormat(&'a str),
    /// `inclusiveEndDates`.
    InclusiveEndDates,
    /// `topAxis`.
    TopAxis,
    /// `axisFormat` and the rest of its value.
    AxisFormat(&'a str),
    /// `tickInterval` and the rest of its value.
    TickInterval(&'a str),
    /// `includes` and the rest of its value.
    Includes(&'a str),
    /// `excludes` and the rest of its value.
    Excludes(&'a str),
    /// `todayMarker` and the rest of its value.
    TodayMarker(&'a str),
    /// `weekday` and a day name, with the name in lower case.
    Weekday(&'static str),
    /// `weekend` and `friday` or `saturday`.
    Weekend(&'static str),
    /// A `YYYY-MM-DD` at the start of a statement: no production.
    Date,
    /// `title` and the rest of its line (the keyword and one whitespace character are included).
    Title(&'a str),
    /// `accDescription`: no production.
    AccDescription,
    /// `section` and the rest of its line (the keyword and one whitespace character are included).
    Section(&'a str),
    /// The text of a task, up to its colon, untrimmed.
    TaskTxt(&'a str),
    /// The data of a task, from its colon to the end of the line.
    TaskData(&'a str),
    /// A colon that starts no data: no production.
    Colon,
    /// A character that no rule matches: no production.
    Invalid,
}

/// A token with the byte offset where it starts in the lexed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spanned<'a> {
    pub token: Token<'a>,
    pub start: usize,
}

/// What a rule does with the text it matched.
enum Action<'a> {
    /// Nothing is returned (comments, blanks and the closing quotes of the states).
    Skip,
    /// The token is returned.
    Emit(Token<'a>),
    /// A state is entered, and the token (if any) is returned.
    Begin(State, Option<Token<'a>>),
    /// The state is left, and the token (if any) is returned.
    End(Option<Token<'a>>),
    /// The state is left and another one entered (`popState` then `begin`).
    Replace(State),
}

/// Lexes the whole text. The list ends with the first `Eof` token.
pub(crate) fn tokenize(text: &str) -> Vec<Spanned<'_>> {
    let mut lexer = Lexer {
        text,
        pos: 0,
        states: StateStack::new(State::Initial),
        done: false,
    };
    let mut out = Vec::new();
    loop {
        let spanned = lexer.next_token();
        let finished = spanned.token == Token::Eof;
        out.push(spanned);
        if finished {
            return out;
        }
    }
}

struct Lexer<'a> {
    text: &'a str,
    pos: usize,
    states: StateStack<State>,
    /// Set once the input is exhausted, as Jison's `done` flag: the next call returns `Eof`.
    done: bool,
}

impl<'a> Lexer<'a> {
    /// The next token that a rule returns, with the offset where its match starts.
    fn next_token(&mut self) -> Spanned<'a> {
        loop {
            let start = self.pos;
            if self.pos == self.text.len() {
                if self.done || self.states.top() == State::Initial {
                    self.done = true;
                    return Spanned {
                        token: Token::Eof,
                        start,
                    };
                }
                // The text ends inside a start condition (an unclosed `accDescr {` block, a
                // `call` without its end, a `click` or `href` without its value). The reference
                // rejects this input at the end, so the end is an `Invalid` token here.
                self.done = true;
                return Spanned {
                    token: Token::Invalid,
                    start,
                };
            }
            let rest = &self.text[self.pos..];
            let matched = match self.states.top() {
                State::Initial => initial_rule(rest),
                state => state_rule(state, rest),
            };
            let Some((len, action)) = matched else {
                // Unreachable for the rules of gantt.jison: `[^:\n]+` covers every other character.
                let width = rest.chars().next().map_or(1, char::len_utf8);
                self.pos += width;
                return Spanned {
                    token: Token::Invalid,
                    start,
                };
            };
            self.pos += len;
            let token = match action {
                Action::Skip => None,
                Action::Emit(token) => Some(token),
                Action::Begin(state, token) => {
                    self.states.push(state);
                    token
                }
                Action::End(token) => {
                    self.states.pop();
                    token
                }
                Action::Replace(state) => {
                    self.states.pop();
                    self.states.push(state);
                    None
                }
            };
            if let Some(token) = token {
                return Spanned { token, start };
            }
        }
    }
}

/// Byte length of the characters at the start of `rest` that are not in `excluded`, at least one.
fn run_outside(rest: &str, excluded: &[char]) -> Option<usize> {
    let len = rest.find(excluded).unwrap_or(rest.len());
    (len > 0).then_some(len)
}

/// `keyword\s[^…]+`: the keyword, one whitespace character (a line break included), then at least
/// one character that is not in `excluded`.
fn keyword_value(rest: &str, word: &str, excluded: &[char]) -> Option<usize> {
    let head = keyword(rest, word)?;
    let after = &rest[head..];
    let space = after.chars().next().filter(|&c| is_js_space(c))?;
    let body = head + space.len_utf8();
    let value = run_outside(&rest[body..], excluded)?;
    Some(body + value)
}

/// `keyword\s+` (one or more whitespace characters): the keyword and the blanks after it.
fn keyword_then_spaces(rest: &str, word: &str) -> Option<usize> {
    let head = keyword(rest, word)?;
    let spaces = space_len(&rest[head..]);
    (spaces > 0).then_some(head + spaces)
}

/// `\d\d\d\d-\d\d-\d\d`.
fn date_len(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let shape = b"dddd-dd-dd";
    if bytes.len() < shape.len() {
        return None;
    }
    let matches = shape.iter().zip(bytes).all(|(&want, &got)| match want {
        b'd' => got.is_ascii_digit(),
        other => got == other,
    });
    matches.then_some(shape.len())
}

/// The rules that apply in the initial state, in the order of `gantt.jison` (lines 18-97).
fn initial_rule(rest: &str) -> Option<(usize, Action<'_>)> {
    // `\%\%\{` (line 18).
    if rest.starts_with("%%{") {
        return Some((3, Action::Emit(Token::OpenDirective)));
    }
    // `accTitle\s*":"\s*` (line 20).
    if let Some(len) = delimited_len(rest, "accTitle", ':') {
        return Some((len, Action::Begin(State::AccTitle, Some(Token::AccTitle))));
    }
    // `accDescr\s*":"\s*` (line 22).
    if let Some(len) = delimited_len(rest, "accDescr", ':') {
        return Some((len, Action::Begin(State::AccDescr, Some(Token::AccDescr))));
    }
    // `accDescr\s*"{"\s*` (line 24): the block form, which returns no token.
    if let Some(len) = delimited_len(rest, "accDescr", '{') {
        return Some((len, Action::Begin(State::AccDescrMulti, None)));
    }
    // `\%\%(?!\{)*[^\n]*` (line 28): a comment. The lookahead is zero-width, so it is `%%` and the
    // rest of the line.
    if let Some(after) = rest.strip_prefix("%%") {
        return Some((2 + line_len(after), Action::Skip));
    }
    // `[^\}]\%\%*[^\n]*` (line 29): any character but `}` followed by `%` starts a comment that
    // takes the rest of the line. The character may be a line break.
    if let Some(first) = rest.chars().next() {
        let after = &rest[first.len_utf8()..];
        if first != '}' && after.starts_with('%') {
            return Some((first.len_utf8() + line_len(after), Action::Skip));
        }
    }
    // `\%\%*[^\n]*[\n]*` (line 30): a `%` starts a comment, with the line breaks after it.
    if rest.starts_with('%') {
        let line = line_len(rest);
        let breaks = rest[line..].bytes().take_while(|&b| b == b'\n').count();
        return Some((line + breaks, Action::Skip));
    }
    // `[\n]+` (line 32).
    if rest.starts_with('\n') {
        let breaks = rest.bytes().take_while(|&b| b == b'\n').count();
        return Some((breaks, Action::Emit(Token::Newline)));
    }
    // `\s+` (line 33).
    let spaces = space_len(rest);
    if spaces > 0 {
        return Some((spaces, Action::Skip));
    }
    // `"href"[\s]+["]` (line 42).
    if let Some(head) = keyword(rest, "href") {
        let spaces = space_len(&rest[head..]);
        if spaces > 0 && rest[head + spaces..].starts_with('"') {
            return Some((head + spaces + 1, Action::Begin(State::Href, None)));
        }
    }
    // `"call"[\s]+` (line 54).
    if let Some(len) = keyword_then_spaces(rest, "call") {
        return Some((len, Action::Begin(State::CallbackName, None)));
    }
    // `"click"[\s]+` (line 67).
    if let Some(len) = keyword_then_spaces(rest, "click") {
        return Some((len, Action::Begin(State::Click, None)));
    }
    // The statement keywords (lines 71-88).
    if let Some(len) = keyword(rest, "gantt") {
        return Some((len, Action::Emit(Token::Gantt)));
    }
    if let Some(len) = keyword_value(rest, "dateFormat", &['#', '\n', ';']) {
        return Some((len, Action::Emit(Token::DateFormat(&rest[..len]))));
    }
    if let Some(len) = keyword(rest, "inclusiveEndDates") {
        return Some((len, Action::Emit(Token::InclusiveEndDates)));
    }
    if let Some(len) = keyword(rest, "topAxis") {
        return Some((len, Action::Emit(Token::TopAxis)));
    }
    if let Some(len) = keyword_value(rest, "axisFormat", &['#', '\n', ';']) {
        return Some((len, Action::Emit(Token::AxisFormat(&rest[..len]))));
    }
    if let Some(len) = keyword_value(rest, "tickInterval", &['#', '\n', ';']) {
        return Some((len, Action::Emit(Token::TickInterval(&rest[..len]))));
    }
    if let Some(len) = keyword_value(rest, "includes", &['#', '\n', ';']) {
        return Some((len, Action::Emit(Token::Includes(&rest[..len]))));
    }
    if let Some(len) = keyword_value(rest, "excludes", &['#', '\n', ';']) {
        return Some((len, Action::Emit(Token::Excludes(&rest[..len]))));
    }
    if let Some(len) = keyword_value(rest, "todayMarker", &['\n', ';']) {
        return Some((len, Action::Emit(Token::TodayMarker(&rest[..len]))));
    }
    // `weekday\s+monday` … `weekday\s+sunday` (lines 80-86) and `weekend\s+friday`,
    // `weekend\s+saturday` (lines 87-88). The names are matched in the order written.
    for day in [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ] {
        if let Some(len) = day_statement(rest, "weekday", day) {
            return Some((len, Action::Emit(Token::Weekday(day))));
        }
    }
    for day in ["friday", "saturday"] {
        if let Some(len) = day_statement(rest, "weekend", day) {
            return Some((len, Action::Emit(Token::Weekend(day))));
        }
    }
    // `\d\d\d\d-\d\d-\d\d` (line 89).
    if let Some(len) = date_len(rest) {
        return Some((len, Action::Emit(Token::Date)));
    }
    // `"title"\s[^\n]+` (line 90).
    if let Some(len) = keyword_value(rest, "title", &['\n']) {
        return Some((len, Action::Emit(Token::Title(&rest[..len]))));
    }
    // `"accDescription"\s[^#\n;]+` (line 91).
    if let Some(len) = keyword_value(rest, "accDescription", &['#', '\n', ';']) {
        return Some((len, Action::Emit(Token::AccDescription)));
    }
    // `"section"\s[^\n]+` (line 92).
    if let Some(len) = keyword_value(rest, "section", &['\n']) {
        return Some((len, Action::Emit(Token::Section(&rest[..len]))));
    }
    // `[^:\n]+` (line 93): the task text.
    if let Some(len) = run_outside(rest, &[':', '\n']) {
        return Some((len, Action::Emit(Token::TaskTxt(&rest[..len]))));
    }
    // `":"[^#\n;]+` (line 94): the task data, with its colon.
    if let Some(after) = rest.strip_prefix(':') {
        if let Some(len) = run_outside(after, &['#', '\n', ';']) {
            return Some((1 + len, Action::Emit(Token::TaskData(&rest[..1 + len]))));
        }
        // `":"` (line 95).
        return Some((1, Action::Emit(Token::Colon)));
    }
    None
}

/// `keyword\s+day` without a boundary (an unquoted rule), as a length.
fn day_statement(rest: &str, keyword: &str, day: &str) -> Option<usize> {
    if !starts_with_ci(rest, keyword) {
        return None;
    }
    let spaces = space_len(&rest[keyword.len()..]);
    let name_at = keyword.len() + spaces;
    (spaces > 0 && starts_with_ci(&rest[name_at..], day)).then_some(name_at + day.len())
}

/// The rules of the start conditions, in the order they are written in `gantt.jison`.
fn state_rule(state: State, rest: &str) -> Option<(usize, Action<'_>)> {
    match state {
        // `(?!\n|;|#)*[^\n]*` (line 21): the rest of the line.
        State::AccTitle => {
            let len = line_len(rest);
            Some((len, Action::End(Some(Token::AccTitleValue(&rest[..len])))))
        }
        State::AccDescr => {
            let len = line_len(rest);
            Some((len, Action::End(Some(Token::AccDescrValue(&rest[..len])))))
        }
        // `[\}]` (line 25) and `[^\}]*` (line 26).
        State::AccDescrMulti => {
            if rest.starts_with('}') {
                return Some((1, Action::End(None)));
            }
            let len = rest.find('}').unwrap_or(rest.len());
            Some((len, Action::Emit(Token::AccDescrMultiValue(&rest[..len]))))
        }
        // `["]` (line 43) and `[^"]*` (line 44).
        State::Href => {
            if rest.starts_with('"') {
                return Some((1, Action::End(None)));
            }
            let len = rest.find('"').unwrap_or(rest.len());
            Some((len, Action::Emit(Token::Href(&rest[..len]))))
        }
        // `\([\s]*\)` (line 55), `\(` (line 56) and `[^(]*` (line 57).
        State::CallbackName => {
            if let Some(after) = rest.strip_prefix('(') {
                let spaces = space_len(after);
                if after[spaces..].starts_with(')') {
                    return Some((1 + spaces + 1, Action::End(None)));
                }
                return Some((1, Action::Replace(State::CallbackArgs)));
            }
            let len = rest.find('(').unwrap_or(rest.len());
            Some((len, Action::Emit(Token::CallbackName(&rest[..len]))))
        }
        // `\)` (line 58) and `[^)]*` (line 59).
        State::CallbackArgs => {
            if rest.starts_with(')') {
                return Some((1, Action::End(None)));
            }
            let len = rest.find(')').unwrap_or(rest.len());
            Some((len, Action::Emit(Token::CallbackArgs(&rest[..len]))))
        }
        // `[\s\n]` (line 68) and `[^\s\n]*` (line 69).
        State::Click => {
            if let Some(space) = rest.chars().next().filter(|&c| is_js_space(c)) {
                return Some((space.len_utf8(), Action::End(None)));
            }
            let len: usize = rest
                .chars()
                .take_while(|&c| !is_js_space(c))
                .map(char::len_utf8)
                .sum();
            Some((len, Action::Emit(Token::ClickId(&rest[..len]))))
        }
        State::Initial => initial_rule(rest),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<Token<'_>> {
        tokenize(text).into_iter().map(|s| s.token).collect()
    }

    #[test]
    fn keywords_match_case_insensitively_with_a_boundary() {
        assert_eq!(tokens("GANTT\n")[0], Token::Gantt);
        assert_eq!(tokens("ganttX :1d\n")[0], Token::TaskTxt("ganttX "));
    }

    #[test]
    fn a_character_followed_by_a_percent_skips_the_line() {
        // The line is dropped, as rule 29 does.
        assert_eq!(tokens("A%B :a, 2014-01-01, 1d\n")[0], Token::Newline);
    }

    #[test]
    fn section_takes_the_next_line_after_a_line_break() {
        // `\s` matches the line break.
        assert_eq!(
            tokens("section\nA :a1, 2014-01-01, 1d\n")[0],
            Token::Section("section\nA :a1, 2014-01-01, 1d")
        );
    }

    #[test]
    fn an_accessibility_colon_takes_the_next_line() {
        // The blanks after the colon include the line break.
        assert_eq!(
            tokens("accTitle:\nsection X\n"),
            vec![
                Token::AccTitle,
                Token::AccTitleValue("section X"),
                Token::Newline,
                Token::Eof
            ]
        );
    }

    #[test]
    fn the_block_of_acc_descr_runs_to_the_closing_brace() {
        assert_eq!(
            tokens("accDescr {\n  one\n}\n")[0],
            Token::AccDescrMultiValue("one\n")
        );
    }

    #[test]
    fn an_unclosed_block_ends_in_an_invalid_token() {
        // The reference rejects an unclosed block.
        let stream = tokens("accDescr {\nhello\n");
        assert_eq!(stream[0], Token::AccDescrMultiValue("hello\n"));
        assert_eq!(stream[1], Token::Invalid);
        assert_eq!(stream[2], Token::Eof);
    }

    #[test]
    fn a_colon_starts_task_data_up_to_a_hash_or_semicolon() {
        assert_eq!(
            tokens("A :a1, 2014-01-01, 1d\n")[..2],
            [Token::TaskTxt("A "), Token::TaskData(":a1, 2014-01-01, 1d")]
        );
    }

    #[test]
    fn a_date_at_the_start_of_a_statement_is_its_own_token() {
        assert_eq!(tokens("2014-01-01 x\n")[0], Token::Date);
    }

    #[test]
    fn weekday_and_weekend_names_are_lower_case() {
        assert_eq!(tokens("weekday  Monday\n")[0], Token::Weekday("monday"));
        assert_eq!(tokens("weekend friday\n")[0], Token::Weekend("friday"));
    }

    #[test]
    fn a_call_without_parentheses_runs_to_the_next_parenthesis() {
        // `[^(]*` takes line breaks.
        let stream = tokens("click A call f\nB :b, 2014-01-01, 1d\n(x)\n");
        assert_eq!(stream[0], Token::ClickId("A"));
        assert_eq!(stream[1], Token::CallbackName("f\nB :b, 2014-01-01, 1d\n"));
    }
}
