//! The parsers against Mermaid's own verdicts, on the texts of its conformance suite: whether each
//! text of `tests/corpus/mermaid.json`, written by `tools/port/mermaid-corpus.ts`, is accepted.
//!
//! `tests/corpus/known-differences.json` lists the texts on which ferrigura differs, under the reason
//! they differ for. The list is checked exactly, so a new difference, or a difference that goes away,
//! fails the test.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde_json::Value;

fn corpus_file(name: &str) -> Value {
    let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests", "corpus", name]
        .iter()
        .collect();
    let text = std::fs::read_to_string(&path).expect("the corpus file");
    serde_json::from_str(&text).expect("the corpus file is JSON")
}

/// The reason of each known difference by the id of its text.
fn known_differences() -> BTreeMap<String, String> {
    let groups: BTreeMap<String, Vec<String>> =
        serde_json::from_value(corpus_file("known-differences.json")).expect("ids by reason");
    let mut known = BTreeMap::new();
    for (reason, ids) in groups {
        for id in ids {
            let other = known.insert(id.clone(), reason.clone());
            assert!(other.is_none(), "{id}: listed twice");
        }
    }
    known
}

#[test]
fn every_verdict_is_mermaids_but_for_the_known_differences() {
    let corpus = corpus_file("mermaid.json");
    let cases = corpus["cases"].as_array().expect("the cases");
    assert!(cases.len() >= 4800, "the corpus is the floor of the cases");
    let mut known = known_differences();
    let mut seen = BTreeSet::new();
    let mut failures = Vec::new();
    for case in cases {
        let id = case["id"].as_str().expect("an id");
        assert!(seen.insert(id), "{id}: two texts have this id");
        let source = case["source"].as_str().expect("a source");
        let accepts = case["accepts"].as_bool().expect("a verdict");
        let parsed = ferrigura_syntax::parse(source);
        let differs = parsed.is_ok() != accepts;
        match (differs, known.remove(id)) {
            (true, None) => failures.push(match parsed {
                Ok(_) => format!("{id}: accepted, and Mermaid rejects it"),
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
