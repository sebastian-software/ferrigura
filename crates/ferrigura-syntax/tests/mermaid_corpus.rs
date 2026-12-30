//! The parsers against Mermaid's own verdicts, on the texts of its conformance suite: whether each
//! text of `tests/corpus/mermaid.json`, written by `tools/port/mermaid-corpus.ts`, is accepted.
//!
//! `tests/corpus/known-differences.json` lists the texts on which ferrigura differs, each with its
//! reason. The list is checked exactly, so a new difference, or a difference that goes away, fails
//! the test.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ferrigura_syntax::Diagram;
use serde_json::Value;

fn corpus_file(name: &str) -> Value {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "corpus", name]
        .iter()
        .collect();
    let text = std::fs::read_to_string(&path).expect("the corpus file");
    serde_json::from_str(&text).expect("the corpus file is JSON")
}

/// Whether ferrigura takes the text. An XY chart without a plot parses and fails when it is drawn,
/// where Mermaid already rejects the text (`docs/diagrams/xychart.md`).
fn verdict(source: &str) -> Result<(), String> {
    match ferrigura_syntax::parse(source) {
        Ok(Diagram::XyChart(chart)) if chart.plots.is_empty() => Err("no plot".to_owned()),
        Ok(_) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn every_verdict_is_mermaids_but_for_the_known_differences() {
    let corpus = corpus_file("mermaid.json");
    let cases = corpus["cases"].as_array().expect("the cases");
    assert!(cases.len() >= 2800, "the corpus is the floor of the cases");
    let mut known: BTreeMap<String, String> =
        serde_json::from_value(corpus_file("known-differences.json")).expect("reasons by id");
    let mut failures = Vec::new();
    for case in cases {
        let id = case["id"].as_str().expect("an id");
        let source = case["source"].as_str().expect("a source");
        let accepts = case["accepts"].as_bool().expect("a verdict");
        let taken = verdict(source);
        let differs = taken.is_ok() != accepts;
        match (differs, known.remove(id)) {
            (true, None) => failures.push(match taken {
                Ok(()) => format!("{id}: accepted, and Mermaid rejects it"),
                Err(error) => format!("{id}: rejected, and Mermaid accepts it: {error}"),
            }),
            (false, Some(reason)) => {
                failures.push(format!("{id}: no longer differs, was known as: {reason}"));
            }
            _ => {}
        }
    }
    failures.extend(known.keys().map(|id| format!("{id}: not in the corpus")));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
