use std::collections::HashSet;
use std::error::Error;

use ferrigura_tala::layout_graph::Appearance;
use ferrigura_tala::layout_graph::RoutingCluster;
use ferrigura_tala::ovg_seed::flat_search::{
    FixedLoop, FlatSearch, Flavor, OrdinaryEdge, Rectangle, RouteStrategy, Weights,
};
use ferrigura_tala::ovg_seed::{
    RankedVisibility, compound_linked_visibility_with_clusters,
    rectangular_linked_visibility_with_nearby, rectangular_ranked_clustered_linked_visibility,
};
use ferrigura_tala::{
    Edge, EdgeGeometry, Graph, Layout, Node, NodeGeometry, Point, first_positioned_rectangle_loop,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawRouteInput {
    nodes: Vec<NodeGeometry>,
    node_ids: Vec<String>,
    edges: Vec<PilotRouteEdge>,
    labels: Vec<Option<PilotLabelBox>>,
    #[serde(default)]
    nearby: Vec<NodeGeometry>,
    frames: Option<PilotFrames>,
    ranks: Option<PilotRanks>,
    #[serde(default)]
    clusters: Vec<RoutingCluster>,
    #[serde(default)]
    report_preparation_work: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PilotRanks {
    levels: Vec<Option<usize>>,
    direction: Option<String>,
    top_down: bool,
}

#[derive(Deserialize)]
struct PilotFrames {
    parents: Vec<Option<usize>>,
    containers: Vec<bool>,
    order: Vec<usize>,
    incident: Vec<Vec<usize>>,
}

#[derive(Deserialize)]
struct PilotRouteEdge {
    owners: [usize; 2],
    arrowheads: [String; 2],
    appearance: PilotAppearance,
    invisible: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PilotAppearance {
    opacity: Option<String>,
    stroke: Option<String>,
    stroke_width: Option<String>,
    stroke_dash: Option<String>,
    animated: Option<String>,
}

#[derive(Deserialize)]
struct PilotLabelBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Serialize)]
pub(super) struct RawRoutingOutput {
    flavors: Vec<RawFlavor>,
    selected: SelectedFlavor,
    before_balance: Vec<SelectedPath>,
    balanced: Option<Vec<SelectedPath>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RawFlavor {
    flavor: &'static str,
    cost: f64,
    routes: Vec<RawPath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preparation_work: Option<usize>,
}

#[derive(Serialize)]
struct RawPath {
    edge: usize,
    strategy: &'static str,
    cost: f64,
    points: Vec<[f64; 2]>,
}

#[derive(Serialize)]
struct SelectedFlavor {
    flavor: &'static str,
    routes: Vec<SelectedPath>,
}

#[derive(Serialize)]
struct SelectedPath {
    edge: usize,
    points: Vec<[f64; 2]>,
}

pub(super) fn trace_raw_routes(
    capture: RawRouteInput,
    include_balance: bool,
) -> Result<RawRoutingOutput, Box<dyn Error>> {
    let RawRouteInput {
        report_preparation_work,
        nodes,
        node_ids,
        edges,
        labels,
        nearby,
        frames,
        ranks,
        clusters,
    } = capture;
    let nearby_count = nearby.len();
    let mut node_ids_with_nearby = vec![0; nearby_count];
    node_ids_with_nearby.extend(
        node_ids
            .iter()
            .map(|id| id.parse())
            .collect::<Result<Vec<i64>, _>>()?,
    );
    let active_pairs = edges.iter().map(|edge| edge.owners).collect::<Vec<_>>();
    let weights = Weights::for_rectangles(
        &nodes,
        &active_pairs,
        frames
            .as_ref()
            .map_or(&[], |frame| frame.containers.as_slice()),
    )?;
    let all_nodes = nearby.into_iter().chain(nodes).collect::<Vec<_>>();
    let edges = edges
        .into_iter()
        .map(|edge| OrdinaryEdge {
            owners: edge.owners.map(|owner| owner + nearby_count),
            arrowheads: edge.arrowheads,
            appearance: Appearance {
                opacity: edge.appearance.opacity,
                stroke: edge.appearance.stroke,
                stroke_width: edge.appearance.stroke_width,
                stroke_dash: edge.appearance.stroke_dash,
                animated: edge.appearance.animated,
            },
            invisible: edge.invisible,
        })
        .collect::<Vec<_>>();
    let mut all_labels = vec![None; nearby_count];
    all_labels.extend(labels.into_iter().map(|label| {
        label.map(|value| Rectangle {
            x: value.x,
            y: value.y,
            width: value.width,
            height: value.height,
        })
    }));
    let pairs = edges.iter().map(|edge| edge.owners).collect::<Vec<_>>();
    let graph;
    let mut search;
    if let Some(frame) = &frames {
        if nearby_count != 0 || include_balance {
            return Err("compound raw routing does not take nearby nodes or flat balancing".into());
        }
        graph = if let Some(ranked) = &ranks {
            rectangular_ranked_clustered_linked_visibility(
                &all_nodes,
                &frame.parents,
                &frame.incident,
                RankedVisibility {
                    ids: &node_ids_with_nearby,
                    levels: &ranked.levels,
                    direction: ranked.direction.as_deref(),
                    containers: &frame.containers,
                    edges: &pairs,
                },
                &clusters,
            )?
        } else {
            compound_linked_visibility_with_clusters(
                &all_nodes,
                &frame.parents,
                &frame.containers,
                &pairs,
                &frame.incident,
                None,
                &clusters,
            )?
        };
        search = FlatSearch::new_with_containers(
            &graph,
            &all_nodes,
            &all_labels,
            weights,
            &frame.parents,
            &frame.containers,
            &frame.order,
        )?;
    } else {
        if !clusters.is_empty() {
            return Err("grouped raw routing capture requires authored frames".into());
        }
        graph = rectangular_linked_visibility_with_nearby(&all_nodes, &pairs, nearby_count)?;
        search =
            FlatSearch::new_with_nearby(&graph, &all_nodes, nearby_count, &all_labels, weights)?;
    }
    search.set_clusters(clusters)?;
    let mut visited_loops = HashSet::new();
    let mut fixed_paths = Vec::new();
    for (index, edge) in edges.iter().enumerate() {
        let [from, to] = edge.owners;
        if from == to {
            if !visited_loops.insert(from) {
                return Err("raw routing capture supports one rectangle loop per node".into());
            }
            fixed_paths.push((
                from,
                index,
                first_positioned_rectangle_loop(&all_nodes[from]),
            ));
        }
    }
    fixed_paths.sort_by_key(|&(node, _, _)| node);
    let fixed_loops = fixed_paths
        .iter()
        .map(|(_, edge, points)| FixedLoop {
            edge: *edge,
            points,
        })
        .collect::<Vec<_>>();
    let point = |point: Point| [point.x, point.y];
    let mut work = usize::MAX;
    let mut flavors = Vec::new();
    let top_down = ranks.as_ref().is_some_and(|group| group.top_down);
    let prototypes: &[Flavor] = if top_down {
        &[Flavor::TopDownLeftRight]
    } else {
        &[
            Flavor::ShortestToLongest,
            Flavor::LongestToShortest,
            Flavor::Default,
        ]
    };
    for &flavor in prototypes {
        let routed = search
            .route_flavor_with_fixed_loops(
                flavor,
                &node_ids_with_nearby,
                &edges,
                &fixed_loops,
                &mut work,
            )?
            .ok_or("ordinary native routing did not resolve the requested flavor")?;
        let routes = routed
            .routes
            .iter()
            .map(|route| {
                Ok(RawPath {
                    edge: route.edge,
                    strategy: match route.strategy {
                        RouteStrategy::Slingshot => "slingshot",
                        RouteStrategy::Quick | RouteStrategy::Weighted => "search",
                        RouteStrategy::Fallback => "line",
                        RouteStrategy::Loop => "loop",
                        RouteStrategy::Tree => "tree",
                    },
                    cost: route.route.cost,
                    points: search
                        .raw_route_points(&routed, &route.route)?
                        .into_iter()
                        .map(point)
                        .collect(),
                })
            })
            .collect::<Result<Vec<_>, ferrigura_tala::Error>>()?;
        flavors.push(RawFlavor {
            flavor: flavor_name(flavor),
            cost: routed.cost,
            routes,
            preparation_work: report_preparation_work.then(|| routed.preparation_work()),
        });
    }
    let selected = if top_down {
        search.route_flavor_with_fixed_loops(
            Flavor::TopDownLeftRight,
            &node_ids_with_nearby,
            &edges,
            &fixed_loops,
            &mut work,
        )?
    } else {
        search.select_flavor_with_fixed_loops(
            &node_ids_with_nearby,
            &edges,
            &fixed_loops,
            &mut work,
        )?
    }
    .ok_or("ordinary native routing did not resolve a winning flavor")?;
    let materialized = search.materialize_selected_routes(&selected, &edges, &mut work)?;
    let mut raw_points = vec![Vec::new(); materialized.len()];
    for route in &materialized {
        raw_points[route.edge].clone_from(&route.points);
    }
    let before_balance = raw_points
        .iter()
        .enumerate()
        .map(|(edge, points)| SelectedPath {
            edge,
            points: points.iter().copied().map(point).collect(),
        })
        .collect();
    let routes = materialized
        .iter()
        .map(|route| SelectedPath {
            edge: route.edge,
            points: route.points.iter().copied().map(point).collect(),
        })
        .collect();
    let balanced = if include_balance {
        Some(balance_raw_routes(&all_nodes, &edges, raw_points)?)
    } else {
        None
    };
    Ok(RawRoutingOutput {
        flavors,
        selected: SelectedFlavor {
            flavor: flavor_name(selected.flavor),
            routes,
        },
        before_balance,
        balanced,
    })
}

fn balance_raw_routes(
    nodes: &[NodeGeometry],
    edges: &[OrdinaryEdge],
    raw_points: Vec<Vec<Point>>,
) -> Result<Vec<SelectedPath>, ferrigura_tala::Error> {
    let graph = Graph {
        direction: None,
        nodes: nodes
            .iter()
            .map(|node| Node {
                id: node.id.clone(),
                parent_id: None,
                direction: None,
                is_group: false,
                shape: String::from("rect"),
                width: node.width,
                height: node.height,
                label: String::new(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect(),
        edges: edges
            .iter()
            .enumerate()
            .map(|(index, edge)| {
                let [source, target] = edge.owners.map(|owner| nodes[owner].id.clone());
                let [source_arrow, target_arrow] = edge
                    .arrowheads
                    .each_ref()
                    .map(|arrow| !arrow.is_empty() && arrow != "none");
                Edge {
                    id: index.to_string(),
                    source,
                    target,
                    source_arrow,
                    target_arrow,
                    label: String::new(),
                    label_width: 0.0,
                    label_height: 0.0,
                }
            })
            .collect(),
    };
    let mut layout = Layout {
        nodes: nodes.to_vec(),
        edges: raw_points
            .into_iter()
            .enumerate()
            .map(|(index, points)| EdgeGeometry {
                id: index.to_string(),
                points,
                label: None,
            })
            .collect(),
    };
    ferrigura_tala::balance::balance_routes(&graph, &mut layout)?;
    Ok(layout
        .edges
        .into_iter()
        .enumerate()
        .map(|(edge, route)| SelectedPath {
            edge,
            points: route
                .points
                .into_iter()
                .map(|point| [point.x, point.y])
                .collect(),
        })
        .collect())
}

fn flavor_name(flavor: Flavor) -> &'static str {
    match flavor {
        Flavor::ShortestToLongest => "ShortestToLongest",
        Flavor::LongestToShortest => "LongestToShortest",
        Flavor::Default => "Default",
        Flavor::TopDownLeftRight => "TopDownLeftRight",
    }
}
