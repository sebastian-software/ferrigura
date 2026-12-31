//! Which values of a style CSS reads.
//!
//! A browser leaves a declaration out that it cannot read. The colors of a box and of a row are
//! custom properties, though, which take any text: there a color that is none would not leave the
//! color before it, but take every color away. So the values are read here, by the grammar of CSS
//! Values 4 and CSS Color 4 and 5. What this subset leaves out is in `docs/diagrams/json.md`.

use ferrigura_model::theme::khroma;

/// Whether a text is a value that a property takes.
pub(super) type Check = fn(&str) -> bool;

/// The longest value, in bytes. A value is written once for each box and row that it applies to.
pub(super) const LONGEST: usize = 200;

/// The colors by name that the table of khroma does not have, which is that of the themes, and the
/// name in it that is no color.
const OTHER_COLORS: [&str; 3] = ["cyan", "steelblue", "tomato"];
const NO_COLOR: &str = "cyanaqua";

/// The colors by name that depend on the page.
const PAGE_COLORS: [&str; 20] = [
    "currentcolor",
    "accentcolor",
    "accentcolortext",
    "activetext",
    "buttonborder",
    "buttonface",
    "buttontext",
    "canvas",
    "canvastext",
    "field",
    "fieldtext",
    "graytext",
    "highlight",
    "highlighttext",
    "linktext",
    "mark",
    "marktext",
    "selecteditem",
    "selecteditemtext",
    "visitedtext",
];

/// The color spaces that `color()` takes.
const SPACES: [&str; 10] = [
    "srgb",
    "srgb-linear",
    "display-p3",
    "display-p3-linear",
    "a98-rgb",
    "prophoto-rgb",
    "rec2020",
    "xyz",
    "xyz-d50",
    "xyz-d65",
];

/// The other color spaces in which `color-mix()` mixes.
const MIXING_SPACES: [&str; 6] = ["lab", "oklab", "hsl", "hwb", "lch", "oklch"];

/// The spaces of [`MIXING_SPACES`] that have a hue, which goes around the circle one of these ways.
const HUE_SPACES: [&str; 4] = ["hsl", "hwb", "lch", "oklch"];
const HUE_WAYS: [&str; 4] = ["shorter", "longer", "increasing", "decreasing"];

/// The units of a length that depend on the font or that are fixed.
const LENGTHS: [&str; 19] = [
    "px", "rem", "em", "ex", "rex", "ch", "rch", "cap", "rcap", "ic", "ric", "lh", "rlh", "pt",
    "pc", "cm", "mm", "q", "in",
];

/// The sides of a viewport (`vw`, `svw`, `lvw`, `dvw`) and of a container (`cqw`) that a length can
/// count in.
const SIDES: [&str; 6] = ["w", "h", "i", "b", "min", "max"];
const VIEWS: [&str; 5] = ["v", "sv", "lv", "dv", "cq"];

const ANGLES: [&str; 4] = ["deg", "grad", "rad", "turn"];

/// The functions that a value with a `var()` can have.
const FUNCTIONS: [&str; 17] = [
    "var",
    "calc",
    "min",
    "max",
    "clamp",
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "oklab",
    "oklch",
    "color",
    "color-mix",
    "light-dark",
];

/// Whether a text is a color.
pub(super) fn is_color(text: &str) -> bool {
    reads(text, |value| {
        value.color()?;
        value.is_at_end().then_some(())
    })
}

/// Whether a text is a length that is not negative, or a number, which counts pixels.
pub(super) fn is_width(text: &str) -> bool {
    reads(text, |value| {
        value.width()?;
        value.is_at_end().then_some(())
    })
}

/// Whether a text is a length or a number, which counts pixels.
pub(super) fn is_length(text: &str) -> bool {
    reads(text, |value| {
        let is_length = value.quantity()?.kind != Kind::Angle;
        (is_length && value.is_at_end()).then_some(())
    })
}

/// Whether a text is a pattern of dashes.
pub(super) fn is_dashes(text: &str) -> bool {
    text.eq_ignore_ascii_case("none")
        || reads(text, |value| {
            value.width()?;
            while !value.is_at_end() {
                value.blank();
                if value.eat(Token::Comma) {
                    value.blank();
                }
                value.width()?;
            }
            Some(())
        })
}

