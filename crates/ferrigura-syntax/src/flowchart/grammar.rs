//! The flowchart grammar of `flow.jison` as recursive descent over the scanner's tokens. Every
//! production of the grammar has a function here, named after it; the DB calls happen where the
//! grammar's actions run, in the same order (see `docs/diagrams/flowchart.md#parsing`).
//!
//! Every construct of `flow.jison` is parsed into the model; the interactions and the shape data
//! go through the DB as the reference's actions give them.

use std::borrow::Cow;

use ferrigura_model::flowchart::{FlowchartDiagram, LabelType};

use super::db::{BodyItem, Db, DbError, FlowText, LinkData, LinkPosition};
use super::scanner::{Kind, Token};
use super::{FlowchartError, Options, SecurityLevel};
use crate::embed::{Bodies, Body, Host};
use crate::error::Source;

/// What a statement gives its enclosing document: the grammar's value of the statement.
enum Statement {
    /// The node ids of a vertex statement, in the order the grammar gives them.
    Nodes(Vec<String>),
    /// The id of a subgraph.
    Subgraph(String),
    /// A direction statement.
    Dir(String),
    /// An accessibility value, which the grammar returns as a string.
    Str(String),
}

/// The DB's view of an arrow: its type, stroke and length.
struct LinkInfo {
    edge_type: &'static str,
    stroke: &'static str,
    length: Option<u32>,
}

/// The deepest subgraph nesting that the flowchart parser allows.
const MAX_DEPTH: usize = 128;

pub(crate) struct Parser<'a> {
    source: Source<'a>,
    tokens: Vec<Token<'a>>,
    pos: usize,
    depth: usize,
    db: Db,
    bodies: Bodies<'a>,
}

/// Parses the prepared flowchart text: the header, the document, and the DB's model.
pub(crate) fn parse_text(
    text: &str,
    line_offset: usize,
    title: String,
    blocks: Option<&[Body]>,
    options: Options,
    security_level: SecurityLevel,
) -> Result<(FlowchartDiagram, Vec<String>), FlowchartError> {
    let source = Source::new(text, line_offset);
    let tokens = super::scanner::tokenize(text, &super::scanner::FLOWCHART)
        .map_err(|error| FlowchartError::Syntax(source.error(error.offset, error.message())))?;
    let mut parser = Parser {
        source,
        tokens,
        pos: 0,
        depth: 0,
        db: Db::new(options, security_level),
        bodies: Bodies::new(Host::Flowchart, blocks, source),
    };
    parser.graph_config()?;
    parser.document(false)?;
    Ok(parser.db.into_model(title))
}

/// The kinds that make up an id: `idStringToken`.
fn is_id_token(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Num
            | Kind::NodeString
            | Kind::Down
            | Kind::Minus
            | Kind::Default
            | Kind::Comma
            | Kind::Colon
            | Kind::Amp
            | Kind::Brkt
            | Kind::Mult
            | Kind::UnicodeText
    )
}

/// Whether a node statement that starts with `id` reads all of it as the id.
pub(crate) fn reads_id(id: &str) -> bool {
    let statement = format!("{id} --> x");
    let tokens = super::scanner::tokenize(&statement, &super::scanner::FLOWCHART);
    tokens.is_ok_and(|tokens| {
        let ids = tokens.iter().take_while(|token| is_id_token(token.kind));
        ids.map(|token| token.value.len()).sum::<usize>() == id.len()
    })
}

/// The kinds that make up an alphanumeric word: `alphaNumToken`.
fn is_alpha_num_token(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Num
            | Kind::UnicodeText
            | Kind::NodeString
            | Kind::Dir
            | Kind::Down
            | Kind::Minus
            | Kind::Comma
            | Kind::Colon
            | Kind::Amp
            | Kind::Brkt
            | Kind::Mult
    )
}

/// The kinds that make up a label without tags: `textNoTagsToken`.
fn is_text_no_tags_token(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Num
            | Kind::NodeString
            | Kind::Space
            | Kind::Minus
            | Kind::Amp
            | Kind::UnicodeText
            | Kind::Colon
            | Kind::Mult
            | Kind::Brkt
            | Kind::Style
            | Kind::LinkStyle
            | Kind::ClassDef
            | Kind::Class
            | Kind::Click
            | Kind::Graph
            | Kind::Dir
            | Kind::Subgraph
            | Kind::End
            | Kind::Down
            | Kind::Up
            | Kind::StartLink
    )
}

