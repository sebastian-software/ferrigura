// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn source_dag_edges_and_work_caps_match_pinned_go() {
    #[derive(Deserialize)]
    struct Case {
        name: String,
        input: HierarchyDagInput,
        expected: HierarchyDagCapture,
    }
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("../testdata/dag-preparation.json")).unwrap();
    for case in cases {
        assert_eq!(
            hierarchy_dag_checkpoint(case.input).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn source_dag_preserves_sources_and_sinks() {
    use super::super::tests::authored_hierarchy_fixture;

    let arena = authored_hierarchy_fixture(
        &[(1, 10.0, 10.0), (2, 10.0, 10.0), (3, 10.0, 10.0)],
        &[[1, 2], [2, 3]],
        &[],
    );
    for _ in 0..2 {
        let edges =
            dag::prepare(&arena, arena.root(), &mut DagWork::new(Cancellation::None)).unwrap();
        let mut incoming = [false; 3];
        let mut outgoing = [false; 3];
        for edge in edges.edges {
            let [from, to] = edge.owners;
            outgoing[from] = true;
            incoming[to] = true;
        }
        let sources = (0..3).filter(|&i| outgoing[i] && !incoming[i]).count();
        let sinks = (0..3).filter(|&i| !outgoing[i] && incoming[i]).count();
        assert_eq!((sources, sinks), (1, 1));
    }
}