/// Whether a text is a part of the whole: a number or a percentage.
pub(super) fn is_opacity(text: &str) -> bool {
    reads(text, |value| {
        value.quantity()?.is_share()?;
        value.is_at_end().then_some(())
    })
}

/// Whether a text is the form of a line's end.
pub(super) fn is_line_cap(text: &str) -> bool {
    reads(text, |value| {
        let is_cap = is_one_of(value.word()?, &["butt", "round", "square"]);
        (is_cap && value.is_at_end()).then_some(())
    })
}

/// The number in a text that is a length in pixels, with or without its unit.
pub(super) fn pixels(text: &str) -> Option<f64> {
    match tokens(text)?.as_slice() {
        [Token::Number(number, unit)] if is_one_of(unit, &["", "px"]) => Some(*number),
        _ => None,
    }
}

/// Whether a text says which lines a text has: the lines one after the other, and before or after
/// them a style, a thickness and a color.
pub(super) fn is_decoration(text: &str) -> bool {
    reads(text, |value| {
        let mut parts: Vec<Decoration> = Vec::new();
        loop {
            let part = value.decoration()?;
            let is_line = |part: &Decoration| matches!(part, Decoration::Line(_));
            let fits = match part {
                Decoration::Line(line) if parts.iter().any(is_line) => {
                    line != "none"
                        && parts.last().is_some_and(is_line)
                        && !parts.contains(&Decoration::Line("none"))
                }
                _ => true,
            };
            if !fits || parts.contains(&part) {
                return None;
            }
            parts.push(part);
            if value.is_at_end() {
                return Some(());
            }
            value.blank();
        }
    })
}

/// A part of a `text-decoration`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Decoration {
    Line(&'static str),
    Style,
    Thickness,
    Color,
}

/// The lines and the styles of a `text-decoration`.
const DECORATION_LINES: [&str; 4] = ["none", "underline", "overline", "line-through"];
const DECORATION_STYLES: [&str; 5] = ["solid", "double", "dotted", "dashed", "wavy"];

fn is_one_of(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.eq_ignore_ascii_case(word))
}