impl<'a> Parser<'a> {
    fn kind(&self) -> Kind {
        self.tokens
            .get(self.pos)
            .map_or(Kind::Eof, |token| token.kind)
    }

    fn offset(&self) -> usize {
        self.tokens
            .get(self.pos)
            .map_or(self.source.text().len(), |token| token.start)
    }

    /// Consumes the next token and returns it; the end of the input yields an empty end token.
    fn take(&mut self) -> Token<'a> {
        let token = self.tokens.get(self.pos).cloned().unwrap_or(Token {
            kind: Kind::Eof,
            value: Cow::Borrowed(""),
            start: self.source.text().len(),
        });
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        token
    }

    fn syntax<T>(&self, message: impl Into<String>) -> Result<T, FlowchartError> {
        Err(FlowchartError::Syntax(
            self.source.error(self.offset(), message),
        ))
    }

    fn expect(&mut self, kind: Kind, what: &str) -> Result<Token<'a>, FlowchartError> {
        if self.kind() == kind {
            Ok(self.take())
        } else {
            self.syntax(format!("expected {what}"))
        }
    }

    fn db<T>(&self, result: Result<T, DbError>) -> Result<T, FlowchartError> {
        result.or_else(|DbError(message)| self.syntax(message))
    }

    fn descend<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, FlowchartError>,
    ) -> Result<T, FlowchartError> {
        if self.depth >= MAX_DEPTH {
            return self.syntax(format!(
                "the nesting is deeper than the {MAX_DEPTH} levels the parser allows"
            ));
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    /// `graphConfig`: leading blanks, then `graph` with a direction, or with none. The DB gets the
    /// direction when the header is complete.
    fn graph_config(&mut self) -> Result<(), FlowchartError> {
        while matches!(self.kind(), Kind::Space | Kind::Newline) {
            self.take();
        }
        self.expect(Kind::Graph, "'graph', 'flowchart' or 'swimlane-beta'")?;
        match self.kind() {
            Kind::NoDir => {
                self.take();
                self.db.set_direction("TB");
            }
            Kind::Dir => {
                let dir = self.take();
                self.db.set_direction(&dir.value);
                self.first_stmt_separator()?;
            }
            _ => return self.syntax("expected a direction after 'graph'"),
        }
        Ok(())
    }

    /// `FirstStmtSeparator: SEMI | NEWLINE | spaceList NEWLINE`.
    fn first_stmt_separator(&mut self) -> Result<(), FlowchartError> {
        match self.kind() {
            Kind::Semi | Kind::Newline => {
                self.take();
                Ok(())
            }
            Kind::Space => {
                while self.kind() == Kind::Space {
                    self.take();
                }
                self.expect(Kind::Newline, "the end of the header line")?;
                Ok(())
            }
            _ => self.syntax("expected the end of the header line"),
        }
    }

    /// `document`: lines until the end of the input, or until `end` in a subgraph. The items it
    /// returns are what the subgraph's list holds; at the top level they are not used.
    fn document(&mut self, in_subgraph: bool) -> Result<Vec<BodyItem>, FlowchartError> {
        let mut items = Vec::new();
        loop {
            match self.kind() {
                Kind::Eof => {
                    if in_subgraph {
                        return self.syntax("expected 'end' to close the subgraph");
                    }
                    return Ok(items);
                }
                Kind::End => {
                    if in_subgraph {
                        return Ok(items);
                    }
                    return self.syntax("'end' without a subgraph");
                }
                Kind::Newline | Kind::Space => {
                    self.take();
                }
                Kind::Semi => {
                    self.take();
                    // A lone `;` is a line whose value is the `;` itself.
                    items.push(BodyItem::Str(String::from(";")));
                }
                _ => match self.statement()? {
                    Statement::Nodes(nodes) => {
                        items.extend(nodes.into_iter().map(BodyItem::Str));
                    }
                    Statement::Subgraph(id) => items.push(BodyItem::Str(id)),
                    Statement::Dir(dir) => items.push(BodyItem::Dir(dir)),
                    Statement::Str(text) => items.push(BodyItem::Str(text)),
                },
            }
        }
    }

    /// `statement`: a vertex statement with its separator, a subgraph, a direction, or an
    /// accessibility line.
    fn statement(&mut self) -> Result<Statement, FlowchartError> {
        match self.kind() {
            Kind::Block => self.block(),
            Kind::Subgraph => self.subgraph(),
            Kind::DirectionTb => self.direction("TB"),
            Kind::DirectionBt => self.direction("BT"),
            Kind::DirectionRl => self.direction("RL"),
            Kind::DirectionLr => self.direction("LR"),
            Kind::DirectionTd => self.direction("TD"),
            Kind::AccTitle => {
                self.take();
                let value = self.expect(Kind::AccTitleValue, "the accessible title")?;
                let text = crate::text::js_trim(&value.value).to_owned();
                self.db.set_acc_title(&text);
                Ok(Statement::Str(text))
            }
            Kind::AccDescr => {
                self.take();
                let value = self.expect(Kind::AccDescrValue, "the accessible description")?;
                let text = crate::text::js_trim(&value.value).to_owned();
                self.db.set_acc_description(&text);
                Ok(Statement::Str(text))
            }
            Kind::AccDescrMultiValue => {
                let value = self.take();
                let text = crate::text::js_trim(&value.value).to_owned();
                self.db.set_acc_description(&text);
                Ok(Statement::Str(text))
            }
            Kind::Style => {
                self.style_statement()?;
                self.separator()?;
                Ok(Statement::Nodes(Vec::new()))
            }
            Kind::LinkStyle => {
                self.link_style_statement()?;
                self.separator()?;
                Ok(Statement::Nodes(Vec::new()))
            }
            Kind::ClassDef => {
                self.class_def_statement()?;
                self.separator()?;
                Ok(Statement::Nodes(Vec::new()))
            }
            Kind::Class => {
                self.class_statement()?;
                self.separator()?;
                Ok(Statement::Nodes(Vec::new()))
            }
            Kind::Click => {
                self.click_statement()?;
                self.separator()?;
                Ok(Statement::Nodes(Vec::new()))
            }
            _ => {
                let nodes = self.vertex_statement()?;
                self.separator()?;
                Ok(Statement::Nodes(nodes))
            }
        }
    }

    /// An embedded diagram, which makes the node of its id.
    fn block(&mut self) -> Result<Statement, FlowchartError> {
        let token = &self.tokens[self.pos];
        let block = self.bodies.block(&token.value, token.start);
        let block = block
            .map_err(|message| FlowchartError::Syntax(self.source.error(token.start, message)))?;
        let id = block.id.clone();
        let added = self.db.add_block(block);
        self.db(added)?;
        self.take();
        while self.kind() == Kind::Space {
            self.take();
        }
        self.separator()?;
        Ok(Statement::Nodes(vec![id]))
    }

    /// `direction`: the statement only; it has no separator of its own.
    fn direction(&mut self, dir: &str) -> Result<Statement, FlowchartError> {
        self.take();
        Ok(Statement::Dir(dir.to_owned()))
    }

    /// `separator: NEWLINE | SEMI | EOF`; the end of the input is left for the document.
    fn separator(&mut self) -> Result<(), FlowchartError> {
        match self.kind() {
            Kind::Newline | Kind::Semi => {
                self.take();
                Ok(())
            }
            Kind::Eof => Ok(()),
            _ => self.syntax("expected the end of the statement"),
        }
    }

    /// `subgraph`, in its three forms: with an id and a bracketed title, with a title that is
    /// also the id, and without either, which the reference rejects.
    fn subgraph(&mut self) -> Result<Statement, FlowchartError> {
        self.descend(|parser| parser.subgraph_body())
    }

    fn subgraph_body(&mut self) -> Result<Statement, FlowchartError> {
        let start = self.offset();
        self.take();
        let id: String;
        let id_is_title: bool;
        let title: FlowText;
        match self.kind() {
            Kind::Space => {
                self.take();
                let (text, label_type) = self.text_no_tags()?;
                if self.kind() == Kind::Sqs {
                    self.take();
                    let bracketed = self.text()?;
                    self.expect(Kind::Sqe, "']' after the subgraph title")?;
                    self.separator()?;
                    id = text;
                    id_is_title = false;
                    title = bracketed;
                } else {
                    self.separator()?;
                    id = text.clone();
                    id_is_title = true;
                    title = FlowText { text, label_type };
                }
            }
            Kind::Newline | Kind::Semi | Kind::Eof => {
                self.separator()?;
                let body = self.document(true)?;
                self.expect(Kind::End, "'end'")?;
                let subgraph_id = self.db.add_subgraph(
                    None,
                    false,
                    &FlowText {
                        text: String::new(),
                        label_type: LabelType::Text,
                    },
                    &body,
                );
                return Ok(Statement::Subgraph(subgraph_id));
            }
            _ => return self.syntax("expected a subgraph id or title"),
        }
        let body = self.document(true)?;
        self.expect(Kind::End, "'end'")?;
        let subgraph_id = self.db.add_subgraph(Some(&id), id_is_title, &title, &body);
        self.db
            .check_subgraph(&subgraph_id)
            .map_err(|DbError(message)| {
                FlowchartError::Syntax(self.source.error(start, message))
            })?;
        Ok(Statement::Subgraph(subgraph_id))
    }

    /// `vertexStatement`: a chain of node groups joined by links. The DB gets each vertex when
    /// its node reduces, and each link after the node that follows it; the returned ids are in the
    /// grammar's order, in which each chain step puts its nodes in front.
    fn vertex_statement(&mut self) -> Result<Vec<String>, FlowchartError> {
        let mut previous = self.node_group()?;
        let mut chunks = Vec::new();
        while matches!(self.kind(), Kind::Link | Kind::StartLink | Kind::LinkId) {
            let link = self.link()?;
            let group = self.node_group()?;
            let added = self.db.add_link(&previous, &group, &link);
            self.db(added)?;
            chunks.push(std::mem::replace(&mut previous, group));
        }
        chunks.push(previous);
        Ok(chunks.into_iter().rev().flatten().collect())
    }

    /// The shape data of a vertex: `addVertex` with the metadata, for the last node of the group.
    fn add_shape_data(&mut self, group: &[String], shape: &str) -> Result<(), FlowchartError> {
        let last = group.last().cloned().unwrap_or_default();
        let added = self
            .db
            .add_vertex(&last, None, None, None, None, Some(shape));
        self.db(added)
    }

    /// `shapeData`: the text of one or more shape data tokens, joined as written.
    fn shape_data(&mut self) -> String {
        let mut text = String::new();
        while self.kind() == Kind::ShapeData {
            text.push_str(&self.take().value);
        }
        text
    }

    /// `node` and `withShape`: styled vertices joined by `&`, with optional shape data.
    /// Before an `&`, the grammar applies the metadata after reading the next vertex.
    fn node_group(&mut self) -> Result<Vec<String>, FlowchartError> {
        let mut group = vec![self.styled_vertex()?];
        loop {
            if self.kind() == Kind::Space && self.kind_at(1) == Kind::ShapeData {
                self.take();
            }
            let shape = (self.kind() == Kind::ShapeData).then(|| self.shape_data());
            let spaced = self.kind() == Kind::Space;
            while self.kind() == Kind::Space {
                self.take();
            }
            let next = if spaced && self.kind() == Kind::Amp {
                self.take();
                self.expect(Kind::Space, "a space after '&'")?;
                while self.kind() == Kind::Space {
                    self.take();
                }
                Some(self.styled_vertex()?)
            } else {
                None
            };
            if let Some(shape) = shape {
                self.add_shape_data(&group, &shape)?;
            }
            let Some(next) = next else {
                return Ok(group);
            };
            group.push(next);
        }
    }

    /// `styledVertex: vertex | vertex STYLE_SEPARATOR idString`.
    fn styled_vertex(&mut self) -> Result<String, FlowchartError> {
        let id = self.vertex()?;
        if self.kind() == Kind::StyleSeparator {
            self.take();
            let class = self.id_string()?;
            self.db.set_class(&id, &class);
        }
        Ok(id)
    }

    /// `clickStatement`: the id the `click` state gave, then a callback, a link, or an alphanumeric
    /// id as a callback, with an optional tooltip and an optional link target. The DB calls keep the
    /// order of the grammar's actions: the link (or the callback's classes) first, then the tooltip.
    fn click_statement(&mut self) -> Result<(), FlowchartError> {
        let ids = self.take().value;
        match self.kind() {
            Kind::CallbackName => {
                self.take();
                if self.kind() == Kind::CallbackArgs {
                    self.take();
                }
                self.db.set_click_event(&ids);
                self.optional_tooltip(&ids);
            }
            Kind::Href | Kind::Str => {
                if self.kind() == Kind::Href {
                    self.take();
                }
                let link = self.expect(Kind::Str, "a link in quotes")?.value;
                let mut tooltip = None;
                let mut target = None;
                if self.kind() == Kind::Space && self.kind_at(1) == Kind::Str {
                    self.take();
                    tooltip = Some(self.take().value);
                }
                if self.kind() == Kind::Space && self.kind_at(1) == Kind::LinkTarget {
                    self.take();
                    target = Some(self.take().value);
                }
                self.db.set_link(&ids, &link, target.as_deref());
                if let Some(tooltip) = tooltip {
                    self.db.set_tooltip(&ids, &tooltip);
                }
            }
            kind if is_alpha_num_token(kind) => {
                self.alpha_num()?;
                self.db.set_click_event(&ids);
                self.optional_tooltip(&ids);
            }
            _ => return self.syntax("expected a callback or a link after 'click'"),
        }
        Ok(())
    }

    /// `SPACE STR` after a callback: the tooltip.
    fn optional_tooltip(&mut self, ids: &str) {
        if self.kind() == Kind::Space && self.kind_at(1) == Kind::Str {
            self.take();
            let tooltip = self.take().value;
            self.db.set_tooltip(ids, &tooltip);
        }
    }

    /// The token at `offset` past the next one; the end of the input yields `Eof`.
    fn kind_at(&self, offset: usize) -> Kind {
        self.tokens
            .get(self.pos + offset)
            .map_or(Kind::Eof, |token| token.kind)
    }

    /// `styleStatement: STYLE SPACE idString SPACE stylesOpt`: the vertex gets the styles, and is
    /// made if it does not exist.
    fn style_statement(&mut self) -> Result<(), FlowchartError> {
        self.take();
        self.expect(Kind::Space, "a space after 'style'")?;
        let id = self.id_string()?;
        self.expect(Kind::Space, "a space after the node id")?;
        let styles = self.styles_opt()?;
        let added = self
            .db
            .add_vertex(&id, None, None, Some(&styles), None, None);
        self.db(added)
    }

    /// `classDefStatement: CLASSDEF SPACE idString SPACE stylesOpt`.
    fn class_def_statement(&mut self) -> Result<(), FlowchartError> {
        self.take();
        self.expect(Kind::Space, "a space after 'classDef'")?;
        let id = self.id_string()?;
        self.expect(Kind::Space, "a space after the class name")?;
        let styles = self.styles_opt()?;
        self.db.add_class(&id, &styles);
        Ok(())
    }

    /// `classStatement: CLASS SPACE idString SPACE idString`.
    fn class_statement(&mut self) -> Result<(), FlowchartError> {
        self.take();
        self.expect(Kind::Space, "a space after 'class'")?;
        let vertices = self.id_string()?;
        self.expect(Kind::Space, "a space after the node ids")?;
        let class = self.id_string()?;
        self.db.set_class(&vertices, &class);
        Ok(())
    }

    /// `linkStyleStatement`: the styles, or the interpolation, or both, of the default or of the
    /// edges at the given indices.
    fn link_style_statement(&mut self) -> Result<(), FlowchartError> {
        self.take();
        self.expect(Kind::Space, "a space after 'linkStyle'")?;
        let positions = if self.kind() == Kind::Default {
            self.take();
            vec![LinkPosition::Default]
        } else {
            self.num_list()?
        };
        self.expect(Kind::Space, "a space after the positions")?;
        if self.kind() == Kind::Interpolate {
            self.take();
            self.expect(Kind::Space, "a space after 'interpolate'")?;
            let interpolate = self.alpha_num()?;
            let added = self.db.update_link_interpolate(&positions, &interpolate);
            self.db(added)?;
            if self.kind() == Kind::Space {
                self.take();
                let styles = self.styles_opt()?;
                let added = self.db.update_link(&positions, &styles);
                self.db(added)?;
            }
            return Ok(());
        }
        let styles = self.styles_opt()?;
        let added = self.db.update_link(&positions, &styles);
        self.db(added)
    }

    /// `numList: NUM (COMMA NUM)*`, as the indices of `linkStyle`.
    fn num_list(&mut self) -> Result<Vec<LinkPosition>, FlowchartError> {
        let mut positions = vec![LinkPosition::Index(
            self.expect(Kind::Num, "a number")?.value.into_owned(),
        )];
        while self.kind() == Kind::Comma {
            self.take();
            positions.push(LinkPosition::Index(
                self.expect(Kind::Num, "a number")?.value.into_owned(),
            ));
        }
        Ok(positions)
    }

    /// `stylesOpt: style (COMMA style)*`.
    fn styles_opt(&mut self) -> Result<Vec<String>, FlowchartError> {
        let mut styles = vec![self.style()?];
        while self.kind() == Kind::Comma {
            self.take();
            styles.push(self.style()?);
        }
        Ok(styles)
    }

    /// `style: styleComponent+`, the components joined as written.
    fn style(&mut self) -> Result<String, FlowchartError> {
        let mut style = String::new();
        while matches!(
            self.kind(),
            Kind::Num | Kind::NodeString | Kind::Colon | Kind::Space | Kind::Brkt | Kind::Style
        ) {
            style.push_str(&self.take().value);
        }
        if style.is_empty() {
            return self.syntax("expected a style");
        }
        Ok(style)
    }

    /// `alphaNum`: one or more of the tokens of an alphanumeric word, joined as written.
    fn alpha_num(&mut self) -> Result<String, FlowchartError> {
        let mut text = String::new();
        while is_alpha_num_token(self.kind()) {
            text.push_str(&self.take().value);
        }
        if text.is_empty() {
            return self.syntax("expected a word");
        }
        Ok(text)
    }

    /// `vertex`: an id with its shape, or a bare id. The DB's `addVertex` is called once the
    /// shape's closing token is read.
    fn vertex(&mut self) -> Result<String, FlowchartError> {
        let id = self.id_string()?;
        let (text, shape) = match self.kind() {
            Kind::Sqs => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::Sqe, "']'")?;
                (Some(text), Some("square"))
            }
            Kind::DoubleCircleStart => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::DoubleCircleEnd, "')))'")?;
                (Some(text), Some("doublecircle"))
            }
            Kind::Ps => {
                self.take();
                if self.kind() == Kind::Ps {
                    self.take();
                    let text = self.text()?;
                    self.expect(Kind::Pe, "')'")?;
                    self.expect(Kind::Pe, "')'")?;
                    (Some(text), Some("circle"))
                } else {
                    let text = self.text()?;
                    self.expect(Kind::Pe, "')'")?;
                    (Some(text), Some("round"))
                }
            }
            Kind::EllipseStart => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::EllipseEnd, "'-)'")?;
                (Some(text), Some("ellipse"))
            }
            Kind::StadiumStart => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::StadiumEnd, "'])'")?;
                (Some(text), Some("stadium"))
            }
            Kind::SubroutineStart => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::SubroutineEnd, "']]'")?;
                (Some(text), Some("subroutine"))
            }
            Kind::VertexWithPropsStart => {
                self.take();
                let field = self.expect(Kind::NodeString, "a property name")?;
                self.expect(Kind::Colon, "':'")?;
                let value = self.expect(Kind::NodeString, "a property value")?;
                self.expect(Kind::Pipe, "'|'")?;
                let text = self.text()?;
                self.expect(Kind::Sqe, "']'")?;
                let props = Some((field.value.into_owned(), value.value.into_owned()));
                let added = self
                    .db
                    .add_vertex(&id, Some(text), Some("rect"), None, props, None);
                self.db(added)?;
                return Ok(id);
            }
            Kind::CylinderStart => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::CylinderEnd, "')]'")?;
                (Some(text), Some("cylinder"))
            }
            Kind::DiamondStart => {
                self.take();
                if self.kind() == Kind::DiamondStart {
                    self.take();
                    let text = self.text()?;
                    self.expect(Kind::DiamondStop, "'}'")?;
                    self.expect(Kind::DiamondStop, "'}}'")?;
                    (Some(text), Some("hexagon"))
                } else {
                    let text = self.text()?;
                    self.expect(Kind::DiamondStop, "'}'")?;
                    (Some(text), Some("diamond"))
                }
            }
            Kind::TagEnd => {
                self.take();
                let text = self.text()?;
                self.expect(Kind::Sqe, "']'")?;
                (Some(text), Some("odd"))
            }
            Kind::TrapStart => {
                self.take();
                let text = self.text()?;
                match self.kind() {
                    Kind::TrapEnd => {
                        self.take();
                        (Some(text), Some("trapezoid"))
                    }
                    Kind::InvTrapEnd => {
                        self.take();
                        (Some(text), Some("lean_right"))
                    }
                    _ => return self.syntax("expected the end of a trapezoid"),
                }
            }
            Kind::InvTrapStart => {
                self.take();
                let text = self.text()?;
                match self.kind() {
                    Kind::InvTrapEnd => {
                        self.take();
                        (Some(text), Some("inv_trapezoid"))
                    }
                    Kind::TrapEnd => {
                        self.take();
                        (Some(text), Some("lean_left"))
                    }
                    _ => return self.syntax("expected the end of a trapezoid"),
                }
            }
            _ => (None, None),
        };
        let added = self.db.add_vertex(&id, text, shape, None, None, None);
        self.db(added)?;
        Ok(id)
    }

    /// `idString`: one or more id tokens, joined as written.
    fn id_string(&mut self) -> Result<String, FlowchartError> {
        if !is_id_token(self.kind()) {
            return self.syntax("expected a node id");
        }
        let mut id = String::new();
        while is_id_token(self.kind()) {
            id.push_str(&self.take().value);
        }
        Ok(id)
    }

    /// `text`: a run of text, or a string or Markdown string followed by text.
    fn text(&mut self) -> Result<FlowText, FlowchartError> {
        let (mut text, label_type) = match self.kind() {
            Kind::Text => (self.take().value.into_owned(), LabelType::Text),
            Kind::Str => (self.take().value.into_owned(), LabelType::String),
            Kind::MdStr => (self.take().value.into_owned(), LabelType::Markdown),
            _ => return self.syntax("expected text"),
        };
        while self.kind() == Kind::Text {
            text.push_str(&self.take().value);
        }
        Ok(FlowText { text, label_type })
    }

    /// `textNoTags`: text without tags, as subgraph titles take it. A plain string here is text.
    fn text_no_tags(&mut self) -> Result<(String, LabelType), FlowchartError> {
        let (mut text, label_type) = match self.kind() {
            Kind::Str => (self.take().value.into_owned(), LabelType::Text),
            Kind::MdStr => (self.take().value.into_owned(), LabelType::Markdown),
            kind if is_text_no_tags_token(kind) => {
                (self.take().value.into_owned(), LabelType::Text)
            }
            _ => return self.syntax("expected a subgraph id or title"),
        };
        while is_text_no_tags_token(self.kind()) {
            text.push_str(&self.take().value);
        }
        Ok((text, label_type))
    }

    /// `edgeText`: the text of a link written between its start and end.
    fn edge_text(&mut self) -> Result<FlowText, FlowchartError> {
        let (mut text, label_type) = match self.kind() {
            Kind::EdgeText => (self.take().value.into_owned(), LabelType::Text),
            Kind::Str => (self.take().value.into_owned(), LabelType::String),
            Kind::MdStr => (self.take().value.into_owned(), LabelType::Markdown),
            _ => return self.syntax("expected the text of a link"),
        };
        while self.kind() == Kind::EdgeText {
            text.push_str(&self.take().value);
        }
        Ok(FlowText { text, label_type })
    }

    /// `link`: a link with its arrow and optional text, or a link whose text is between its start
    /// and end. The text in pipes is `arrowText`; a space after it belongs to the link.
    fn link(&mut self) -> Result<LinkData, FlowchartError> {
        let id = if self.kind() == Kind::LinkId {
            Some(self.take().value.into_owned())
        } else {
            None
        };
        match self.kind() {
            Kind::Link => {
                let link = self.take();
                let info = destruct_link(&link.value, None);
                let text = if self.kind() == Kind::Pipe {
                    let text = self.arrow_text()?;
                    if self.kind() == Kind::Space {
                        self.take();
                    }
                    Some(text)
                } else {
                    None
                };
                Ok(link_data(info, text, id))
            }
            Kind::StartLink => {
                let start = self.take();
                let text = self.edge_text()?;
                let end = self.expect(Kind::Link, "the end of the link")?;
                let info = destruct_link(&end.value, Some(&start.value));
                Ok(link_data(info, Some(text), id))
            }
            _ => self.syntax("expected a link"),
        }
    }

    /// `arrowText: PIPE text PIPE`.
    fn arrow_text(&mut self) -> Result<FlowText, FlowchartError> {
        self.expect(Kind::Pipe, "'|'")?;
        let text = self.text()?;
        self.expect(Kind::Pipe, "'|'")?;
        Ok(text)
    }
}

