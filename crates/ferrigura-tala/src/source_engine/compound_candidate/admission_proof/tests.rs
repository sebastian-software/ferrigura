// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/engine/{compound_admission,compound_candidate}_test.go.

use super::*;

#[derive(Deserialize)]
struct Reference {
    name: String,
    input: CompoundAdmissionScenario,
    expected: Outcome,
}

fn replay(name: &str) -> Outcome {
    let rows: Vec<Reference> =
        serde_json::from_str(include_str!("../pinned-admission.json")).unwrap();
    let row = rows.into_iter().find(|row| row.name == name).unwrap();
    let actual = observe(row.input).unwrap();
    assert_eq!(actual, row.expected, "{name}");
    actual
}

#[test]
fn compound_admission_uses_whole_blocks_and_ignores_internal_edges() {
    let Outcome::Floors(floors) = replay("whole-blocks") else {
        panic!("expected lane counts for the three successive graph states");
    };
    assert_eq!(floors.detours, [0, 0, 2]);
    assert!(floors.input_intact);
}

#[test]
fn compound_admission_rejects_wider_lanes_without_mutating_incumbent() {
    let Outcome::Candidate(candidate) = replay("wider-lanes") else {
        panic!("expected a real compound proposal");
    };
    let [incumbent, proposed] = candidate.detours.unwrap();
    assert!(proposed > incumbent);
    assert!(candidate.placed.is_some());
    assert!(candidate.selected_incumbent && candidate.input_intact && !candidate.cancelled);
}

#[test]
fn compound_candidate_cancellation_preserves_input() {
    let Outcome::Candidate(candidate) = replay("cancelled-candidate") else {
        panic!("expected a cancelled compound candidate");
    };
    assert!(candidate.cancelled && candidate.input_intact);
    assert!(candidate.placed.is_none() && candidate.detours.is_none());
}
