use std::collections::HashMap;
use std::error::Error;
use std::io;

use ferrigura_tala::normalize::Geometry;
use ferrigura_tala::quality::{Evaluation, PositionedGraph, evaluate};
use ferrigura_tala::seed_selection::{Scored, SeedPlan};
use ferrigura_tala::sizeless::PlacementOrder;
use ferrigura_tala::{Graph, Layout};
use serde::{Deserialize, Serialize};

mod raw_routes;

#[derive(Deserialize)]
struct PositionedEdges {
    nodes: Vec<ferrigura_tala::NodeGeometry>,
    edges: Vec<[usize; 2]>,
    #[serde(default)]
    nearby: usize,
}

#[derive(Deserialize)]
struct RoutedCapture {
    graph: Graph,
    layout: Layout,
}

#[derive(Deserialize)]
struct FinishedRoutes {
    nodes: Vec<ferrigura_tala::NodeGeometry>,
    edges: Vec<ferrigura_tala::route_output::RoutedEdge>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlacementCapture {
    graph: Graph,
    seed: i64,
    #[serde(default)]
    obstacle_order: Vec<usize>,
    #[serde(default)]
    entity_order: Vec<usize>,
    #[serde(default)]
    bodies: Option<Vec<ferrigura_tala::NodeGeometry>>,
}

impl PlacementCapture {
    fn order(&self) -> PlacementOrder<'_> {
        PlacementOrder {
            obstacles: &self.obstacle_order,
            entities: &self.entity_order,
        }
    }
}

#[derive(Deserialize)]
struct Candidate {
    seed: i64,
    graph: PositionedGraph,
}

#[derive(Serialize)]
struct CandidateScores {
    evaluations: Vec<Evaluation>,
    selected_seed: i64,
}

fn score_candidates(candidates: &[Candidate]) -> Result<CandidateScores, Box<dyn Error>> {
    let evaluations = candidates
        .iter()
        .map(|candidate| evaluate(&candidate.graph, Some(&|| false)))
        .collect::<Result<Vec<_>, _>>()?;
    let seeds: Vec<_> = candidates.iter().map(|candidate| candidate.seed).collect();
    let plan = SeedPlan::new(None, Some(&seeds), 0)?;
    if plan.seeds().len() != candidates.len() {
        return Err("candidate scores require one completed graph per distinct seed".into());
    }
    let winner = plan.coordinate(
        || false,
        |index, _| {
            Ok::<_, std::convert::Infallible>(Scored {
                score: evaluations[index].score,
                candidate: &candidates[index],
            })
        },
    )?;
    Ok(CandidateScores {
        evaluations,
        selected_seed: winner.result.candidate.seed,
    })
}

