//! Port of `packages/mermaid/src/diagrams/state/stateDb.spec.js`. Test names follow the spec's titles
//! in snake_case.
//!
//! The spec calls the DB object directly, and the port has no public DB API. Each DB call is
//! written as the state diagram text that makes it, and the outcome is read from the model through
//! [`parse_grammar`]. The grammar drops one leading `:` of a description itself (`trimColon`) and
//! `addDescription` drops another, so a description that the spec passes as `:x` is written `: :x`
//! in the text.

use ferrigura_model::state::{StateDiagram, StateEntry};
use ferrigura_syntax::state::parse_grammar;

/// Parses the text, which the spec expects to parse.
fn parse_ok(text: &str) -> StateDiagram {
    parse_grammar(text).expect("parses")
}

/// The state with the given id. Panics with the id when there is none.
fn state<'a>(diagram: &'a StateDiagram, id: &str) -> &'a StateEntry {
    diagram
        .states
        .iter()
        .find(|state| state.id == id)
        .unwrap_or_else(|| panic!("no state {id}"))
}

#[test]
fn is_added_to_the_list_of_style_classes() {
    let diagram =
        parse_ok("stateDiagram-v2\nclassDef newStyleClass font-weight:bold, border:blue;");

    let class = diagram
        .classes
        .iter()
        .find(|class| class.id == "newStyleClass")
        .expect("the class is added");
    assert_eq!(class.id, "newStyleClass");
    assert_eq!(class.styles, ["font-weight:bold", "border:blue"]);
}

#[test]
fn removes_only_the_first_leading() {
    // `state1 : x` gives `x`; `state1 : : x` gives `x`, as `trimColon` and `addDescription` each
    // drop one `:`; `state1 : : :x` gives `:x`.
    let diagram = parse_ok(
        "stateDiagram-v2\nstate1\nstate1 : rest of the description\nstate1 : : rest of the description\nstate1 : : :rest of the description",
    );

    let descriptions = &state(&diagram, "state1").descriptions;
    assert_eq!(descriptions[0], "rest of the description");
    assert_eq!(descriptions[1], "rest of the description");
    assert_eq!(descriptions[2], ":rest of the description");
}

#[test]
fn adds_each_description_to_the_array_of_descriptions() {
    let diagram = parse_ok(
        "stateDiagram-v2\nstate1\nstate1 : description 0\nstate1 : description 1\nstate1 : description 2",
    );

    assert_eq!(
        state(&diagram, "state1").descriptions,
        ["description 0", "description 1", "description 2"]
    );
}

#[test]
fn a_colon_in_the_id_after_as_splits_off_a_second_description() {
    let diagram = parse_ok("stateDiagram-v2\nstate \"first\" as A: second");

    assert_eq!(state(&diagram, "A").descriptions, ["first", "second"]);
}

/// `extract` throws for a group with a second description, however the descriptions are written
/// and whether they stand before or after the group. A state without a document takes any number.
#[test]
fn a_group_takes_one_description() {
    let descriptions = "A : one\nA : two\nA : three\n";
    let group = "state A {\nB\n}\n";
    for text in [
        format!("{descriptions}{group}"),
        format!("{group}{descriptions}"),
        format!("state \"one\" as A:two\n{group}"),
    ] {
        let error = parse_grammar(&format!("stateDiagram-v2\n{text}")).expect_err(&text);
        assert!(
            error.to_string().contains(
                "Group nodes can only have label. Remove the additional description for node [A]"
            ),
            "{text:?}: {error}"
        );
    }
    parse_ok(&format!("stateDiagram-v2\nA : one\n{group}"));
    parse_ok(&format!("stateDiagram-v2\n{descriptions}state C {{\nB\n}}"));
}

#[test]
fn sanitizes_on_the_description() {
    let diagram = parse_ok(
        "stateDiagram-v2\nstate1\nstate1 : desc outside the script <script>the description</script>",
    );

    assert_eq!(
        state(&diagram, "state1").descriptions[0],
        "desc outside the script "
    );
}

#[test]
fn adds_the_description_to_the_state_with_the_given_id() {
    let diagram = parse_ok("stateDiagram-v2\nstate1\nstate1 : the description");

    assert_eq!(state(&diagram, "state1").descriptions[0], "the description");
}

#[test]
#[ignore = "port: calls the DB directly; no public DB API, the parse tests cover it"]
fn should_have_functions_used_in_flow_jison_as_own_property() {
    // stateDb.spec.js checks that the JISON's helper functions are own properties of the JS
    // object. The port has no such object, so there is nothing to check.
}

/// From Mermaid 13's `packages/diagram-state/src/parser/parse.spec.ts` (D115): a composite whose
/// last region is empty (`--` right before `}`) loses its dividers and is drawn without regions.
/// Mermaid 13 also warns (`EMPTY_REGION`); ferrigura's parse has no warnings.
mod mermaid_13_trailing_empty_region {
    use super::*;
    use ferrigura_model::state::Statement;

    fn kinds(doc: &[Statement]) -> Vec<(String, Option<String>)> {
        doc.iter()
            .filter_map(|statement| match statement {
                Statement::State(state) => Some((state.id.clone(), state.kind.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn drops_a_trailing_empty_region() {
        let diagram = parse_ok(
            "stateDiagram-v2\n  state X {\n    A\n    --\n  }\n  state Y {\n    B\n    --\n  }\n",
        );
        for (composite, member) in [("X", "A"), ("Y", "B")] {
            let doc = state(&diagram, composite)
                .doc
                .as_deref()
                .expect("a composite");
            assert_eq!(
                kinds(doc),
                [(member.to_owned(), Some("default".to_owned()))]
            );
        }
        assert!(diagram.states.iter().all(|entry| entry.kind != "divider"));
    }

    #[test]
    fn drops_every_divider_of_the_composite() {
        let diagram = parse_ok("stateDiagram-v2\n  state X {\n    A\n    --\n    B\n    --\n  }\n");
        let doc = state(&diagram, "X").doc.as_deref().expect("a composite");
        assert_eq!(
            kinds(doc),
            [
                ("A".to_owned(), Some("default".to_owned())),
                ("B".to_owned(), Some("default".to_owned()))
            ]
        );
    }

    #[test]
    fn still_splits_regions_when_the_last_one_has_states() {
        let diagram = parse_ok("stateDiagram-v2\n  state X {\n    A\n    --\n    B\n  }\n");
        let composite = diagram
            .document
            .iter()
            .find_map(|statement| match statement {
                Statement::State(state) if state.id == "X" => state.doc.as_deref(),
                _ => None,
            })
            .expect("the composite X");
        let regions = kinds(composite);
        assert_eq!(regions.len(), 2, "{regions:?}");
        assert!(
            regions
                .iter()
                .all(|(_, kind)| kind.as_deref() == Some("divider"))
        );
    }
}
