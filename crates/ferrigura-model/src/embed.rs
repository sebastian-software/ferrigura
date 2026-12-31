//! An embedded diagram: a `mermaid <id>["Title"] { … }` block of a flowchart or a state diagram,
//! which draws another diagram in the node of that id (see `docs/diagrams/flowchart.md` and
//! `docs/decisions/0029-embedded-diagrams.md`).

use serde::{Deserialize, Serialize};

use crate::flowchart::LabelType;

/// One block, in the order the source gives them. The node with the same [`id`](Self::id) is the
/// one that holds the diagram.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedDiagram {
    /// The id of the block, which is the id of its node.
    pub id: String,
    /// The title, sanitized as a node label is; empty if the block has none.
    pub title: String,
    /// Kind of the title.
    pub label_type: LabelType,
    /// The text of the embedded diagram, without the indentation that its lines have in common.
    pub text: String,
    /// Whether `@{ view: collapsed }` folds the block, so that its text is not read.
    pub folded: bool,
    /// The line of the opener in the text around the block, counted from 1. It serves the error
    /// positions only, as the fields after it do.
    #[serde(skip)]
    pub line: usize,
    /// The column of the opener, counted from 1.
    #[serde(skip)]
    pub column: usize,
    /// The first line of [`text`](Self::text) in the text around the block, counted from 1.
    #[serde(skip)]
    pub text_line: usize,
    /// The number of characters that [`text`](Self::text) lost at the start of each line.
    #[serde(skip)]
    pub indent: usize,
}