/// Whether `read` reads all of a text. CSS takes a text with a `var()` without a look at the rest
/// of it, as nobody knows yet what stands there; here its functions must still be known ones.
fn reads(text: &str, read: impl FnOnce(&mut Value<'_>) -> Option<()>) -> bool {
    let Some(tokens) = tokens(text) else {
        return false;
    };
    let mut value = Value { tokens, at: 0 };
    let has_variable = value
        .tokens
        .iter()
        .any(|token| matches!(token, Token::Function(name) if name.eq_ignore_ascii_case("var")));
    if has_variable {
        value.are_variables()
    } else {
        read(&mut value).is_some()
    }
}

/// A piece of a value, as CSS Syntax 3 cuts it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Token<'a> {
    /// A number with its unit, `%` or nothing.
    Number(f64, &'a str),
    Word(&'a str),
    /// The text after a `#`.
    Hash(&'a str),
    /// The name before a `(`.
    Function(&'a str),
    Open,
    Close,
    Comma,
    Plus,
    Minus,
    Times,
    By,
    Blank,
}

/// The tokens of a text. `None` when it has a character that no value of a style has, or a comment:
/// what stands in one is no part of the value, and one without an end takes what follows the value.
fn tokens(text: &str) -> Option<Vec<Token<'_>>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.bytes().next() {
        let (token, len) = match first {
            b'(' => (Token::Open, 1),
            b')' => (Token::Close, 1),
            b',' => (Token::Comma, 1),
            b'*' => (Token::Times, 1),
            b'/' if rest.starts_with("/*") => return None,
            b'/' => (Token::By, 1),
            b' ' | b'\t' => (Token::Blank, count(rest, |b| matches!(b, b' ' | b'\t'))),
            b'#' => {
                let len = count(&rest[1..], is_in_word);
                (Token::Hash(&rest[1..=len]), 1 + len)
            }
            _ => {
                if let Some(len) = number_len(rest) {
                    let after = &rest[len..];
                    let unit = if after.starts_with('%') {
                        1
                    } else {
                        word_len(after)
                    };
                    let number = rest[..len].parse().ok()?;
                    (Token::Number(number, &after[..unit]), len + unit)
                } else {
                    match (word_len(rest), first) {
                        (0, b'+') => (Token::Plus, 1),
                        (0, b'-') => (Token::Minus, 1),
                        (0, _) => return None,
                        (len, _) if rest[len..].starts_with('(') => {
                            (Token::Function(&rest[..len]), len + 1)
                        }
                        (len, _) => (Token::Word(&rest[..len]), len),
                    }
                }
            }
        };
        found.push(token);
        rest = &rest[len..];
    }
    Some(found)
}

fn count(text: &str, is_part: fn(u8) -> bool) -> usize {
    text.bytes().take_while(|byte| is_part(*byte)).count()
}

fn is_in_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

/// The length of the word at the start of a text: 0 when none starts there.
fn word_len(text: &str) -> usize {
    let name = text.strip_prefix('-').unwrap_or(text);
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    if starts || text.starts_with("--") {
        count(text, is_in_word)
    } else {
        0
    }
}

/// The length of the number at the start of a text, without its unit.
fn number_len(text: &str) -> Option<usize> {
    let digits = |at: usize| count(&text[at..], |byte| byte.is_ascii_digit());
    let sign = usize::from(text.starts_with(['+', '-']));
    let whole = digits(sign);
    let mut end = sign + whole;
    if text[end..].starts_with('.') && digits(end + 1) > 0 {
        end += 1 + digits(end + 1);
    } else if whole == 0 {
        return None;
    }
    if text[end..].starts_with(['e', 'E']) {
        let sign = usize::from(text[end + 1..].starts_with(['+', '-']));
        let exponent = digits(end + 1 + sign);
        if exponent > 0 {
            end += 1 + sign + exponent;
        }
    }
    Some(end)
}

/// What a quantity counts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Number,
    Percent,
    /// A length, or a sum of lengths and percentages.
    Length,
    Angle,
}

/// A number with its kind. A calculated one has no value here.
#[derive(Debug, Clone, Copy)]
struct Quantity {
    kind: Kind,
    value: Option<f64>,
}

impl Quantity {
    fn is_share(self) -> Option<()> {
        matches!(self.kind, Kind::Number | Kind::Percent).then_some(())
    }
}

/// Reads the tokens of a value. A method that returns `None` can have read some of them.
struct Value<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
}

