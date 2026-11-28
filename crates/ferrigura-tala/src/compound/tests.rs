// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/placement_axes_test.go.

use serde::Deserialize;

use super::*;
use crate::{Edge, Node};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    name: String,
    seed: i64,
    trial: String,
    outcome: String,
    direction: Option<String>,
    frame_direction: Option<String>,
    members: Vec<(String, f64, f64)>,
    peers: Vec<(String, f64, f64)>,
    edges: Vec<(String, String)>,
}

impl Fixture {
    fn graph(&self) -> Graph {
        let frame = Node {
            id: "frame".into(),
            parent_id: None,
            direction: self.frame_direction.clone(),
            is_group: true,
            shape: "rect".into(),
            width: 0.0,
            height: 0.0,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        };
        let node = |(id, width, height): &(String, f64, f64), child: bool| Node {
            id: id.clone(),
            parent_id: child.then(|| "frame".into()),
            direction: None,
            is_group: false,
            shape: "rect".into(),
            width: *width,
            height: *height,
            label: String::new(),
            label_width: 0.0,
            label_height: 0.0,
        };
        Graph {
            direction: self.direction.clone(),
            nodes: std::iter::once(frame)
                .chain(self.members.iter().map(|body| node(body, true)))
                .chain(self.peers.iter().map(|body| node(body, false)))
                .collect(),
            edges: self
                .edges
                .iter()
                .enumerate()
                .map(|(index, (from, to))| Edge {
                    id: format!("e{index}"),
                    source: from.clone(),
                    target: to.clone(),
                    source_arrow: false,
                    target_arrow: true,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                })
                .collect(),
        }
    }
}

fn fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("selected-orientation.json")).unwrap()
}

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
    for fixture in fixtures() {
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
        let selected = workspace.select().unwrap();
        assert_eq!(selected.seed, fixture.seed, "{}", fixture.name);
        assert_eq!(
            selected.layout == ordinary.candidate.output.layout,
            fixture.outcome != "accepted",
            "{}",
            fixture.name
        );
        assert_eq!(
            selected.layout,
            crate::layout(&input).unwrap(),
            "{}",
            fixture.name
        );
    }
}
