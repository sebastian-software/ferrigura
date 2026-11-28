use super::*;

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn fix_cluster_edge_branching_chooses_lowest_cost_point() {
    let node = |id: &str, start| NodeGeometry {
        id: id.into(),
        x: start,
        y: start,
        width: 10.0,
        height: 10.0,
    };
    let nodes = [
        node("1", 10_000.0),
        node("2", 11_000.0),
        node("3", 12_000.0),
    ];
    let topology = || BranchTopology {
        edge_owners: &[[0, 1], [0, 2]],
        incident: &[],
        member_clusters: &[None, Some(0), Some(0)],
        arrangements: &[Some(Arrangement::Row)],
    };
    let incident = [vec![0, 1], vec![0], vec![1]];
    let mut paths = [
        vec![
            point(0.0, 0.0),
            point(0.0, -10.0),
            point(-100.0, -10.0),
            point(-100.0, 100.0),
        ],
        vec![
            point(0.0, 0.0),
            point(0.0, 10.0),
            point(100.0, 10.0),
            point(100.0, -5.0),
        ],
    ];
    let original = paths.clone();
    fix_cluster_edge_branching(
        &nodes,
        BranchTopology {
            incident: &incident,
            ..topology()
        },
        &mut paths,
        &mut 1_000,
    )
    .unwrap();
    assert_eq!(paths[0][1].y, 10.0);
    assert_eq!(paths[1][1].y, 10.0);

    let mut work = 1_000;
    let mut verify = original.clone();
    fix_cluster_edge_branching(
        &nodes,
        BranchTopology {
            incident: &incident,
            ..topology()
        },
        &mut verify,
        &mut work,
    )
    .unwrap();
    let mut just_short = 1_000 - work - 1;
    let mut retry = original.clone();
    assert_eq!(
        fix_cluster_edge_branching(
            &nodes,
            BranchTopology {
                incident: &incident,
                ..topology()
            },
            &mut retry,
            &mut just_short
        ),
        Err(Error::WorkLimit),
    );
    assert_eq!(retry, original);
}

fn crossing_routes() -> [Vec<Point>; 2] {
    [
        vec![point(0.0, 0.0), point(10.0, 10.0)],
        vec![point(0.0, 10.0), point(10.0, 0.0)],
    ]
}

#[test]
fn estimate_route_cost_counts_non_shared_crossings_with_fixed_width_accumulator() {
    let routes = crossing_routes();
    let mut work = usize::MAX;
    assert_eq!(
        estimate_route_cost(&routes, 0, &mut work),
        Ok(euclidean(routes[0][0], routes[0][1]) + CROSSING_WEIGHT)
    );
}

#[test]
fn estimate_route_cost_guarded_matches_and_charges_every_scan() {
    let routes = crossing_routes();
    let mut work = 4;
    assert_eq!(
        estimate_route_cost(&routes, 0, &mut work),
        Ok(euclidean(routes[0][0], routes[0][1]) + CROSSING_WEIGHT)
    );
    assert_eq!(work, 0);
    assert_eq!(
        estimate_route_cost(&routes, 0, &mut 3),
        Err(Error::WorkLimit)
    );
}
