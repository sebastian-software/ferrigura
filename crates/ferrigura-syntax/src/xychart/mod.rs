//! The xychart parser: `xychart.jison` and the DB `xychartDb.ts`, ported by hand.
//! The rules and the quirks kept are in `docs/diagrams/xychart.md`.
//!
//! The text goes through the steps of `Diagram.fromText` before the scanner sees it: front matter,
//! directives, comment lines, entity encoding, and a line break. The resolved configuration
//! (`xyChart.chartOrientation` and the palette of the theme) is read before the DB is cleared. The
//! grammar then runs its DB calls in the order the reductions of the Jison parser make them, and
//! the DB's state becomes the model.

mod db;
mod scanner;

use std::borrow::Cow;

use ferrigura_model::config::effective;
use ferrigura_model::value::Value;
use ferrigura_model::xychart::XyChartDiagram;

use crate::config;
use crate::error::{ParseError, Source};
use crate::preprocess::{Visible, prepare};
use crate::text::{js_number, js_trim};

use db::XyChartDb;
use scanner::{Spanned, Token, scan};

/// The palette of the redux color theme, the theme a configuration without a shipped theme
/// resolves to. It is the fallback when the resolved configuration has no palette of its own.
const REDUX_COLOR_PALETTE: &str =
    "#FFF4DD,#FFD8B1,#FFA07A,#ECEFF1,#D6DBDF,#C3E0A8,#FFB6A4,#FFD74D,#738FA7,#FFFFF0";

/// Parses an xychart diagram and returns its model.
///
/// The error position is the first token the grammar rejects, counted from the first line of the
/// original input.
pub fn parse(raw: &str) -> Result<XyChartDiagram, ParseError> {
    let prepared = prepare(raw)?;
    let directive = config::read_prepared(&prepared, crate::detect_prepared(&prepared))?;
    parse_prepared(&prepared, &directive)
}

/// Parses a previously prepared XY chart source with its source configuration.
pub fn parse_prepared(
    prepared: &crate::preprocess::Prepared,
    directive: &Value,
) -> Result<XyChartDiagram, ParseError> {
    let resolved = effective(None, Some("xyChart"), directive);
    let orientation = resolved
        .get("xyChart")
        .and_then(|section| section.get("chartOrientation"))
        .and_then(Value::as_str);
    let palette = resolved
        .get("themeVariables")
        .and_then(|variables| variables.get("xyChart"))
        .and_then(|section| section.get("plotColorPalette"))
        .and_then(Value::as_str);
    parse_prepared_with_config(prepared, orientation, palette)
}

/// Parses a prepared XY chart with the resolved orientation and plot palette from the host.
/// A header orientation overrides the configured orientation, which defaults to vertical. The
/// palette defaults to that of the shipped light theme.
pub fn parse_prepared_with_config(
    prepared: &crate::preprocess::Prepared,
    orientation: Option<&str>,
    palette: Option<&str>,
) -> Result<XyChartDiagram, ParseError> {
    parse_prepared_with_range(prepared, orientation, palette).map(|(model, _)| model)
}

/// As [`parse_prepared_with_config`], also reporting whether the author supplied a numeric
/// y-axis range. The canonical model keeps only the resolved endpoints.
pub fn parse_prepared_with_range(
    prepared: &crate::preprocess::Prepared,
    orientation: Option<&str>,
    palette: Option<&str>,
) -> Result<(XyChartDiagram, bool), ParseError> {
    let visible = Visible::new(prepared);
    let text = visible.encoded() + "\n";
    let source = Source::new(&text, prepared.line_offset);

    let mut db = XyChartDb::new(
        orientation.unwrap_or("vertical").to_owned(),
        palette.unwrap_or(REDUX_COLOR_PALETTE),
    );
    // `Diagram.fromText` sets the front matter title before the parse; a grammar title replaces it.
    if let Some(title) = &prepared.title {
        db.set_diagram_title(title);
    }
    let tokens = scan(&text);
    let mut grammar = Grammar {
        tokens: &tokens,
        pos: 0,
        source,
        db: &mut db,
    };
    grammar.start().map_err(|error| visible.error(error))?;
    let declared = db.has_set_y;
    Ok((db.into_model(), declared))
}