fn link_data(info: LinkInfo, text: Option<FlowText>, id: Option<String>) -> LinkData {
    LinkData {
        edge_type: info.edge_type,
        stroke: info.stroke,
        length: info.length,
        text,
        id,
    }
}

/// `destructEndLink`: the arrow at the end of a link, its stroke and its length.
fn destruct_end_link(text: &str) -> LinkInfo {
    let trimmed = crate::text::js_trim(text);
    let mut line = trimmed.get(..trimmed.len().saturating_sub(1)).unwrap_or("");
    let last = trimmed.chars().last();
    let mut edge_type = "arrow_open";
    match last {
        Some('x') => {
            edge_type = "arrow_cross";
            if trimmed.starts_with('x') {
                edge_type = doubled(edge_type);
                line = line.get(1..).unwrap_or("");
            }
        }
        Some('>') => {
            edge_type = "arrow_point";
            if trimmed.starts_with('<') {
                edge_type = doubled(edge_type);
                line = line.get(1..).unwrap_or("");
            }
        }
        Some('o') => {
            edge_type = "arrow_circle";
            if trimmed.starts_with('o') {
                edge_type = doubled(edge_type);
                line = line.get(1..).unwrap_or("");
            }
        }
        _ => {}
    }
    let mut stroke = "normal";
    let mut length = line.chars().count() as i64 - 1;
    if line.starts_with('=') {
        stroke = "thick";
    }
    if line.starts_with('~') {
        stroke = "invisible";
    }
    let dots = line.matches('.').count();
    if dots > 0 {
        stroke = "dotted";
        length = dots as i64;
    }
    LinkInfo {
        edge_type,
        stroke,
        length: u32::try_from(length).ok(),
    }
}

