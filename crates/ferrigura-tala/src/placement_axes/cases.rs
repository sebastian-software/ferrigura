// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;

use crate::{Edge, Graph, Node};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Fixture {
    pub(crate) name: String,
    pub(crate) seed: i64,
    pub(crate) trial: String,
    pub(crate) outcome: String,
    pub(crate) refined_edge: Option<String>,
    direction: Option<String>,
    frame_direction: Option<String>,
    members: Vec<(String, f64, f64)>,
    peers: Vec<(String, f64, f64)>,
    edges: Vec<(String, String)>,
}

impl Fixture {
    pub(crate) fn is_compound(&self) -> bool {
        !self.members.is_empty()
    }

    pub(crate) fn graph(&self) -> Graph {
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
            nodes: self
                .is_compound()
                .then_some(frame)
                .into_iter()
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

pub(crate) fn fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("selected-orientation.json")).unwrap()
}