/// The statements of `xychart.jison`, read from the tokens. Each reduction that calls the DB does
/// so at the point where the Jison parser would, so the DB sees the same calls in the same order.
struct Grammar<'a, 'b> {
    tokens: &'b [Spanned<'a>],
    pos: usize,
    source: Source<'a>,
    db: &'b mut XyChartDb,
}

/// The token that ends the input when the scan has run out of tokens.
const END: Token<'static> = Token::RawEof;

impl<'a> Grammar<'a, '_> {
    /// The token at the position.
    fn peek(&self) -> Token<'a> {
        self.tokens
            .get(self.pos)
            .map_or(END, |spanned| spanned.token)
    }

    /// Takes the token at the position.
    fn advance(&mut self) -> Token<'a> {
        let token = self.peek();
        self.pos += 1;
        token
    }

    /// An error at the token at the position.
    fn error(&self, message: &str) -> ParseError {
        let offset = self
            .tokens
            .get(self.pos)
            .map_or(self.source.text().len(), |spanned| spanned.start);
        self.source.error(offset, message)
    }

    /// `start: eol start | XYCHART chartConfig start | XYCHART start | document`.
    fn start(&mut self) -> Result<(), ParseError> {
        loop {
            match self.peek() {
                Token::Newline | Token::Semi | Token::Eof => self.pos += 1,
                Token::XyChart => {
                    self.pos += 1;
                    if let Token::ChartOrientation(word) = self.peek() {
                        self.pos += 1;
                        self.db.set_orientation(word);
                    }
                }
                _ => break,
            }
        }
        self.document()
    }

    /// `document: /* empty */ | document statement`, with the `eol` that follows each statement.
    fn document(&mut self) -> Result<(), ParseError> {
        while !matches!(self.peek(), Token::RawEof) {
            self.statement()?;
            while matches!(self.peek(), Token::Newline | Token::Semi | Token::Eof) {
                self.pos += 1;
            }
        }
        Ok(())
    }

    /// `statement`: a title, an axis, a plot, or an accessibility statement.
    fn statement(&mut self) -> Result<(), ParseError> {
        match self.advance() {
            Token::Title => {
                let Some(text) = self.text() else {
                    return Err(self.error("expected the title text"));
                };
                self.db.set_diagram_title(js_trim(&text));
            }
            Token::XAxis => self.x_axis()?,
            Token::YAxis => self.y_axis()?,
            Token::Line => {
                let title = self.text().unwrap_or_default();
                let points = self.plot_data()?;
                self.db.set_line_data(&title, &points);
            }
            Token::Bar => {
                let title = self.text().unwrap_or_default();
                let points = self.plot_data()?;
                self.db.set_bar_data(&title, &points);
            }
            Token::AccTitle => match self.advance() {
                Token::AccTitleValue(value) => self.db.set_acc_title(js_trim(value)),
                _ => return Err(self.error("expected the accessible title")),
            },
            Token::AccDescr => match self.advance() {
                Token::AccDescrValue(value) => self.db.set_acc_description(js_trim(value)),
                _ => return Err(self.error("expected the accessible description")),
            },
            Token::AccDescrMultiValue(value) => self.db.set_acc_description(js_trim(value)),
            _ => return Err(self.error("expected a statement")),
        }
        Ok(())
    }

    /// `text: alphaNum | STR | MD_STR`. As in Mermaid 13 (#683, and Mermaid 12's fix #8575), the
    /// words of `alphaNum` join with one space where blanks separated them and with none where
    /// they touched, so `title Sales Report` reads `Sales Report` and `R&D-2024` stays as written.
    /// Markdown never occurs.
    fn text(&mut self) -> Option<Cow<'a, str>> {
        match self.peek() {
            Token::Str(text) => {
                self.pos += 1;
                Some(Cow::Borrowed(text))
            }
            Token::AlphaNum(_) => {
                let mut joined = Cow::Borrowed("");
                let mut end: Option<usize> = None;
                while let Some(&Spanned {
                    token: Token::AlphaNum(word),
                    start,
                }) = self.tokens.get(self.pos)
                {
                    if end.is_some_and(|end| start > end) {
                        joined.to_mut().push(' ');
                    }
                    joined += word;
                    end = Some(start + word.len());
                    self.pos += 1;
                }
                Some(joined)
            }
            _ => None,
        }
    }

    /// `parseXAxis: text | text xAxisData | xAxisData`. The axis data is read first, and the title
    /// is set after it, as the reductions order them.
    fn x_axis(&mut self) -> Result<(), ParseError> {
        let title = self.text();
        match self.peek() {
            Token::SquareBracesStart => {
                let categories = self.band_data()?;
                self.db.set_x_axis_band(&categories);
                self.db.set_x_axis_title(title.as_deref().unwrap_or(""));
            }
            Token::NumberWithDecimal(_) => {
                let (min, max) = self.range()?;
                self.db.set_x_axis_range(min, max);
                self.db.set_x_axis_title(title.as_deref().unwrap_or(""));
            }
            _ => match title {
                Some(title) => self.db.set_x_axis_title(&title),
                None => return Err(self.error("expected the x-axis title or data")),
            },
        }
        Ok(())
    }

    /// `parseYAxis: text | text yAxisData | yAxisData`, as `x_axis`, with a range only.
    fn y_axis(&mut self) -> Result<(), ParseError> {
        let title = self.text();
        match self.peek() {
            Token::NumberWithDecimal(_) => {
                let (min, max) = self.range()?;
                self.db.set_y_axis_range(min, max);
                self.db.set_y_axis_title(title.as_deref().unwrap_or(""));
            }
            _ => match title {
                Some(title) => self.db.set_y_axis_title(&title),
                None => return Err(self.error("expected the y-axis title or range")),
            },
        }
        Ok(())
    }

    /// `NUMBER_WITH_DECIMAL ARROW_DELIMITER NUMBER_WITH_DECIMAL`, the range of an axis.
    fn range(&mut self) -> Result<(f64, f64), ParseError> {
        let first = self.number()?;
        if !matches!(self.advance(), Token::ArrowDelimiter) {
            return Err(self.error("expected '-->'"));
        }
        let second = self.number()?;
        Ok((first, second))
    }

    /// One `NUMBER_WITH_DECIMAL`, as `Number()` reads it.
    fn number(&mut self) -> Result<f64, ParseError> {
        match self.advance() {
            Token::NumberWithDecimal(text) => Ok(js_number(text)),
            _ => Err(self.error("expected a number")),
        }
    }

    /// `bandData: [ commaSeparatedTexts ]`, the categories in order.
    fn band_data(&mut self) -> Result<Vec<Cow<'a, str>>, ParseError> {
        if !matches!(self.advance(), Token::SquareBracesStart) {
            return Err(self.error("expected '['"));
        }
        let mut categories = Vec::new();
        loop {
            let Some(category) = self.text() else {
                return Err(self.error("expected a category"));
            };
            categories.push(category);
            if !matches!(self.peek(), Token::Comma) {
                break;
            }
            self.pos += 1;
        }
        if !matches!(self.advance(), Token::SquareBracesEnd) {
            return Err(self.error("expected ']'"));
        }
        Ok(categories)
    }

    /// `plotData: [ dataPoints ]`: each point is a number with an optional label. The points are
    /// returned as their values and labels, the labels raw.
    fn plot_data(&mut self) -> Result<Vec<(f64, &'a str)>, ParseError> {
        if !matches!(self.advance(), Token::SquareBracesStart) {
            return Err(self.error("expected '['"));
        }
        let mut points = Vec::new();
        loop {
            let value = self.number()?;
            let label = match self.peek() {
                Token::Str(label) => {
                    self.pos += 1;
                    label
                }
                _ => "",
            };
            points.push((value, label));
            if !matches!(self.peek(), Token::Comma) {
                break;
            }
            self.pos += 1;
        }
        if !matches!(self.advance(), Token::SquareBracesEnd) {
            return Err(self.error("expected ']'"));
        }
        Ok(points)
    }
}
