// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, placement_axes_test.go and refinement_test.go.

use std::cell::Cell;
use std::collections::HashSet;

use serde_json::Value;

use super::*;
use crate::limits::CancelReason;

#[derive(Deserialize)]
struct Witness {
    name: String,
    input: SourcePlacementAxesScenario,
    expected: Value,
}

fn fixture(name: &str) -> Witness {
    let cases: Vec<Witness> = serde_json::from_str(include_str!("../testdata/named.json")).unwrap();
    cases.into_iter().find(|case| case.name == name).unwrap()
}

fn compare(case: Witness) -> AxesObservation {
    let actual = observe(case.input).unwrap();
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        case.expected,
        "{}",
        case.name
    );
    actual
}

fn number(value: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(value, 16).unwrap())
}

#[test]
fn source_axes_turn_horizontal_sources_only_when_the_complete_drawing_fits() {
    for (name, horizontal) in [("smaller", true), ("larger", false), ("explicit", false)] {
        let case = fixture(name);
        let input = LayoutGraph::translate(&case.input.graph).unwrap();
        let ids = ["a", "b", "c"].map(|id| {
            let index = case
                .input
                .graph
                .nodes
                .iter()
                .position(|node| node.id == id)
                .unwrap();
            input
                .nodes
                .iter()
                .find(|node| node.input_index == index)
                .unwrap()
                .id
        });
        let actual = compare(case);
        let [a, b, c] = ids.map(|id| {
            let point = &actual
                .result
                .nodes
                .iter()
                .find(|node| node.0 == id)
                .unwrap()
                .1;
            [number(&point[0]), number(&point[1])]
        });
        let axis = usize::from(!horizontal);
        assert!(a[axis] < b[axis] && b[axis] < c[axis]);
        assert_eq!(a[1 - axis], b[1 - axis]);
        assert_eq!(b[1 - axis], c[1 - axis]);
        if name == "larger" {
            assert!(number(&actual.trial.unwrap().area) > number(&actual.incumbent.area));
        }
    }
}

#[test]
fn source_axes_only_expands_the_free_face_of_crowded_parallel_ports() {
    for (name, expected_size) in [
        ("authored-height-TD", [200.0, 200.0]),
        ("authored-height-LR", [70.0, 200.0]),
        ("authored-width-TD", [200.0, 70.0]),
        ("authored-width-LR", [200.0, 200.0]),
    ] {
        let actual = compare(fixture(name));
        assert_eq!(actual.accepted, expected_size == [200.0, 200.0]);
        for (_, geometry) in actual.result.nodes {
            assert_eq!([number(&geometry[2]), number(&geometry[3])], expected_size);
        }
        let routes = actual.result.edges;
        assert_eq!(routes.len(), 4);
        for (i, (_, route)) in routes.iter().enumerate() {
            for (_, other) in &routes[..i] {
                for (p, q) in [(route.first(), other.first()), (route.last(), other.last())] {
                    let p = p.unwrap().each_ref().map(|v| number(v));
                    let q = q.unwrap().each_ref().map(|v| number(v));
                    assert!((p[0] - q[0]).hypot(p[1] - q[1]) >= 40.0);
                }
            }
        }
    }
}

#[test]
fn source_axes_keeps_distinct_ports_at_an_unchanged_peer() {
    for seed in [1, 2, 3] {
        let case = fixture(&format!("authored-unchanged-peer-{seed}"));
        let input = LayoutGraph::translate(&case.input.graph).unwrap();
        let parallel = input.edges[..9]
            .iter()
            .map(|edge| edge.id)
            .collect::<HashSet<_>>();
        let actual = compare(case);
        assert!(!actual.accepted);
        assert_eq!(actual.plan.unwrap().lengths.len(), 1);
        assert!(actual.trial.is_some());
        let ports = actual
            .result
            .edges
            .into_iter()
            .filter(|(edge, _)| parallel.contains(edge))
            .map(|(_, route)| route.last().unwrap().clone())
            .collect::<HashSet<_>>();
        assert_eq!(ports.len(), 9);
    }
}

#[test]
fn source_axes_distinct_flow_cannot_reduce_the_all_edges_vote() {
    assert!(compare(fixture("distinct-accepted")).accepted);
    let rejected = compare(fixture("flat-reject-all-votes"));
    assert!(!rejected.accepted);
    assert!(rejected.plan.unwrap().distinct_directions);
    assert!(rejected.trial.is_some());
}

#[test]
fn source_axes_trial_errors_and_unwind_preserve_the_incumbent_until_context_cancellation() {
    use super::super::refine;
    assert_eq!(
        refine::<u8>(Cancellation::None, || Err(Error::WorkLimit)),
        Ok(None)
    );
    assert_eq!(
        refine::<u8>(Cancellation::None, || Err(Error::Cancelled)),
        Err(Error::Cancelled)
    );
    assert_eq!(
        refine::<u8>(Cancellation::None, || panic!("trial only")),
        Ok(None)
    );

    let interrupted = Cell::new(false);
    let check = || interrupted.get().then_some(CancelReason::Cancelled);
    let cancel = Cancellation::Poll(&check);
    for attempt in 0..3 {
        interrupted.set(false);
        let actual = refine(cancel, || {
            interrupted.set(true);
            match attempt {
                0 => Ok(Some(16)),
                1 => Err(Error::WorkLimit),
                _ => panic!("caller interrupted"),
            }
        });
        assert_eq!(actual, Err(Error::Cancelled));
    }
}
