// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/placement_axes_test.go.

use super::*;
use crate::placement_axes::cases::{Fixture, fixtures};

#[test]
fn horizontal_source_orientation_considers_whole_drawing() {
    for fixture in fixtures().into_iter().take(3) {
        let graph = fixture.graph();
        let layout = crate::layout(&graph).unwrap();
        let [a, b, c] = [&layout.nodes[1], &layout.nodes[2], &layout.nodes[3]];
        if fixture.outcome == "accepted" {
            assert!(a.x < b.x && b.x < c.x, "{}", fixture.name);
            assert!(a.y == b.y && b.y == c.y, "{}", fixture.name);
        } else {
            assert!(a.y < b.y && b.y < c.y, "{}", fixture.name);
            assert!(a.x == b.x && b.x == c.x, "{}", fixture.name);
        }
    }
}

#[test]
fn optional_orientation_keeps_or_replaces_the_complete_selected_seed() {
    for fixture in fixtures().into_iter().filter(Fixture::is_compound) {
        let input = fixture.graph();
        let workspace =
            CompoundWorkspace::new(&input, LayoutGraph::translate(&input).unwrap()).unwrap();
        let ordinary = workspace
            .seed(fixture.seed, OrientationTrial::default())
            .unwrap();
        assert_eq!(
            ordinary.candidate.orientation.source_eligible,
            fixture.trial == "source"
        );
        assert_eq!(
            ordinary.candidate.orientation.direction_eligible,
            fixture.trial == "distinct"
        );
        let selected = workspace.select(&LayoutRun::with_defaults()).unwrap();
        assert_eq!(selected.seed, fixture.seed, "{}", fixture.name);
        if let Some(refined) = &fixture.refined_edge {
            let retained = &ordinary.candidate.output.layout;
            assert_eq!(selected.layout.nodes, retained.nodes, "{}", fixture.name);
            let changed = selected
                .layout
                .edges
                .iter()
                .zip(&retained.edges)
                .filter(|(selected, ordinary)| selected != ordinary)
                .map(|(selected, _)| &selected.id)
                .collect::<Vec<_>>();
            assert_eq!(changed, [refined], "{}", fixture.name);
        } else {
            assert_eq!(
                selected.layout == ordinary.candidate.output.layout,
                fixture.outcome != "accepted",
                "{}",
                fixture.name
            );
        }
        assert_eq!(
            selected.layout,
            crate::layout(&input).unwrap(),
            "{}",
            fixture.name
        );
    }
}

#[test]
fn positioned_caption_entry_point_observes_cancellation() {
    let fixture = fixtures().into_iter().find(Fixture::is_compound).unwrap();
    let graph = fixture.graph();
    let layout = crate::layout(&graph).unwrap();
    let cancel = || Some(crate::limits::CancelReason::Cancelled);
    assert!(matches!(
        place_positioned_captions_with_cancellation(
            &graph,
            layout,
            &[],
            Cancellation::Poll(&cancel)
        ),
        Err(Error::Cancelled)
    ));
}
