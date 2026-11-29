// SPDX-License-Identifier: MPL-2.0

use crate::layout_graph::Appearance;
use std::cell::RefCell;

use super::*;
use crate::ovg_seed::flat_search::{
    OrdinaryEdge, PositionedText, Rectangle, TextOwner, count_text_occlusions,
};

const INTERIOR: [[i32; 2]; 8] = [
    [100, 50],
    [130, 50],
    [130, 200],
    [220, 200],
    [220, 300],
    [270, 300],
    [270, 50],
    [300, 50],
];
const CURVE: [[i32; 2]; 7] = [
    [100, 50],
    [130, 50],
    [130, 200],
    [220, 200],
    [220, 300],
    [300, 300],
    [300, 50],
];
const BARRIER: [[i32; 2]; 2] = [[195, 240], [205, 250]];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    Interior,
    Curve,
    Caption,
    Crossing,
}

impl Scene {
    const fn name(self) -> &'static str {
        match self {
            Self::Interior => "interior",
            Self::Curve => "curve",
            Self::Caption => "caption",
            Self::Crossing => "crossing",
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GoMetrics {
    route_obstructions: usize,
    text_occlusions: usize,
    crossings: f64,
    route_length: f64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct GoRow {
    #[serde(rename = "name")]
    name: String,
    caption: Option<[f64; 4]>,
    barrier: Option<Vec<[f64; 2]>>,
    before: Vec<[f64; 2]>,
    after: Vec<[f64; 2]>,
    before_metrics: GoMetrics,
    after_metrics: GoMetrics,
}

fn run_scene(shape: &str, scene: Scene) {
    let mut nodes = [0.0, 300.0]
        .into_iter()
        .map(|x| NodeGeometry {
            id: x.to_string(),
            x,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        })
        .collect::<Vec<_>>();
    let mut node_policy = vec![
        PositionedBalanceNode {
            parent: None,
            container: false,
            rectangular: shape == "Table",
            visible: true,
        };
        2
    ];
    let mut fixed = PositionedBalanceEdge {
        owners: [0, 1],
        fixed_port: true,
        tree: false,
        curve: scene == Scene::Curve,
        visible: true,
    };
    let mut edge_policy = vec![fixed];
    let before = if fixed.curve {
        &CURVE[..]
    } else {
        &INTERIOR[..]
    };
    let mut edges = vec![geometry("route", before)];
    let mut texts = Vec::new();
    if scene == Scene::Caption {
        nodes.push(NodeGeometry {
            id: "caption".to_string(),
            x: 195.0,
            y: 410.0,
            width: 10.0,
            height: 10.0,
        });
        node_policy.push(PositionedBalanceNode {
            rectangular: true,
            ..node_policy[0]
        });
        texts.push(PositionedText {
            owner: TextOwner::Node(2),
            area: Rectangle {
                x: 190.0,
                y: 245.0,
                width: 20.0,
                height: 160.0,
            },
        });
    }
    if scene == Scene::Crossing {
        edges.push(geometry("barrier", &BARRIER));
        fixed.curve = false;
        edge_policy.push(fixed);
    }

    let original = edges.clone();
    let mut expected = original.clone();
    if scene == Scene::Interior {
        expected[0].points[3].x = 200.0;
        expected[0].points[4].x = 200.0;
    }
    let ordinary = [OrdinaryEdge {
        owners: [0, 1],
        arrowheads: [String::new(), String::new()],
        appearance: Appearance::default(),
        invisible: false,
    }];
    let text_counts = RefCell::new(Vec::new());
    let texts_for_routes = |edges: &[EdgeGeometry], work: &mut usize| {
        let count = if texts.is_empty() {
            0
        } else {
            let paths: Vec<_> = edges.iter().map(|edge| edge.points.clone()).collect();
            count_text_occlusions(&nodes, &ordinary, &paths, &texts, work)?
        };
        text_counts.borrow_mut().push(count);
        Ok(count)
    };
    let mut work = 50_000;
    balance_positioned_routes(
        &nodes,
        &mut edges,
        &node_policy,
        &edge_policy,
        &mut work,
        texts_for_routes,
    )
    .unwrap();
    assert_eq!(edges, expected);
    if scene == Scene::Interior {
        assert_eq!(edges[0].points[..2], original[0].points[..2]);
        assert_eq!(edges[0].points[6..], original[0].points[6..]);
        assert_ne!(edges[0].points, original[0].points);
    }
    if scene == Scene::Caption {
        assert_eq!(*text_counts.borrow(), [0, 1]);
    }
    if scene == Scene::Curve {
        assert!(text_counts.borrow().is_empty());
    }
    if scene == Scene::Crossing {
        let mut moved = original.clone();
        moved[0].points[3].x = 200.0;
        moved[0].points[4].x = 200.0;
        let geometry = GeometryPolicy {
            nodes: &nodes,
            node_policy: &node_policy,
            edge_policy: &edge_policy,
        };
        let prior = inspect(&geometry, &original, &mut work, &texts_for_routes).unwrap();
        let attempted = inspect(&geometry, &moved, &mut work, &texts_for_routes).unwrap();
        assert_eq!(prior.crossings, 0);
        assert_eq!(attempted.crossings, 1);
        assert!(!attempted.acceptable(prior));
    }
    if let Ok(source) = std::env::var("TALA_TEST_FIXED_PORT_BALANCE_ORACLE") {
        let rows: Vec<GoRow> = serde_json::from_slice(&std::fs::read(source).unwrap()).unwrap();
        let name = format!("{shape}/{}", scene.name());
        let row = rows.into_iter().find(|row| row.name == name).unwrap();
        assert_eq!(
            original[0].points,
            row.before.into_iter().map(to_point).collect::<Vec<_>>()
        );
        assert_eq!(
            edges[0].points,
            row.after.into_iter().map(to_point).collect::<Vec<_>>()
        );
        if let Some(points) = row.barrier {
            assert_eq!(
                edges[1].points,
                points.into_iter().map(to_point).collect::<Vec<_>>()
            );
        }
        if let Some(caption) = row.caption {
            let r = texts[0].area;
            assert_eq!([r.x, r.y, r.width, r.height], caption);
        }
        let geometry = GeometryPolicy {
            nodes: &nodes,
            node_policy: &node_policy,
            edge_policy: &edge_policy,
        };
        for (edges, expected) in [(&original, row.before_metrics), (&edges, row.after_metrics)] {
            let current = inspect(&geometry, edges, &mut work, &texts_for_routes).unwrap();
            assert_eq!(current.crossings as f64, expected.crossings);
            assert_eq!(current.obstructions, expected.route_obstructions);
            assert_eq!(current.text_occlusions, expected.text_occlusions);
            assert_eq!(current.length, expected.route_length);
        }
    }
    let mut rejected = original.clone();
    let mut no_work = 0;
    assert!(matches!(
        balance_positioned_routes(
            &nodes,
            &mut rejected,
            &node_policy,
            &edge_policy,
            &mut no_work,
            texts_for_routes,
        ),
        Err(Error::WorkLimit)
    ));
    assert_eq!(rejected, original);
}

fn geometry(id: &str, points: &[[i32; 2]]) -> EdgeGeometry {
    EdgeGeometry {
        id: id.to_string(),
        points: points
            .iter()
            .map(|&pair| to_point(pair.map(f64::from)))
            .collect(),
        label: None,
    }
}

fn to_point([x, y]: [f64; 2]) -> Point {
    Point { x, y }
}

#[test]
fn balances_only_the_interior_of_table_and_diamond_corridors() {
    for shape in ["Table", "Diamond"] {
        run_scene(shape, Scene::Interior);
    }
}

#[test]
fn fixed_port_balance_preserves_both_cubic_control_polygons() {
    for shape in ["Table", "Diamond"] {
        run_scene(shape, Scene::Curve);
    }
}

#[test]
fn fixed_port_balance_rolls_back_for_new_text_occlusions_or_crossings() {
    for shape in ["Table", "Diamond"] {
        for scene in [Scene::Caption, Scene::Crossing] {
            run_scene(shape, scene);
        }
    }
}
