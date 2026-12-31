//! The statements around the value: `direction`, `classDef`, `class`, `style`, a fold
//! (`path@{ view: collapsed }`), `accTitle` and `accDescr`. They can stand before the value they
//! name, so a path is looked up once the value is read.

use std::collections::BTreeMap;

use ferrigura_model::json::{JsonClass, JsonContent, JsonDiagram, JsonValue, JsonView};

use super::path::{self, Index, Path};
use super::reader::Reader;
use crate::common::{descr_block_text, plain_text};
use crate::error::ParseError;
use crate::text::{is_js_space, join_style, js_trim};
use crate::yaml::{self, Yaml};

/// The longest name of a class, in characters. Each value that a `class` statement names keeps the
/// name.
const LONGEST_NAME: usize = 200;

/// What the statements say, in source order.
#[derive(Default)]
pub(super) struct Statements {
    direction: Option<&'static str>,
    acc_title: String,
    acc_descr: String,
    classes: Vec<JsonClass>,
    named: Vec<Named>,
}

/// A path that a statement names, and what it gives the value there.
struct Named {
    path: Path,
    /// The path as written.
    text: String,
    given: Given,
}

enum Given {
    Class(String),
    Styles(Vec<String>),
    View(JsonView),
}

impl Statements {
    /// Reads the statement that starts here, if one does, to the end of its line, and says whether
    /// one did.
    pub(super) fn read(&mut self, reader: &mut Reader<'_>) -> Result<bool, ParseError> {
        let found = self.statement(reader)?;
        if found && !reader.at_line_end() {
            return Err(reader.expected("the end of the line after the statement"));
        }
        Ok(found)
    }

    fn statement(&mut self, reader: &mut Reader<'_>) -> Result<bool, ParseError> {
        if let Some(len) = path::len_before_fold(reader.rest()) {
            self.fold(reader, len)?;
            return Ok(true);
        }
        let word = reader.word();
        let after = &reader.rest()[word.len()..];
        let body = after.trim_start_matches(|c| c != '\n' && is_js_space(c));
        match word {
            "accTitle" if body.starts_with(':') => {}
            "accDescr" if body.starts_with([':', '{']) => {}
            "direction" | "classDef" | "class" | "style" => {}
            _ => return Ok(false),
        }
        let start = reader.at();
        reader.advance(word.len());
        reader.skip_blanks();
        match word {
            "accTitle" => self.acc_title = description(reader),
            "accDescr" if reader.eat(b'{') => {
                let Some(close) = reader.rest().find('}') else {
                    return Err(reader.error_at(start, "The `accDescr {` has no closing `}`."));
                };
                self.acc_descr = descr_block_text(&reader.rest()[..close]);
                reader.advance(close + 1);
            }
            "accDescr" => self.acc_descr = description(reader),
            "direction" => self.direction = Some(direction(reader)?),
            "classDef" => self.class_def(reader)?,
            "class" => self.class(reader)?,
            _ => self.style(reader)?,
        }
        Ok(true)
    }

    /// `classDef hot,cold fill:#fff5ad,stroke:#ca8a04`.
    fn class_def(&mut self, reader: &mut Reader<'_>) -> Result<(), ParseError> {
        let mut ids = vec![class_name(reader)?.to_owned()];
        while reader.eat(b',') {
            ids.push(class_name(reader)?.to_owned());
        }
        end_of_name(reader)?;
        let styles = styles(reader)?;
        self.classes.push(JsonClass { ids, styles });
        Ok(())
    }

    /// `class fruits[0],["first name"] hot`.
    fn class(&mut self, reader: &mut Reader<'_>) -> Result<(), ParseError> {
        let mut paths = vec![named_path(reader)?];
        while reader.eat(b',') {
            paths.push(named_path(reader)?);
        }
        end_of_path(reader)?;
        let name = class_name(reader)?;
        end_of_name(reader)?;
        self.named
            .extend(paths.into_iter().map(|(path, text)| Named {
                path,
                text,
                given: Given::Class(name.to_owned()),
            }));
        Ok(())
    }

    /// `style fruits[0] fill:#fff5ad`.
    fn style(&mut self, reader: &mut Reader<'_>) -> Result<(), ParseError> {
        let (path, text) = named_path(reader)?;
        if reader.peek() == Some(b',') {
            return Err(
                reader.error("`style` names one path: use `class` and a `classDef` for several.")
            );
        }
        end_of_path(reader)?;
        let given = Given::Styles(styles(reader)?);
        self.named.push(Named { path, text, given });
        Ok(())
    }

    /// `fruits[2].nutrients@{ view: collapsed }`. The path is `len` long.
    fn fold(&mut self, reader: &mut Reader<'_>, len: usize) -> Result<(), ParseError> {
        let end = reader.at() + len;
        let (path, text) = named_path(reader)?;
        if reader.at() != end {
            return Err(reader.error(path::BAD_PATH));
        }
        let line = reader.line();
        let data = line.find('}').map(|close| &line["@{".len()..close]);
        let view = data.and_then(|data| {
            let read = yaml::load_without_properties(&format!("{{\n{data}\n}}"));
            let Ok(Some(Yaml::Mapping(pairs))) = read else {
                return None;
            };
            match pairs.as_slice() {
                [(key, Yaml::String(view))] if key == "view" => match view.as_str() {
                    "collapsed" => Some(JsonView::Collapsed),
                    "expanded" => Some(JsonView::Expanded),
                    _ => None,
                },
                _ => None,
            }
        });
        let (Some(data), Some(view)) = (data, view) else {
            return Err(reader.error(
                "`@{ … }` takes only `view: collapsed` or `view: expanded`, which fold or open the value at the path.",
            ));
        };
        reader.advance("@{".len() + data.len() + "}".len());
        let given = Given::View(view);
        self.named.push(Named { path, text, given });
        Ok(())
    }

