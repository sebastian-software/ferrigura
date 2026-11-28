// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/layoutgraph/node_test.go (MoveNodeAbs).

use super::*;
use Endpoint::{Node, Vessel};

#[test]
fn moving_a_container_round_trips_its_cluster_vessel_and_its_members() {
    let mut workspace = workspace(
        &[
            ([0.0, 0.0], [10.0, 10.0]),
            ([20.0, 0.0], [1000.0, 1000.0]),
            ([200.0, 200.0], [10.0, 10.0]),
            ([220.0, 200.0], [10.0, 10.0]),
        ],
        vec![
            vec![Node(0), Node(1)],
            vec![],
            vec![Vessel(0)],
            vec![],
            vec![],
        ],
        vec![cluster(5, 1, [2, 3], [200.0, 200.0], [20.0, 10.0])],
        vec![Node(0), Node(1), Vessel(0)],
    );
    let original = positions(&workspace);
    move_to(&mut workspace, 1, [1000.0, 1000.0]);
    assert_eq!(
        positions(&workspace),
        [
            [0.0, 0.0],
            [1000.0, 1000.0],
            [1180.0, 1200.0],
            [1200.0, 1200.0],
            [1180.0, 1200.0]
        ]
    );
    move_to(&mut workspace, 1, [20.0, 0.0]);
    assert_eq!(positions(&workspace), original);
    move_by(&mut workspace, 1, [1000.0, 1000.0]);
    move_by(&mut workspace, 1, [-1000.0, -1000.0]);
    assert_eq!(positions(&workspace), original);
}

#[test]
fn nested_container_movement_descends_through_both_cluster_vessels() {
    let mut workspace = workspace(
        &[
            ([0.0, 0.0], [1000.0, 1000.0]),
            ([200.0, 200.0], [100.0, 300.0]),
            ([500.0, 200.0], [100.0, 300.0]),
            ([220.0, 220.0], [10.0, 10.0]),
            ([230.0, 250.0], [10.0, 10.0]),
            ([530.0, 250.0], [10.0, 10.0]),
            ([570.0, 250.0], [10.0, 10.0]),
        ],
        vec![
            vec![Node(0)],
            vec![Vessel(0)],
            vec![Node(3), Node(4)],
            vec![Vessel(1)],
            vec![],
            vec![],
            vec![],
            vec![],
        ],
        vec![
            cluster(50, 0, [1, 2], [200.0, 200.0], [200.0, 300.0]),
            cluster(51, 2, [5, 6], [530.0, 250.0], [20.0, 10.0]),
        ],
        vec![Node(0), Vessel(0), Node(3), Node(4), Vessel(1)],
    );
    let original = positions(&workspace);
    move_to(&mut workspace, 0, [1000.0, 1000.0]);
    // The coherent Go ownership view marks the three frames as containers.
    // It moves both hidden cluster memberships before moving the root back.
    assert_eq!(
        positions(&workspace),
        [
            [1000.0, 1000.0],
            [1200.0, 1200.0],
            [1500.0, 1200.0],
            [1220.0, 1220.0],
            [1230.0, 1250.0],
            [1530.0, 1250.0],
            [1570.0, 1250.0],
            [1200.0, 1200.0],
            [1530.0, 1250.0]
        ]
    );
    move_to(&mut workspace, 0, [0.0, 0.0]);
    assert_eq!(positions(&workspace), original);
    move_by(&mut workspace, 0, [1000.0, 1000.0]);
    move_by(&mut workspace, 0, [-1000.0, -1000.0]);
    assert_eq!(positions(&workspace), original);

    workspace.clusters[0].vessel.position = Some(Point {
        x: 201.5,
        y: 202.25,
    });
    workspace.arrange_members(0).unwrap();
    assert_eq!(
        positions(&workspace),
        [
            [0.0, 0.0],
            [201.5, 202.0],
            [301.5, 202.0],
            [221.5, 222.0],
            [231.5, 252.0],
            [331.5, 252.0],
            [371.5, 252.0],
            [201.5, 202.25],
            [331.5, 252.0],
        ]
    );
}

fn workspace(
    authored: &[([f64; 2], [f64; 2])],
    containers: Vec<Vec<Endpoint>>,
    clusters: Vec<InstalledCluster>,
    nodes: Vec<Endpoint>,
) -> ClusterWorkspace {
    let mut authored = authored
        .iter()
        .enumerate()
        .map(|(i, &(position, size))| node((i + 1) as i64, position, size))
        .collect::<Vec<_>>();
    for (owner, children) in containers.iter().enumerate().skip(1) {
        for &child in children {
            if let Node(child) = child {
                authored[child].parent = Some(owner - 1);
            }
        }
    }
    ClusterWorkspace {
        authored,
        containers,
        clusters,
        nodes,
        edges: Vec::new(),
        endpoints: Vec::new(),
    }
}

fn cluster(
    id: i64,
    parent: usize,
    members: [usize; 2],
    position: [f64; 2],
    size: [f64; 2],
) -> InstalledCluster {
    let mut vessel = node(id, position, size);
    vessel.parent = Some(parent);
    InstalledCluster {
        vessel,
        container: Some(parent),
        members: members.to_vec(),
        arrangement: Arrangement::Row,
        desired_arrangement: Arrangement::Row,
        padding: 0.0,
        fixed_size: false,
        abductions: Vec::new(),
    }
}

fn node(id: i64, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> WorkspaceNode {
    WorkspaceNode {
        id,
        parent: None,
        position: Some(Point { x, y }),
        width,
        height,
        incident: Vec::new(),
    }
}

fn positions(workspace: &ClusterWorkspace) -> Vec<[f64; 2]> {
    workspace
        .authored
        .iter()
        .chain(workspace.clusters.iter().map(|cluster| &cluster.vessel))
        .map(|node| {
            let Point { x, y } = node.position.unwrap();
            [x, y]
        })
        .collect()
}

fn move_to(workspace: &mut ClusterWorkspace, root: usize, [x, y]: [f64; 2]) {
    workspace
        .move_positioned_subtree(Node(root), Movement::To(Point { x, y }))
        .unwrap();
}

fn move_by(workspace: &mut ClusterWorkspace, root: usize, [x, y]: [f64; 2]) {
    workspace
        .move_positioned_subtree(Node(root), Movement::By(Point { x, y }))
        .unwrap();
}