/// The type of an arrow with the head `edge_type` at both ends.
fn doubled(edge_type: &str) -> &'static str {
    match edge_type {
        "arrow_cross" => "double_arrow_cross",
        "arrow_point" => "double_arrow_point",
        _ => "double_arrow_circle",
    }
}

/// `destructStartLink`: the arrow at the start of a link and its stroke.
fn destruct_start_link(text: &str) -> (&'static str, &'static str) {
    let mut rest = crate::text::js_trim(text);
    let mut edge_type = "arrow_open";
    match rest.chars().next() {
        Some('<') => {
            edge_type = "arrow_point";
            rest = rest.get(1..).unwrap_or("");
        }
        Some('x') => {
            edge_type = "arrow_cross";
            rest = rest.get(1..).unwrap_or("");
        }
        Some('o') => {
            edge_type = "arrow_circle";
            rest = rest.get(1..).unwrap_or("");
        }
        _ => {}
    }
    let mut stroke = "normal";
    if rest.contains('=') {
        stroke = "thick";
    }
    if rest.contains('.') {
        stroke = "dotted";
    }
    (edge_type, stroke)
}

/// `destructLink`: the arrow of a link with its start, when it has one. The two ends must agree in
/// stroke; with a head at the start, the type is doubled. Otherwise the link is `INVALID`.
fn destruct_link(end: &str, start: Option<&str>) -> LinkInfo {
    let info = destruct_end_link(end);
    let Some(start) = start else {
        return info;
    };
    let invalid = LinkInfo {
        edge_type: "INVALID",
        stroke: "INVALID",
        length: None,
    };
    let (start_type, start_stroke) = destruct_start_link(start);
    if start_stroke != info.stroke {
        return invalid;
    }
    let edge_type = if start_type == "arrow_open" {
        info.edge_type
    } else {
        if start_type != info.edge_type {
            return invalid;
        }
        doubled(start_type)
    };
    LinkInfo {
        edge_type,
        stroke: start_stroke,
        length: info.length,
    }
}