#[derive(Deserialize)]
struct PackingCapture {
    graph: Graph,
    components: Vec<Vec<ferrigura_tala::NodeGeometry>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoutedPlacementCapture {
    graph: Graph,
    layout: Layout,
    obstacle_order: Vec<usize>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let input = io::stdin().lock();
    let output = io::stdout().lock();
    let command = std::env::args().nth(1);
    match command.as_deref() {
        Some("--translate" | "--prescale") => {
            let input_graph = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::layout_graph::checkpoint(
                &input_graph,
                command.as_deref() == Some("--prescale"),
            )?;
            serde_json::to_writer(output, &graph)?;
        }
        Some(mode @ ("--raw-routes" | "--raw-route-flavors")) => {
            let capture = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &raw_routes::trace_raw_routes(capture, mode == "--raw-routes")?,
            )?;
        }
        Some("--layout") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::layout(&graph)?)?;
        }
        Some("--hierarchy-preprocess") => {
            let graph = serde_json::from_reader(input)?;
            let stages = ferrigura_tala::layout_graph::hierarchy_preprocess_checkpoint(&graph)?;
            serde_json::to_writer(output, &stages)?;
        }
        Some("--tree-preprocess") => {
            let graph = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::tree_preprocess_checkpoint(&graph)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--leaf-clusters") => {
            let graph = serde_json::from_reader(input)?;
            let stage = ferrigura_tala::layout_graph::leaf_cluster_checkpoint(&graph)?;
            serde_json::to_writer(output, &stage)?;
        }
        Some("--initialize") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::initialize::initialize(&graph)?)?;
        }
        Some("--initialize-by-distance") => {
            let graph = serde_json::from_reader(input)?;
            let positions =
                ferrigura_tala::stress_initialize::initialize_by_graph_distance(&graph)?;
            serde_json::to_writer(output, &positions)?;
        }
        Some("--sizeless-first-pass") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_pass(&graph, seed)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sizeless-phase") => {
            let PlacementCapture {
                graph,
                seed,
                entity_order,
                ..
            } = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::optimize_phase(&graph, seed, &entity_order)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sized-transition") => {
            let PlacementCapture {
                graph,
                seed,
                entity_order,
                ..
            } = serde_json::from_reader(input)?;
            let result =
                ferrigura_tala::sizeless::transition_to_sized(&graph, seed, &entity_order)?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-candidates") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_candidates(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-edge-costs") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_edge_costs(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-move") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_move(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-pass") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_pass(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--first-sized-compaction") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::first_sized_compaction(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sized-phase") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::optimize_sized_phase(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--sized-phase-snapshots") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::sized_phase_snapshots(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--place-flat-component") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let result = ferrigura_tala::sizeless::place_flat_component(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some("--flat-layout") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::flat::layout_for_seed(&graph, seed)?,
            )?;
        }
        Some("--flat-layout-default") => {
            let graph = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::flat::default_layout(&graph)?)?;
        }
        Some("--flat-routes") => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::flat::route_for_seed(&graph, seed)?)?;
        }
        Some("--direct-flat-component") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let bodies = ferrigura_tala::sizeless::place_flat_subgraph(
                &request.graph,
                request.seed,
                request.order(),
            )?;
            serde_json::to_writer(output, &bodies)?;
        }
        Some("--combine-flat-components") => {
            let PackingCapture {
                graph,
                mut components,
            } = serde_json::from_reader(input)?;
            ferrigura_tala::sizeless::combine_flat_components(&graph, &mut components)?;
            serde_json::to_writer(output, &components)?;
        }
        Some(
            "--measured-first-sized-pass"
            | "--measured-sized-transition"
            | "--measured-sized-phase"
            | "--measured-flat-placement"
            | "--measured-flat-refinement"
            | "--measured-split-flat-refinement",
        ) => {
            let PlacementCapture { graph, seed, .. } = serde_json::from_reader(input)?;
            let stage = match command.as_deref() {
                Some("--measured-first-sized-pass") => {
                    ferrigura_tala::sizeless::first_sized_pass_from_measurements
                }
                Some("--measured-sized-transition") => {
                    ferrigura_tala::sizeless::sized_transition_from_measurements
                }
                Some("--measured-sized-phase") => {
                    ferrigura_tala::sizeless::sized_phase_from_measurements
                }
                Some("--measured-flat-placement") => {
                    ferrigura_tala::sizeless::flat_placement_from_measurements
                }
                Some("--measured-split-flat-refinement") => {
                    ferrigura_tala::sizeless::refined_split_flat_from_measurements
                }
                _ => ferrigura_tala::sizeless::refined_flat_from_measurements,
            };
            serde_json::to_writer(output, &stage(&graph, seed)?)?;
        }
        Some("--pack-flat-bodies") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let mut bodies = request.bodies.ok_or(ferrigura_tala::Error::InvalidGraph)?;
            ferrigura_tala::sizeless::repack_flat_components(
                &request.graph,
                &mut bodies,
                &request.obstacle_order,
            )?;
            serde_json::to_writer(output, &bodies)?;
        }
        Some("--dejitter-flat-routes") => {
            let RoutedPlacementCapture {
                graph,
                mut layout,
                obstacle_order,
            } = serde_json::from_reader(input)?;
            let index: HashMap<_, _> = graph
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id.as_str(), index))
                .collect();
            let owners = graph
                .edges
                .iter()
                .map(|edge| {
                    let source = index
                        .get(edge.source.as_str())
                        .ok_or(ferrigura_tala::Error::InvalidGraph)?;
                    let target = index
                        .get(edge.target.as_str())
                        .ok_or(ferrigura_tala::Error::InvalidGraph)?;
                    Ok([*source, *target])
                })
                .collect::<Result<Vec<_>, ferrigura_tala::Error>>()?;
            if layout.edges.len() != graph.edges.len()
                || layout
                    .edges
                    .iter()
                    .zip(&graph.edges)
                    .any(|(route, edge)| route.id != edge.id)
            {
                return Err(ferrigura_tala::Error::InvalidGraph.into());
            }
            let mut paths = layout
                .edges
                .iter_mut()
                .map(|edge| std::mem::take(&mut edge.points))
                .collect::<Vec<_>>();
            let changed = ferrigura_tala::sizeless::dejitter_flat_routes(
                &graph,
                &owners,
                &obstacle_order,
                &mut layout.nodes,
                &mut paths,
            )?;
            for (edge, path) in layout.edges.iter_mut().zip(paths) {
                edge.points = path;
            }
            serde_json::to_writer(output, &(changed, layout))?;
        }
        Some("--pack-flat-routes") => {
            let RoutedPlacementCapture {
                graph,
                mut layout,
                obstacle_order,
            } = serde_json::from_reader(input)?;
            ferrigura_tala::sizeless::repack_flat_routes(&graph, &mut layout, &obstacle_order)?;
            serde_json::to_writer(output, &layout)?;
        }
        Some("--flat-refinement-snapshots") => {
            let request: PlacementCapture = serde_json::from_reader(input)?;
            let placed;
            let bodies = if let Some(bodies) = &request.bodies {
                bodies
            } else {
                placed = ferrigura_tala::sizeless::place_flat_component(
                    &request.graph,
                    request.seed,
                    request.order(),
                )?;
                &placed
            };
            let result = ferrigura_tala::sizeless::refinement_snapshots(
                &request.graph,
                bodies,
                request.order(),
            )?;
            serde_json::to_writer(output, &result)?;
        }
        Some(
            mode @ ("--compound-ovg-seed" | "--compound-ovg-tunnels" | "--compound-ovg-links"),
        ) => {
            #[derive(Deserialize)]
            struct Component {
                nodes: Vec<ferrigura_tala::NodeGeometry>,
                parents: Vec<Option<usize>>,
                containers: Vec<bool>,
                edges: Vec<[usize; 2]>,
                stage: Option<ferrigura_tala::ovg_seed::CompoundVisibilityStage>,
                #[serde(default)]
                incident: Vec<Vec<usize>>,
            }
            let Component {
                nodes,
                parents,
                containers,
                edges,
                stage,
                incident,
            } = serde_json::from_reader(input)?;
            if mode == "--compound-ovg-links" {
                let linked = ferrigura_tala::ovg_seed::rectangular_compound_linked_visibility(
                    &nodes,
                    &parents,
                    &containers,
                    &edges,
                    &incident,
                )?;
                serde_json::to_writer(output, &linked)?;
            } else if mode == "--compound-ovg-tunnels" {
                let tunnels = ferrigura_tala::ovg_seed::rectangular_compound_tunnel_visibility(
                    &nodes,
                    &parents,
                    &containers,
                    &edges,
                    &incident,
                )?;
                serde_json::to_writer(output, &tunnels)?;
            } else {
                let seed = ferrigura_tala::ovg_seed::rectangular_compound_visibility_seed(
                    &nodes,
                    &parents,
                    &containers,
                    &edges,
                    stage.ok_or("missing OVG stage")?,
                )?;
                serde_json::to_writer(output, &seed)?;
            }
        }
        Some("--ovg-seed") => {
            let nodes: Vec<_> = serde_json::from_reader(input)?;
            let seed = ferrigura_tala::ovg_seed::rectangular_visibility_seed(&nodes)?;
            serde_json::to_writer(output, &seed)?;
        }
        Some("--ovg-edge-points") => {
            let PositionedEdges { nodes, edges, .. } = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::ovg_seed::rectangular_edge_visibility_seed(&nodes, &edges)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--ovg-boundary-points") => {
            let PositionedEdges { nodes, edges, .. } = serde_json::from_reader(input)?;
            let graph =
                ferrigura_tala::ovg_seed::rectangular_boundary_visibility_seed(&nodes, &edges)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--ovg-tunnels") => {
            let PositionedEdges { nodes, edges, .. } = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::ovg_seed::rectangular_tunnel_visibility(&nodes, &edges)?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--ovg-links") => {
            let PositionedEdges {
                nodes,
                edges,
                nearby,
            } = serde_json::from_reader(input)?;
            let graph = ferrigura_tala::ovg_seed::rectangular_linked_visibility_with_nearby(
                &nodes, &edges, nearby,
            )?;
            serde_json::to_writer(output, &graph)?;
        }
        Some("--candidate-score") => {
            let candidates: Vec<_> = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &score_candidates(&candidates)?)?;
        }
        Some("--route-output") => {
            let edges = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::route_output::project(edges)?)?;
        }
        Some("--edge-label-placement") => {
            let scenarios: Vec<_> = serde_json::from_reader(input)?;
            let selections = scenarios
                .iter()
                .map(ferrigura_tala::labeling::select)
                .collect::<Result<Vec<_>, _>>()?;
            serde_json::to_writer(output, &selections)?;
        }
        Some("--shared-label-obstacles") => {
            let paths: Vec<Vec<_>> = serde_json::from_reader(input)?;
            serde_json::to_writer(output, &ferrigura_tala::labeling::shared_obstacles(&paths)?)?;
        }
        Some("--finalize-routes") => {
            let FinishedRoutes { nodes, edges } = serde_json::from_reader(input)?;
            serde_json::to_writer(
                output,
                &ferrigura_tala::route_output::finalize(nodes, edges)?,
            )?;
        }
        Some("--simplify") => {
            let RoutedCapture { graph, mut layout } = serde_json::from_reader(input)?;
            ferrigura_tala::simplify::simplify_routes(&graph, &mut layout)?;
            serde_json::to_writer(output, &layout)?;
        }
        Some("--balance") => {
            let RoutedCapture { graph, mut layout } = serde_json::from_reader(input)?;
            ferrigura_tala::balance::balance_routes(&graph, &mut layout)?;
            serde_json::to_writer(output, &layout)?;
        }
        None => {
            let mut geometry: Geometry = serde_json::from_reader(input)?;
            geometry.normalize()?;
            serde_json::to_writer(output, &geometry)?;
        }
        _ => {
            return Err(concat!(
                "expected --layout, --translate, --prescale, --hierarchy-preprocess, --tree-preprocess, --leaf-clusters, --initialize, --initialize-by-distance, ",
                "--sizeless-first-pass, --sizeless-phase, --sized-transition, --measured-sized-transition, ",
                "--first-sized-candidates, --first-sized-edge-costs, --first-sized-move, --first-sized-pass, ",
                "--measured-first-sized-pass, --measured-sized-phase, ",
                "--first-sized-compaction, --sized-phase, --sized-phase-snapshots, ",
                "--direct-flat-component, --place-flat-component, --measured-flat-placement, ",
                "--flat-refinement-snapshots, --measured-flat-refinement, --measured-split-flat-refinement, --ovg-seed, ",
                "--ovg-edge-points, --ovg-boundary-points, --ovg-tunnels, --ovg-links, ",
                "--candidate-score, --route-output, --raw-routes, --raw-route-flavors, --flat-routes, --flat-layout, --flat-layout-default, --edge-label-placement, ",
                "--shared-label-obstacles, --finalize-routes, --simplify, --balance, or no argument"
            )
            .into());
        }
    }
    Ok(())
}