impl<'a> Value<'a> {
    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<Token<'a>> {
        let token = self.peek()?;
        self.at += 1;
        Some(token)
    }

    fn eat(&mut self, token: Token<'_>) -> bool {
        let is_next = self.peek() == Some(token);
        self.at += usize::from(is_next);
        is_next
    }

    fn need(&mut self, token: Token<'_>) -> Option<()> {
        self.eat(token).then_some(())
    }

    fn blank(&mut self) {
        self.eat(Token::Blank);
    }

    /// The comma between two arguments.
    fn comma(&mut self) -> Option<()> {
        self.blank();
        self.need(Token::Comma)?;
        self.blank();
        Some(())
    }

    /// The end of a function.
    fn close(&mut self) -> Option<()> {
        self.blank();
        self.need(Token::Close)
    }

    fn is_at_end(&self) -> bool {
        self.at == self.tokens.len()
    }

    /// Whether every bracket has its other one, every function is a known one, and every `var()`
    /// starts with the name of a custom property.
    fn are_variables(&mut self) -> bool {
        let mut depth = 0_usize;
        while let Some(token) = self.next() {
            match token {
                Token::Open => depth += 1,
                Token::Close => match depth.checked_sub(1) {
                    Some(less) => depth = less,
                    None => return false,
                },
                Token::Function(name) => {
                    depth += 1;
                    if !is_one_of(name, &FUNCTIONS)
                        || (name.eq_ignore_ascii_case("var") && !self.is_property())
                    {
                        return false;
                    }
                }
                _ => {}
            }
        }
        depth == 0
    }

    /// Whether the name of a custom property is next, up to its comma or bracket.
    fn is_property(&mut self) -> bool {
        self.blank();
        let is_name = matches!(self.next(), Some(Token::Word(name))
            if name.len() > 2 && name.starts_with("--"));
        self.blank();
        is_name && matches!(self.peek(), Some(Token::Comma | Token::Close))
    }

    /// The next part of a `text-decoration`.
    fn decoration(&mut self) -> Option<Decoration> {
        let start = self.at;
        if let Some(word) = self.word() {
            let line = DECORATION_LINES
                .iter()
                .find(|line| word.eq_ignore_ascii_case(line));
            if let Some(line) = line {
                return Some(Decoration::Line(line));
            }
            if is_one_of(word, &DECORATION_STYLES) {
                return Some(Decoration::Style);
            }
            if is_one_of(word, &["auto", "from-font"]) {
                return Some(Decoration::Thickness);
            }
        }
        self.at = start;
        if self.color().is_some() {
            return Some(Decoration::Color);
        }
        self.at = start;
        let thickness = self.quantity()?;
        // Only the number 0 is a length.
        let is_length = matches!(thickness.kind, Kind::Length | Kind::Percent)
            || (thickness.kind == Kind::Number && thickness.value == Some(0.0));
        is_length.then_some(Decoration::Thickness)
    }

    fn width(&mut self) -> Option<()> {
        let width = self.quantity()?;
        (width.kind != Kind::Angle && width.value.is_none_or(|value| value >= 0.0)).then_some(())
    }

    /// A number, with or without a unit, or a function that calculates one.
    fn quantity(&mut self) -> Option<Quantity> {
        match self.next()? {
            Token::Number(value, unit) => Some(Quantity {
                kind: kind_of(unit)?,
                value: Some(value),
            }),
            Token::Function(name) => {
                let counts = match name.to_ascii_lowercase().as_str() {
                    "calc" => 1..=1,
                    "clamp" => 3..=3,
                    "min" | "max" => 1..=usize::MAX,
                    _ => return None,
                };
                self.blank();
                let mut kind = self.sum()?;
                let mut count = 1;
                while self.comma().is_some() {
                    kind = common(kind, self.sum()?)?;
                    count += 1;
                }
                self.close()?;
                counts
                    .contains(&count)
                    .then_some(Quantity { kind, value: None })
            }
            _ => None,
        }
    }

    /// Products between `+` and `-`, which have a blank on both sides.
    fn sum(&mut self) -> Option<Kind> {
        let mut kind = self.product()?;
        while matches!(
            self.tokens.get(self.at..self.at + 3),
            Some([Token::Blank, Token::Plus | Token::Minus, Token::Blank])
        ) {
            self.at += 3;
            kind = common(kind, self.product()?)?;
        }
        Some(kind)
    }

    /// Factors between `*` and `/`: at most one of them has a unit, and it is no divisor.
    fn product(&mut self) -> Option<Kind> {
        let mut kind = self.factor()?;
        loop {
            let start = self.at;
            self.blank();
            let is_product = self.eat(Token::Times);
            if !is_product && !self.eat(Token::By) {
                self.at = start;
                return Some(kind);
            }
            self.blank();
            kind = match (kind, self.factor()?) {
                (kind, Kind::Number) => kind,
                (Kind::Number, kind) if is_product => kind,
                _ => return None,
            };
        }
    }

    fn factor(&mut self) -> Option<Kind> {
        if !self.eat(Token::Open) {
            return Some(self.quantity()?.kind);
        }
        self.blank();
        let kind = self.sum()?;
        self.close()?;
        Some(kind)
    }

    fn color(&mut self) -> Option<()> {
        match self.next()? {
            Token::Word(name) => {
                let is_known = khroma::is_color(name) && !name.eq_ignore_ascii_case(NO_COLOR);
                (is_known || is_one_of(name, &OTHER_COLORS) || is_one_of(name, &PAGE_COLORS))
                    .then_some(())
            }
            Token::Hash(digits) => (matches!(digits.len(), 3 | 4 | 6 | 8)
                && digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then_some(()),
            Token::Function(name) => {
                self.blank();
                match name.to_ascii_lowercase().as_str() {
                    "color" => self.color_in_space()?,
                    "color-mix" => self.mixture()?,
                    "light-dark" => {
                        self.color()?;
                        self.comma()?;
                        self.color()?;
                    }
                    name => self.channels(name)?,
                }
                self.close()
            }
            _ => None,
        }
    }

    /// The arguments of `color()`: a space, its three channels and an alpha.
    fn color_in_space(&mut self) -> Option<()> {
        let space = self.word()?;
        if !is_one_of(space, &SPACES) {
            return None;
        }
        for _ in 0..3 {
            self.blank();
            self.channel(false)?;
        }
        self.alpha()
    }

    /// The channels of a color function and its alpha.
    fn channels(&mut self, function: &str) -> Option<()> {
        // Which channel is the hue, and whether the function also takes commas.
        let (hue, has_commas) = match function {
            "rgb" | "rgba" => (3, true),
            "hsl" | "hsla" => (0, true),
            "hwb" => (0, false),
            "lch" | "oklch" => (2, false),
            "lab" | "oklab" => (3, false),
            _ => return None,
        };
        let first = self.channel(hue == 0)?;
        let start = self.at;
        if self.comma().is_none() {
            self.at = start;
            for at in 1..3 {
                self.blank();
                self.channel(hue == at)?;
            }
            return self.alpha();
        }
        let second = self.channel(false)?;
        self.comma()?;
        let third = self.channel(false)?;
        let start = self.at;
        if self.comma().is_some() {
            self.quantity()?.is_share()?;
        } else {
            self.at = start;
        }
        // With commas, `rgb()` has one kind of channel, `hsl()` has percentages after its hue, and
        // no channel is `none`.
        let is_right = first.is_some()
            && second.is_some()
            && second == third
            && if hue == 0 {
                second == Some(Kind::Percent)
            } else {
                first == second
            };
        (has_commas && is_right).then_some(())
    }

    /// A channel: `none`, or its kind.
    fn channel(&mut self, is_hue: bool) -> Option<Option<Kind>> {
        if let Some(Token::Word(word)) = self.peek() {
            self.at += 1;
            return word.eq_ignore_ascii_case("none").then_some(None);
        }
        let kind = self.quantity()?.kind;
        let other = if is_hue { Kind::Angle } else { Kind::Percent };
        (kind == Kind::Number || kind == other).then_some(Some(kind))
    }

    /// The alpha after a `/`, if there is one.
    fn alpha(&mut self) -> Option<()> {
        let start = self.at;
        self.blank();
        if self.eat(Token::By) {
            self.blank();
            self.channel(false)?;
        } else {
            self.at = start;
        }
        Some(())
    }

    /// The arguments of `color-mix()`: the space and two colors.
    fn mixture(&mut self) -> Option<()> {
        if !self.word()?.eq_ignore_ascii_case("in") {
            return None;
        }
        self.need(Token::Blank)?;
        let space = self.word()?;
        if !is_one_of(space, &SPACES) && !is_one_of(space, &MIXING_SPACES) {
            return None;
        }
        self.blank();
        if let Some(Token::Word(way)) = self.peek() {
            self.at += 1;
            self.need(Token::Blank)?;
            let is_hue = self.word()?.eq_ignore_ascii_case("hue");
            if !is_hue || !is_one_of(way, &HUE_WAYS) || !is_one_of(space, &HUE_SPACES) {
                return None;
            }
        }
        self.comma()?;
        let one = self.mixed()?;
        self.comma()?;
        let other = self.mixed()?;
        // Two shares of nothing mix nothing.
        (one != Some(0.0) || other != Some(0.0)).then_some(())
    }

    /// A color of a mixture with its share, before or after it, if it has one.
    fn mixed(&mut self) -> Option<Option<f64>> {
        let start = self.at;
        if let Some(share) = self.share() {
            self.blank();
            self.color()?;
            return Some(share);
        }
        self.at = start;
        self.color()?;
        let start = self.at;
        self.blank();
        match self.peek() {
            None | Some(Token::Comma | Token::Close) => {
                self.at = start;
                Some(None)
            }
            _ => self.share(),
        }
    }

    /// A percentage from 0 to 100, which has no value when it is calculated.
    fn share(&mut self) -> Option<Option<f64>> {
        let share = self.quantity()?;
        let is_share = share
            .value
            .is_none_or(|value| (0.0..=100.0).contains(&value));
        (share.kind == Kind::Percent && is_share).then_some(share.value)
    }

    fn word(&mut self) -> Option<&'a str> {
        match self.next()? {
            Token::Word(word) => Some(word),
            _ => None,
        }
    }
}