    /// The diagram of the document `root`, with what the statements say about it and about the values
    /// that their paths name. A path that names nothing is a warning, and its statement has no effect
    /// there.
    pub(super) fn finish(
        self,
        title: Option<String>,
        mut root: JsonValue,
        warnings: &mut Vec<String>,
    ) -> JsonDiagram {
        if !self.named.is_empty() {
            self.name(&mut root, warnings);
        }
        let mut diagram = JsonDiagram {
            title: title.unwrap_or_default(),
            acc_title: self.acc_title,
            acc_descr: self.acc_descr,
            classes: self.classes,
            root,
            ..JsonDiagram::new()
        };
        if let Some(direction) = self.direction {
            direction.clone_into(&mut diagram.direction);
        }
        diagram
    }

    fn name(&self, root: &mut JsonValue, warnings: &mut Vec<String>) {
        let mut given: BTreeMap<usize, Vec<&Given>> = BTreeMap::new();
        let index = Index::new(root);
        for named in &self.named {
            let found = index.find(&named.path);
            match ignored(named, found.map(|(_, content)| content)) {
                Some(warning) => warnings.push(warning),
                None => {
                    if let Some((number, _)) = found {
                        given.entry(number).or_default().push(&named.given);
                    }
                }
            }
        }
        drop(index);
        give(root, &mut 0, &given);
    }
}

/// Why a statement has no effect on the value that its path names, if it has none.
fn ignored(named: &Named, value: Option<&JsonContent>) -> Option<String> {
    let text = &named.text;
    let Given::View(view) = named.given else {
        return value
            .is_none()
            .then(|| format!("no value has the path `{text}`: the statement has no effect on it"));
    };
    if named.path.is_empty() && view == JsonView::Collapsed {
        return Some("the document cannot be folded: it has no row to show the fold".to_owned());
    }
    match value.and_then(JsonContent::entry_count) {
        None => Some(format!(
            "no object or array has the path `{text}`: there is nothing to fold or to open"
        )),
        Some(0) => Some(format!(
            "the value at `{text}` is empty: there is nothing to fold or to open"
        )),
        Some(_) => None,
    }
}

/// Gives `value` and the values in it what the statements say about them. `next` is the number of
/// the value, as [`Index`] counts.
fn give(value: &mut JsonValue, next: &mut usize, given: &BTreeMap<usize, Vec<&Given>>) {
    for given in given.get(next).into_iter().flatten() {
        match given {
            Given::Class(name) => value.classes.push(name.clone()),
            Given::Styles(styles) => value.styles.extend_from_slice(styles),
            Given::View(view) => value.view = Some(*view),
        }
    }
    *next += 1;
    match &mut value.content {
        JsonContent::Array(items) => items.iter_mut().for_each(|item| give(item, next, given)),
        JsonContent::Object(members) => {
            for member in members {
                give(&mut member.value, next, given);
            }
        }
        _ => {}
    }
}

/// The text of `accTitle: …` or `accDescr: …`, from the colon to the end of the line or a comment.
fn description(reader: &mut Reader<'_>) -> String {
    let line = reader.line_before_comment();
    reader.advance(line.len());
    plain_text(&line[1..])
}

fn direction(reader: &mut Reader<'_>) -> Result<&'static str, ParseError> {
    let word = reader.word();
    let direction = match word {
        "TB" | "TD" => "TB",
        "BT" => "BT",
        "LR" => "LR",
        "RL" => "RL",
        _ => return Err(reader.expected("`TB`, `TD`, `BT`, `LR` or `RL` after `direction`")),
    };
    reader.advance(word.len());
    Ok(direction)
}

/// The path that starts here, and its text.
fn named_path(reader: &mut Reader<'_>) -> Result<(Path, String), ParseError> {
    if matches!(reader.peek(), None | Some(b'\n')) {
        return Err(reader.expected("a path"));
    }
    let from = reader.rest();
    let start = reader.at();
    let path = path::read(reader)?;
    Ok((path, from[..reader.at() - start].to_owned()))
}

/// A path ends at a blank or at the end of the line.
fn end_of_path(reader: &mut Reader<'_>) -> Result<(), ParseError> {
    if at_blank(reader) {
        reader.skip_blanks();
        return Ok(());
    }
    Err(reader.error(path::BAD_PATH))
}

fn class_name<'a>(reader: &mut Reader<'a>) -> Result<&'a str, ParseError> {
    let name = reader.word();
    if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return Err(reader.expected("a class name"));
    }
    if name.len() > LONGEST_NAME {
        return Err(reader.error(format!(
            "A class name is at most {LONGEST_NAME} characters long."
        )));
    }
    reader.advance(name.len());
    Ok(name)
}

fn end_of_name(reader: &mut Reader<'_>) -> Result<(), ParseError> {
    if at_blank(reader) {
        reader.skip_blanks();
        return Ok(());
    }
    Err(reader
        .error("A class name is letters, digits, `_` and `-`, and starts with a letter or `_`."))
}

fn at_blank(reader: &Reader<'_>) -> bool {
    reader.rest().chars().next().is_none_or(is_js_space)
}

/// The style declarations up to the end of the line or a comment.
fn styles(reader: &mut Reader<'_>) -> Result<Vec<String>, ParseError> {
    let line = reader.line_before_comment();
    if js_trim(line).is_empty() {
        return Err(reader.expected("the styles, such as `fill:#f96,stroke:#333`"));
    }
    reader.advance(line.len());
    Ok(join_style(line.split(','))
        .iter()
        .map(|style| js_trim(style).to_owned())
        .filter(|style| !style.is_empty())
        .collect())
}
