// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/board_alignment_test.go.

use std::cell::Cell;

use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::{layout_graph::Direction, limits::CancelReason};

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum SourceBoardScenario {
    LeafPlacement {
        host: usize,
        boxes: Vec<[f64; 4]>,
        routes: Vec<Vec<Point>>,
        dimensions: [f64; 2],
        direction: String,
        incoming: bool,
        cancelled: bool,
    },
    LeafFit {
        body: [i64; 4],
        wire: [Point; 2],
        others: Vec<[i64; 4]>,
        segments: Vec<[Point; 2]>,
    },
    Anchors {
        previous: AuthoredPositionedGraph,
        current: AuthoredPositionedGraph,
    },
    MovedPanels {
        previous: AuthoredPositionedGraph,
        current: AuthoredPositionedGraph,
    },
    Vote {
        boxes: Vec<[[f64; 4]; 2]>,
    },
    Bounds {
        current: AuthoredPositionedGraph,
        probes: Vec<Point>,
    },
    Continue {
        previous: AuthoredPositionedGraph,
        current: AuthoredPositionedGraph,
    },
    CancelLocal {
        previous: AuthoredPositionedGraph,
        current: AuthoredPositionedGraph,
    },
}

/// Runs the pinned board alignment boundary observations.
/// # Errors
/// Returns invalid proof inputs or a source board continuation error.
pub fn source_board_checkpoints(input: Vec<SourceBoardScenario>) -> Result<Vec<Value>, Error> {
    input.into_iter().map(observe).collect()
}

fn observe(input: SourceBoardScenario) -> Result<Value, Error> {
    match input {
        SourceBoardScenario::LeafPlacement {
            host,
            boxes,
            routes,
            dimensions,
            direction,
            incoming,
            cancelled,
        } => {
            if host >= boxes.len() {
                return Err(Error::InvalidGraph);
            }
            let preferred = match direction.as_str() {
                "" => None,
                "down" => Some(Direction::Bottom),
                "right" => Some(Direction::Right),
                "up" => Some(Direction::Top),
                "left" => Some(Direction::Left),
                _ => return Err(Error::InvalidGraph),
            };
            let signal = || cancelled.then_some(CancelReason::Cancelled);
            let cancellation = Cancellation::Poll(&signal);
            Ok(json!(leaf::place::place(
                host,
                boxes,
                routes.iter().map(Vec::as_slice),
                dimensions,
                preferred,
                incoming,
                cancellation,
            )))
        }
        SourceBoardScenario::LeafFit {
            body,
            wire,
            others,
            segments,
        } => {
            let rect = |[x, y, w, h]: [i64; 4]| rect::Rect::with_size(x, y, w, h);
            let others: Vec<_> = others.into_iter().map(rect).collect();
            Ok(json!(leaf::place::fits(
                rect(body),
                wire,
                &others,
                &segments
            )))
        }
        SourceBoardScenario::Anchors { previous, current } => {
            let previous = Board::read(&previous).ok_or(Error::InvalidGraph)?;
            let current = Board::read(&current).ok_or(Error::InvalidGraph)?;
            let pairs: Vec<_> = board_anchors(&previous, &current)
                .into_iter()
                .map(|pair| [pair.old, pair.current])
                .collect();
            Ok(json!(pairs))
        }
        SourceBoardScenario::MovedPanels { previous, current } => {
            let previous = Board::read_records(&previous, false).ok_or(Error::InvalidGraph)?;
            let current = Board::read_records(&current, false).ok_or(Error::InvalidGraph)?;
            let moved = reparent::moved_panels(&previous, &current);
            let panels: Vec<_> = current.nodes.iter().enumerate().filter_map(|(slot, _)| {
                moved.panels.get(&slot).map(|pairs| {
                    json!({"root": slot, "pairs": pairs.iter().map(|pair| [pair.old, pair.current]).collect::<Vec<_>>()})
                })
            }).collect();
            let wires: Vec<_> = current
                .edges
                .iter()
                .enumerate()
                .filter_map(|(slot, _)| moved.wires.get(&slot).map(|&old| [slot, old]))
                .collect();
            Ok(json!({ "panels": panels, "wires": wires }))
        }
        SourceBoardScenario::Vote { boxes } => {
            let offsets: Vec<_> = boxes
                .into_iter()
                .map(|[old, current]| offset(old, current))
                .collect();
            let bounds = OffsetBounds {
                axes: [[-2.0 * MAX_GRAPH_SIZE, 2.0 * MAX_GRAPH_SIZE]; 2],
            };
            Ok(json!(bounds.select(&offsets)))
        }
        SourceBoardScenario::Bounds { current, probes } => {
            Ok(Board::read(&current).map_or(Value::Null, |board| {
                let bounds = OffsetBounds::new(&board);
                let allowed: Vec<_> = probes
                    .into_iter()
                    .map(|probe| bounds.contains(probe))
                    .collect();
                json!({"axes": bounds.axes, "allowed": allowed})
            }))
        }
        SourceBoardScenario::Continue {
            previous,
            mut current,
        } => {
            let original = route_storage(&current);
            let applied = current.continue_board(&previous, Cancellation::None)?;
            Ok(board_result(&current, original, applied, None))
        }
        SourceBoardScenario::CancelLocal { previous, current } => {
            let original = route_storage(&current);
            let polls = Cell::new(0);
            let cancel = || {
                polls.set(polls.get() + 1);
                (polls.get() >= 2).then_some(CancelReason::Cancelled)
            };
            let result = align_board(
                &Board::read(&previous).ok_or(Error::InvalidGraph)?,
                &Board::read(&current).ok_or(Error::InvalidGraph)?,
                Cancellation::Poll(&cancel),
            );
            let Err(Error::Cancelled) = result else {
                return Err(Error::InvalidGraph);
            };
            Ok(board_result(&current, original, false, Some(polls.get())))
        }
    }
}

