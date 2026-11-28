// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use serde::Deserialize;

use crate::{Error, Graph, Layout, Point};

#[derive(Deserialize)]
struct Fixture {
    name: String,
    graph: Graph,
    expected: Layout,
}

fn fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("fixtures.json")).expect("pinned Go hierarchy fixtures")
}

#[test]
fn measured_container_geometry_matches_pinned_go_tala() {
    for Fixture {
        name,
        graph,
        expected,
    } in fixtures()
    {
        assert_eq!(crate::layout(&graph), Ok(expected), "{name}");
    }
}

#[test]
fn rejects_topology_and_labels_outside_the_container_slice() {
    let mut fixtures = fixtures();
    let mut graph = fixtures.remove(0).graph;
    graph.nodes[0].label_height = 50.25;
    assert_eq!(crate::layout(&graph), Err(Error::UnsupportedGraph));

    graph.nodes[0].label_height = 14.0;
    graph.nodes[0].parent_id = Some(String::from("outer"));
    assert_eq!(crate::layout(&graph), Err(Error::InvalidGraph));

    graph.nodes[0].parent_id = None;
    graph.nodes[1].parent_id = Some(String::from("missing"));
    assert_eq!(crate::layout(&graph), Err(Error::InvalidGraph));

    graph.nodes[1].parent_id = None;
    assert_eq!(crate::layout(&graph), Err(Error::UnsupportedGraph));

    let mut graph = fixtures
        .into_iter()
        .find(|fixture| fixture.name == "directed pair uses implicit innermost direction")
        .unwrap()
        .graph;
    graph.edges[0].target = String::from("outer");
    assert_eq!(crate::layout(&graph), Err(Error::UnsupportedGraph));
}

#[test]
fn nested_pair_places_measured_edge_labels_like_pinned_go() {
    let Fixture {
        mut graph,
        mut expected,
        ..
    } = fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "directed pair uses implicit innermost direction")
        .unwrap();
    graph.edges[0].label = String::from("Clearance");
    for (width, height, position) in [
        (80.0, 14.0, Point { x: 242.0, y: 203.0 }),
        (180.0, 25.0, Point { x: 196.0, y: 202.5 }),
    ] {
        graph.edges[0].label_width = width;
        graph.edges[0].label_height = height;
        expected.edges[0].label = Some(position);
        assert_eq!(crate::layout(&graph).unwrap(), expected);
    }
}

fn boundary_fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("boundary-fixtures.json"))
        .expect("pinned Go boundary fixtures")
}

#[test]
fn crosses_one_container_boundary_and_attaches_to_its_frame() {
    for Fixture {
        name,
        graph,
        expected,
    } in boundary_fixtures()
    {
        assert_eq!(crate::layout(&graph), Ok(expected), "{name}");
    }
}

#[test]
fn rejects_unported_cross_boundary_geometry() {
    let mut graph = boundary_fixtures().remove(0).graph;
    graph.direction = None;
    assert_eq!(crate::layout(&graph), Err(Error::UnsupportedGraph));

    graph.direction = Some(String::from("TB"));
    graph.nodes[0].direction = Some(String::from("LR"));
    assert_eq!(crate::layout(&graph), Err(Error::UnsupportedGraph));

    graph.nodes[0].direction = None;
    graph.nodes[1].width += 1.0;
    assert_eq!(crate::layout(&graph), Err(Error::UnsupportedGraph));
}

fn sibling_fixtures() -> Vec<Fixture> {
    serde_json::from_str(include_str!("sibling-fixtures.json")).expect("pinned Go sibling fixtures")
}

#[test]
fn packs_two_unary_group_branches_at_the_root_or_under_one_frame() {
    for Fixture {
        name,
        graph,
        expected,
    } in sibling_fixtures()
    {
        assert_eq!(crate::layout(&graph), Ok(expected), "{name}");
    }
}

#[test]
fn rejects_a_third_root_and_a_fork_inside_a_group_branch() {
    let mut fixtures = sibling_fixtures();
    let mut roots = fixtures.remove(0).graph;
    roots.nodes[0].parent_id = None;
    assert_eq!(crate::layout(&roots), Err(Error::UnsupportedGraph));

    let mut nested = fixtures.remove(0).graph;
    nested.nodes[4].parent_id = Some(String::from("right"));
    assert_eq!(crate::layout(&nested), Err(Error::UnsupportedGraph));
}