fn kind_of(unit: &str) -> Option<Kind> {
    let unit = unit.to_ascii_lowercase();
    match unit.as_str() {
        "" => Some(Kind::Number),
        "%" => Some(Kind::Percent),
        unit if ANGLES.contains(&unit) => Some(Kind::Angle),
        unit => {
            let is_view = || {
                SIDES.iter().any(|side| {
                    unit.strip_suffix(side)
                        .is_some_and(|view| VIEWS.contains(&view))
                })
            };
            (LENGTHS.contains(&unit) || is_view()).then_some(Kind::Length)
        }
    }
}

/// The kind of a sum of two kinds, if they add up.
fn common(one: Kind, other: Kind) -> Option<Kind> {
    match (one, other) {
        _ if one == other => Some(one),
        (Kind::Length, Kind::Percent) | (Kind::Percent, Kind::Length) => Some(Kind::Length),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_name_of_css_is_a_color() {
        let names = "\
            aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue \
            blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk \
            crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki \
            darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen \
            darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue \
            dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro \
            ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo \
            ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan \
            lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen \
            lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen \
            linen magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple \
            mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred \
            midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab \
            orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip \
            peachpuff peru pink plum powderblue purple rebeccapurple red rosybrown royalblue \
            saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue \
            slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet \
            wheat white whitesmoke yellow yellowgreen";
        assert_eq!(names.split(' ').count(), 148);
        for name in names.split(' ') {
            assert!(is_color(name), "{name}");
        }
        assert!(!is_color("cyanaqua"));
    }

    #[test]
    fn a_color_is_what_css_reads_as_one() {
        for color in [
            "#f90",
            "#f908",
            "#FFF5AD",
            "#fff5ad80",
            "red",
            "RebeccaPurple",
            "transparent",
            "currentColor",
            "Canvas",
            "rgb(1, 2, 3)",
            "RGBA( 1 , 2 , 3 , .5 )",
            "rgb(1%,2%,3%,50%)",
            "rgb(1 2% none/50%)",
            "rgb(calc(1 + 2 * 3) min(1, 2) 3)",
            "hsl(120deg 50% 50%)",
            "hsl(120, 50%, 50%)",
            "hsla(.5turn, 50%, 50%, 1)",
            "hwb(none 10% 20)",
            "lab(50% -20 30 / none)",
            "oklab(.5 .1 -.1)",
            "lch(50% 30 1e2)",
            "OKLCH(70% 0.1 45)",
            "oklch(0.7 0.1 200deg / none)",
            "color(display-p3 1 0 none)",
            "color(XYZ 1 0 0 / 50%)",
            "color-mix(in srgb, red 20%, 30% rgb(1 2 3))",
            "color-mix(in lab, red 0%, blue calc(1% + 2%))",
            "color-mix(in oklch longer hue, red, light-dark(red, blue))",
            "light-dark(#fff, light-dark(red, blue))",
            "var(--brand)",
            "VAR( --brand , hsl(1 2% 3%))",
            "rgb(var(--r) 0 0)",
            "color-mix(in oklch, red, var(--brand))",
        ] {
            assert!(is_color(color), "{color}");
        }
        for text in [
            "",
            "#12345",
            "#1234567",
            "#ggg",
            "reddish",
            "red blue",
            "bogus /* var(--brand) */",
            "red/**/",
            "var(--brand) /*",
            "none",
            "12px",
            "url(#a)",
            "red\"",
            "min(1, 2)",
            "rgb(1, 2)",
            "rgb(1, 2, 3",
            "rgb(1, 2, 3))",
            "rgb(1, 2%, 3)",
            "rgb(1, 2 3)",
            "rgb(1, none, 3)",
            "rgb(1, 2, 3 / 4)",
            "rgb(1, 2, 3, 4, 5)",
            "rgb(1 2 3 4)",
            "rgb(1 2 3 / 4px)",
            "rgb(1deg 2 3)",
            "rgb(1. 2 3)",
            "hsl(1%, 2%, 3%)",
            "hsl(1, 2, 3)",
            "hsl(none, 2%, 3%)",
            "hwb(1, 2%, 3%)",
            "oklch(1 2 3 4 5)",
            "oklch(a b c)",
            "oklch(1 2deg 3)",
            "color(nowhere 1 0 0)",
            "color(srgb)",
            "color(srgb 1 0)",
            "color(1 0 0)",
            "color-mix(red, blue)",
            "color-mix(on srgb, red, blue)",
            "color-mix(in nowhere, red, blue)",
            "color-mix(in srgb longer hue, red, blue)",
            "color-mix(in oklch sideways hue, red, blue)",
            "color-mix(in oklch longer, red, blue)",
            "color-mix(in srgb, red, 20%)",
            "color-mix(in srgb, red 1% 2%, blue)",
            "color-mix(in srgb, red 101%, blue)",
            "color-mix(in srgb, red 1px, blue)",
            "color-mix(in srgb, red 0%, blue 0%)",
            "color-mix(in srgb, red), blue)",
            "light-dark(red)",
            "var(brand)",
            "var(--)",
            "var(--a b)",
            "var(--a, url(#a))",
            "var(--a))",
            "rgb(var(--a)",
        ] {
            assert!(!is_color(text), "{text}");
        }
    }

    #[test]
    fn the_other_values_are_checked_by_their_property() {
        for (check, right, wrong) in [
            (
                is_width as Check,
                &[
                    "2",
                    "+2px",
                    ".5EM",
                    "1e1px",
                    "1e-1",
                    "1Q",
                    "1lh",
                    "1vmin",
                    "1dvh",
                    "1cqi",
                    "2%",
                    "calc(1px * (2 + 1))",
                    "calc( 1px + 2% - 3em/2 )",
                    "calc(-1px)",
                    "max(1px, 1%, .1em)",
                    "clamp(1px, 2 * 1vw, 3px)",
                    "var(--w, 2px)",
                ][..],
                &[
                    "",
                    "px",
                    "-2px",
                    "2 px",
                    "2px 3px",
                    "2xx",
                    "2vq",
                    "2deg",
                    "2.",
                    "wide",
                    "inf",
                    "calc()",
                    "calc(oops)",
                    "calc(1px;)",
                    "calc(1px, 2px)",
                    "calc(1px+2px)",
                    "calc(1px + 2)",
                    "calc(1px * 2px)",
                    "calc(1px / 2px)",
                    "calc((1px)",
                    "clamp(1px, 2px)",
                    "abs(1px)",
                    "var(--w, abs(2px))",
                ][..],
            ),
            (is_length, &["-2px", "+3%"], &["--3px", "é", "1deg"]),
            (
                is_dashes,
                &["none", "5", "5 2", "5px, 2px", "calc(2px + 1px) 2px"],
                &["", "5 -2", "5,,2", "5,", "dotted", "none 5"],
            ),
            (
                is_opacity,
                &["0.5", "50%", "calc(1 / 2)"],
                &["50px", "half", "1 1"],
            ),
            (
                is_line_cap,
                &["round", "BUTT", "var(--cap, square)"],
                &["", "pointed", "round butt", "var(cap)"],
            ),
            (
                is_decoration,
                &[
                    "none",
                    "Underline",
                    "underline overline line-through",
                    "none solid",
                    "underline wavy rgb(1, 2, 3) 2px",
                    "red from-font underline",
                    "wavy underline overline red",
                    "overline 0",
                ],
                &[
                    "",
                    "under",
                    "underline url(#a)",
                    "underline underline",
                    "underline none",
                    "none underline",
                    "solid wavy",
                    "red blue",
                    "auto 2px",
                    "underline 2",
                    "underline red overline",
                    "none red none",
                    "red red",
                ],
            ),
        ] {
            for text in right {
                assert!(check(text), "{text}");
            }
            for text in wrong {
                assert!(!check(text), "{text}");
            }
        }
        for (text, size) in [("12", 12.0), ("1.5PX", 1.5), ("+1e1px", 10.0)] {
            assert_eq!(pixels(text), Some(size), "{text}");
        }
        for text in ["", "px", "12.", "12.px", "12 px", "1em", "12px 1"] {
            assert_eq!(pixels(text), None, "{text}");
        }
    }
}