fn route_storage(graph: &AuthoredPositionedGraph) -> Vec<(usize, Option<usize>)> {
    graph
        .edges
        .iter()
        .map(crate::layout_graph::AuthoredEdge::authored_storage_identity)
        .collect()
}

fn board_result(
    graph: &AuthoredPositionedGraph,
    storage: Vec<(usize, Option<usize>)>,
    applied: bool,
    cancelled_at: Option<usize>,
) -> Value {
    let boxes: Vec<_> = graph
        .objects
        .iter()
        .map(|object| {
            object
                .geometry
                .as_ref()
                .and_then(|geometry| geometry.board_box())
        })
        .collect();
    let order = graph
        .edge_order
        .clone()
        .unwrap_or_else(|| (0..graph.edges.len()).map(Some).collect());
    let routes: Vec<_> = order
        .into_iter()
        .map(|handle| {
            handle
                .and_then(|slot| graph.edge_route(slot))
                .map(|route| route.points)
        })
        .collect();
    let route_preserved = route_storage(graph) == storage;
    json!({ "applied": applied, "boxes": boxes, "routes": routes, "routePreserved": route_preserved, "cancelledAt": cancelled_at })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct GoCase {
        name: String,
        input: SourceBoardScenario,
        expected: Value,
    }

    fn assert_receipts(prefix: &str, count: usize) {
        let cases: Vec<GoCase> = serde_json::from_str(include_str!("pinned-cases.json")).unwrap();
        let cases: Vec<_> = cases
            .into_iter()
            .filter(|case| case.name.starts_with(prefix))
            .collect();
        assert_eq!(cases.len(), count);
        for case in cases {
            assert_eq!(
                as_numeric_json(observe(case.input).unwrap()),
                as_numeric_json(case.expected),
                "{}",
                case.name
            );
        }
    }

    fn assert_leaf_receipts(name: &str, count: usize) {
        let cases: Vec<GoCase> = serde_json::from_str(include_str!("pinned-leaf.json")).unwrap();
        let cases: Vec<_> = cases.into_iter().filter(|case| case.name == name).collect();
        assert_eq!(cases.len(), count, "{name}");
        for (index, case) in cases.into_iter().enumerate() {
            assert_eq!(
                as_numeric_json(observe(case.input).unwrap()),
                as_numeric_json(case.expected),
                "{name}/{index}"
            );
        }
    }

    #[test]
    fn board_leaf_ports_meet_exported_faces_and_direction() {
        assert_leaf_receipts("TestBoardLeafUsesExportedFaces", 8);
    }

    #[test]
    fn board_leaf_declines_occupied_ports_and_cancelled_search() {
        assert_leaf_receipts("TestBoardLeafDeclinesBlockedPorts", 4);
    }

    #[test]
    fn board_leaf_clears_shapes_wires_and_exact_corner_contacts() {
        assert_leaf_receipts("TestBoardLeafClearsPaintedNodesAndWires", 5);
        assert_leaf_receipts("TestPilotSourceBoardLeafTangency", 4);
    }

    fn as_numeric_json(value: Value) -> Value {
        match value {
            Value::Number(number) => json!(number.as_f64().unwrap()),
            Value::Array(items) => Value::Array(items.into_iter().map(as_numeric_json).collect()),
            Value::Object(properties) => Value::Object(
                properties
                    .into_iter()
                    .map(|(key, value)| (key, as_numeric_json(value)))
                    .collect(),
            ),
            value => value,
        }
    }

    #[test]
    fn moved_panels_preserve_source_child_order_and_parallel_wire_identity() {
        let cases: Vec<GoCase> =
            serde_json::from_str(include_str!("pinned-reparent.json")).unwrap();
        assert_eq!(cases.len(), 15);
        for case in cases {
            assert_eq!(
                as_numeric_json(observe(case.input).unwrap()),
                as_numeric_json(case.expected),
                "{}",
                case.name
            );
        }
    }

    #[test]
    fn grouped_continuation_repositions_panels_and_keeps_internal_wire_geometry() {
        let cases: Vec<GoCase> =
            serde_json::from_str(include_str!("pinned-continuation.json")).unwrap();
        assert_eq!(cases.len(), 14);
        for case in cases {
            assert_eq!(
                as_numeric_json(observe(case.input).unwrap()),
                as_numeric_json(case.expected),
                "{}",
                case.name
            );
        }
    }

    #[test]
    fn cancellation_after_group_planning_retains_the_authored_snapshot() {
        let cases: Vec<GoCase> =
            serde_json::from_str(include_str!("pinned-continuation.json")).unwrap();
        let input = cases
            .into_iter()
            .find(|case| case.name.ends_with("/compound_edits"))
            .unwrap()
            .input;
        let SourceBoardScenario::Continue {
            previous,
            mut current,
        } = input
        else {
            panic!("expected a continuation");
        };
        let storage = route_storage(&current);
        let snapshot = board_result(&current, storage.clone(), false, None);
        let polls = Cell::new(0);
        let cancel = || {
            polls.set(polls.get() + 1);
            (polls.get() >= 6).then_some(CancelReason::Cancelled)
        };
        assert_eq!(
            current.continue_board(&previous, Cancellation::Poll(&cancel)),
            Err(Error::Cancelled)
        );
        assert!(polls.get() >= 6);
        assert_eq!(board_result(&current, storage, false, None), snapshot);
    }

    #[test]
    fn scoped_anchor_identity_wins_and_hidden_anchors_are_ignored() {
        assert_receipts("anchor/", 7);
    }

    #[test]
    fn exact_integer_votes_are_order_independent() {
        assert_receipts("vote/", 10);
    }

    #[test]
    fn board_shift_honors_fractional_exports_and_painted_extents() {
        assert_receipts("bounds/", 3);
    }

    #[test]
    fn malformed_input_keeps_the_authored_board_untouched() {
        assert_receipts("malformed/", 6);
    }

    #[test]
    fn cancellation_of_local_search_keeps_the_original_geometry() {
        assert_receipts("cancel/", 1);
    }

    #[test]
    fn board_continuation_applies_the_exact_mutable_translation() {
        assert_receipts("continued/", 2);
    }
}
